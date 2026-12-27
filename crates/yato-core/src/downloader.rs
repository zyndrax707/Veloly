//! Téléchargement 100 % local d'un morceau pour écoute hors ligne.
//!
//! - Nommage sûr et arguments `yt-dlp` de secours adaptés de `YouTube-Music-Download` (MIT,
//!   © 2025-2026 Veljko Vuckovic), réécrits en Rust natif sans Electron ni Node.
//! - Sur ordinateur : utilise le `yt-dlp` local s'il est installé, sinon se replie sur le
//!   téléchargement HTTPS direct par plages de 1 Mo (`visionOS` / `rustypipe`).
//! - Sur mobile (Android / iOS) : téléchargement HTTPS direct par plages de 1 Mo uniquement.
//! - Les fichiers sont écrits de façon atomique (`.tmp` puis renommage) puis enrichis avec
//!   les métadonnées et la pochette intégrée via `lofty`.

use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Duration,
};

use lofty::{
    config::WriteOptions,
    picture::{MimeType, Picture, PictureType},
    prelude::*,
    tag::{Accessor, Tag},
};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result, Track,
    sources::YouTubeMusicSource,
    ytdlp::YtDlp,
};

/// Taille de chaque plage HTTP pour éviter la coupure YouTube au-delà du 1er Mo.
const DOWNLOAD_CHUNK: u64 = 1024 * 1024;
/// Taille maximale d'une pochette intégrée (5 Mo).
const MAX_COVER_BYTES: usize = 5 * 1024 * 1024;
/// Délai maximal d'une exécution `yt-dlp`.
const YTDLP_TIMEOUT: Duration = Duration::from_secs(180);

/// Entrée mémorisée dans `downloads.json` pour savoir quels titres en ligne sont déjà locaux.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedEntry {
    pub track_id: String,
    pub path: PathBuf,
}

/// Nettoie une chaîne pour qu'elle soit utilisable comme nom de fichier Windows/macOS/Linux.
pub fn sanitize_filename(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == ' ');
    let limited: String = trimmed.chars().take(72).collect();
    let safe = limited.trim_matches(|c: char| c == '.' || c == ' ');
    if safe.is_empty() {
        "audio".to_owned()
    } else if is_windows_reserved(safe) {
        format!("{safe}_")
    } else {
        safe.to_owned()
    }
}

fn is_windows_reserved(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

/// Empreinte FNV-1a 64 bits déterministe pour éviter les collisions entre morceaux homonymes.
pub fn short_id_hash(id: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")[..10].to_owned()
}

/// Chemin cible déterministe dans `dest_dir` pour un morceau donné.
pub fn target_path_for(dest_dir: &Path, track: &Track, ext: &str) -> PathBuf {
    let artist = sanitize_filename(&track.artist);
    let title = sanitize_filename(&track.title);
    let hash = short_id_hash(&track.id);
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    dest_dir.join(format!("{artist} - {title} [{hash}].{ext}"))
}

fn non_empty_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn temp_path_for(final_path: &Path) -> PathBuf {
    let name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("audio");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    final_path.with_file_name(format!(".{name}.{stamp}.part"))
}

/// Télécharge un flux audio YouTube localement dans `dest_dir` au format natif `.m4a`.
pub async fn download_youtube_audio(
    youtube: &YouTubeMusicSource,
    ytdlp: &YtDlp,
    client: &reqwest::Client,
    video_id: &str,
    track: &Track,
    dest_dir: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)?;
    let final_path = target_path_for(dest_dir, track, "m4a");
    if non_empty_file(&final_path) {
        return Ok(final_path);
    }

    let tmp_path = temp_path_for(&final_path);
    let mut last_err: Option<Error> = None;

    // 1. Desktop : si `yt-dlp` est installé localement, on l'essaie en premier.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if let Ok(program) = ytdlp.path().await {
            match download_with_ytdlp(&program, ytdlp, video_id, &tmp_path).await {
                Ok(()) if non_empty_file(&tmp_path) => {
                    return finalize_download(client, &tmp_path, &final_path, track).await;
                }
                Ok(()) => {
                    let _ = std::fs::remove_file(&tmp_path);
                    last_err = Some(Error::Other("yt-dlp did not produce an audio file".into()));
                }
                Err(err) => {
                    let _ = std::fs::remove_file(&tmp_path);
                    last_err = Some(err);
                }
            }
        }
    }

    // 2. Repli (desktop sans yt-dlp / échec) ou méthode principale (mobile) : flux HTTPS direct.
    let (url, size) = youtube
        .direct_download_url(video_id)
        .await
        .map_err(|err| last_err.take().unwrap_or(err))?;

    match download_url_to_file(client, &url, Some(size), &tmp_path).await {
        Ok(()) if non_empty_file(&tmp_path) => {
            finalize_download(client, &tmp_path, &final_path, track).await
        }
        Ok(()) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(Error::Other("Downloaded audio file is empty".into()))
        }
        Err(err) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(last_err.unwrap_or(err))
        }
    }
}

/// Télécharge un flux audio HTTP direct (ex. Jamendo quand `download_allowed` est vrai).
pub async fn download_http_audio(
    client: &reqwest::Client,
    url: &str,
    ext: &str,
    ranged_len: Option<u64>,
    track: &Track,
    dest_dir: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(dest_dir)?;
    let final_path = target_path_for(dest_dir, track, ext);
    if non_empty_file(&final_path) {
        return Ok(final_path);
    }
    let tmp_path = temp_path_for(&final_path);
    match download_url_to_file(client, url, ranged_len, &tmp_path).await {
        Ok(()) if non_empty_file(&tmp_path) => {
            finalize_download(client, &tmp_path, &final_path, track).await
        }
        Ok(()) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(Error::Other("Downloaded audio file is empty".into()))
        }
        Err(err) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(err)
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
async fn download_with_ytdlp(program: &Path, ytdlp: &YtDlp, video_id: &str, tmp_path: &Path) -> Result<()> {
    let url = format!("https://music.youtube.com/watch?v={video_id}");
    let out = tmp_path.to_string_lossy().into_owned();
    let base = vec![
        "-f".to_owned(),
        "140/bestaudio[ext=m4a]/bestaudio".to_owned(),
        "-o".to_owned(),
        out,
        "--quiet".to_owned(),
        "--no-warnings".to_owned(),
        "--no-playlist".to_owned(),
        "--no-part".to_owned(),
        "--force-overwrites".to_owned(),
    ];
    let js = ytdlp.js_runtime_args();

    // 1er essai rapide, 2e avec runtime JS si disponible, 3e avec la variante web_safari
    // reprise de YouTube-Music-Download (MIT).
    let mut attempts = vec![[base.clone(), vec![url.clone()]].concat()];
    if !js.is_empty() {
        attempts.push([base.clone(), js.clone(), vec![url.clone()]].concat());
    }
    let mut safari_args = base;
    safari_args.extend(js);
    safari_args.push("--extractor-args".to_owned());
    safari_args.push("youtube:player_client=default,web_safari;player_js_version=actual".to_owned());
    safari_args.push(url);
    attempts.push(safari_args);

    let mut last_msg = String::new();
    for args in attempts {
        let _ = std::fs::remove_file(tmp_path);
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(&args).kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        match tokio::time::timeout(YTDLP_TIMEOUT, cmd.output()).await {
            Ok(Ok(output)) if output.status.success() && non_empty_file(tmp_path) => return Ok(()),
            Ok(Ok(output)) => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                last_msg = if stderr.is_empty() {
                    format!("yt-dlp exited with {}", output.status)
                } else {
                    stderr
                };
            }
            Ok(Err(err)) => last_msg = err.to_string(),
            Err(_) => last_msg = "yt-dlp timed out".into(),
        }
    }

    Err(Error::Other(if last_msg.is_empty() {
        "yt-dlp download failed".into()
    } else {
        last_msg
    }))
}

async fn download_url_to_file(
    client: &reqwest::Client,
    url: &str,
    total_len: Option<u64>,
    tmp_path: &Path,
) -> Result<()> {
    let mut file = std::fs::File::create(tmp_path)?;
    if let Some(len) = total_len.filter(|&l| l > 0) {
        let mut pos = 0u64;
        while pos < len {
            let end = (pos + DOWNLOAD_CHUNK - 1).min(len - 1);
            let mut resp = client
                .get(url)
                .header(reqwest::header::RANGE, format!("bytes={pos}-{end}"))
                .send()
                .await?
                .error_for_status()?;
            let mut received = 0u64;
            while let Some(chunk) = resp.chunk().await? {
                file.write_all(&chunk)?;
                received += chunk.len() as u64;
            }
            if received == 0 {
                return Err(Error::Other("Audio stream ended before completion".into()));
            }
            pos += received;
        }
    } else {
        let mut resp = client.get(url).send().await?.error_for_status()?;
        while let Some(chunk) = resp.chunk().await? {
            file.write_all(&chunk)?;
        }
    }
    file.flush()?;
    Ok(())
}

async fn finalize_download(
    client: &reqwest::Client,
    tmp_path: &Path,
    final_path: &Path,
    track: &Track,
) -> Result<PathBuf> {
    if final_path.exists() {
        let _ = std::fs::remove_file(final_path);
    }
    std::fs::rename(tmp_path, final_path)?;

    // Tags et pochette intégrée : purement bonus, un échec ne compromet pas le fichier audio.
    let cover = fetch_cover(client, track.artwork.as_deref()).await;
    let path_for_tag = final_path.to_path_buf();
    let track_for_tag = track.clone();
    let _ = tokio::task::spawn_blocking(move || {
        write_tags(&path_for_tag, &track_for_tag, cover);
    })
    .await;

    Ok(final_path.to_path_buf())
}

async fn fetch_cover(client: &reqwest::Client, artwork: Option<&str>) -> Option<(Vec<u8>, MimeType)> {
    let url = artwork?.trim();
    let parsed = reqwest::Url::parse(url).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    let resp = tokio::time::timeout(Duration::from_secs(12), client.get(parsed).send())
        .await
        .ok()?
        .ok()?
        .error_for_status()
        .ok()?;
    let mime = match resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase()
    {
        s if s.contains("png") => MimeType::Png,
        s if s.contains("webp") => return None,
        _ => MimeType::Jpeg,
    };
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_COVER_BYTES {
        return None;
    }
    Some((bytes.to_vec(), mime))
}

fn write_tags(path: &Path, track: &Track, cover: Option<(Vec<u8>, MimeType)>) {
    let Ok(probe) = lofty::probe::Probe::open(path) else {
        return;
    };
    let Ok(probe) = probe.guess_file_type() else {
        return;
    };
    let Ok(mut tagged) = probe.read() else {
        return;
    };

    let tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let Some(tag) = tagged.primary_tag_mut() else {
        return;
    };

    if !track.title.trim().is_empty() {
        tag.set_title(track.title.trim().to_owned());
    }
    if !track.artist.trim().is_empty() {
        tag.set_artist(track.artist.trim().to_owned());
    }
    if let Some(album) = track.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        tag.set_album(album.to_owned());
    }
    if let Some(n) = track.track_number {
        tag.set_track(n);
    }
    if let Some(n) = track.disc_number {
        tag.set_disk(n);
    }
    if let Some((data, mime)) = cover {
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(Picture::unchecked(data).pic_type(PictureType::CoverFront).mime_type(mime).build());
    }

    let _ = tag.save_to_path(path, WriteOptions::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Location;

    #[test]
    fn sanitizes_windows_and_control_characters() {
        assert_eq!(sanitize_filename("Artist: \"Song\" / <Test>?*"), "Artist Song Test");
        assert_eq!(sanitize_filename("CON"), "CON_");
        assert_eq!(sanitize_filename("   ...  "), "audio");
    }

    #[test]
    fn target_path_is_deterministic_and_collision_safe() {
        let dir = Path::new("/tmp/veloly-dl");
        let a = Track {
            id: "deezer:1".into(),
            source: "deezer".into(),
            title: "Same Title".into(),
            artist: "Same Artist".into(),
            album: None,
            album_id: None,
            duration: Some(180.0),
            track_number: None,
            disc_number: None,
            artwork: None,
            has_cover: false,
            location: Location::Remote { remote_id: "1".into() },
            artists: Vec::new(),
            explicit: None,
            download_allowed: None,
            license_url: None,
        };
        let mut b = a.clone();
        b.id = "deezer:2".into();

        assert_eq!(target_path_for(dir, &a, "m4a"), target_path_for(dir, &a, "m4a"));
        assert_ne!(target_path_for(dir, &a, "m4a"), target_path_for(dir, &b, "m4a"));
        assert!(target_path_for(dir, &a, "m4a").extension().is_some_and(|e| e == "m4a"));
    }

    #[tokio::test]
    async fn offline_m4a_tags_cover_playlist_and_decode_work_without_network() {
        let ffmpeg = std::process::Command::new("ffmpeg").arg("-version").output();
        if ffmpeg.is_err() {
            eprintln!("skipping ffmpeg-based offline test: ffmpeg not found");
            return;
        }

        let dir = std::env::temp_dir().join(format!("veloly-offline-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let m4a = dir.join("sample.m4a");
        let jpg = dir.join("cover.jpg");

        // 1. Générer un vrai fichier audio M4A (AAC, 2 s) et une vraie image JPEG avec ffmpeg.
        let ok_audio = std::process::Command::new("ffmpeg")
            .args(["-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-c:a", "aac", "-b:a", "128k"])
            .arg(&m4a)
            .output()
            .unwrap();
        assert!(ok_audio.status.success(), "ffmpeg failed to generate m4a");

        let ok_img = std::process::Command::new("ffmpeg")
            .args(["-y", "-f", "lavfi", "-i", "color=c=0x9718ed:s=64x64:d=1", "-frames:v", "1"])
            .arg(&jpg)
            .output()
            .unwrap();
        assert!(ok_img.status.success(), "ffmpeg failed to generate jpg");
        let cover_bytes = std::fs::read(&jpg).unwrap();

        // 2. Écrire les métadonnées + pochette intégrée exactement comme après un téléchargement.
        let source_track = Track {
            id: "deezer:offline-test".into(),
            source: "deezer".into(),
            title: "Offline Song".into(),
            artist: "Local Artist".into(),
            album: Some("Test Album".into()),
            album_id: None,
            duration: Some(2.0),
            track_number: Some(1),
            disc_number: Some(1),
            artwork: None,
            has_cover: false,
            location: Location::Remote { remote_id: "offline-test".into() },
            artists: Vec::new(),
            explicit: None,
            download_allowed: None,
            license_url: None,
        };
        write_tags(&m4a, &source_track, Some((cover_bytes.clone(), MimeType::Jpeg)));

        // 3. Relire via LocalLibrary::read_track et read_cover (comme à l'ouverture de Veloly hors ligne).
        let read = crate::sources::local::read_track(&m4a).expect("read_track should read tagged m4a");
        assert_eq!(read.title, "Offline Song");
        assert_eq!(read.artist, "Local Artist");
        assert_eq!(read.album.as_deref(), Some("Test Album"));
        assert!(read.duration.is_some_and(|d| d >= 1.8 && d <= 2.5));
        assert!(read.has_cover, "embedded cover must be detected offline");
        assert!(matches!(read.location, Location::File { .. }));
        let (embedded_bytes, mime) = crate::sources::local::read_cover(&m4a).expect("read_cover must extract embedded cover");
        assert_eq!(mime, "image/jpeg");
        assert_eq!(embedded_bytes.len(), cover_bytes.len());

        // 4. Vérifier que le fichier est résolu localement (StreamData::File) et décodable par rodio/symphonia sans réseau.
        let lib = crate::sources::LocalLibrary::new();
        assert_eq!(lib.add_folder(dir.clone()), 1);
        let stream = crate::MusicSource::resolve(&lib, &read).await.expect("local resolve must succeed");
        match stream {
            crate::StreamData::File(p) => {
                assert_eq!(p, m4a);
                let decoder = crate::player::decode_file(&p).expect("player::decode_file must decode tagged m4a offline");
                let sample_count = Iterator::take(decoder, 1024).count();
                assert_eq!(sample_count, 1024, "decoded audio must produce real PCM samples");
            }
            _ => panic!("expected StreamData::File for offline playback"),
        }

        // 5. Synchroniser dans la playlist système Downloaded Music.
        let coll = crate::Collection::load(&dir.join("collection.json"));
        let data = coll.sync_downloaded_playlist(vec![read.clone()]).unwrap();
        let pl = data.playlists.iter().find(|p| p.id == crate::collection::DOWNLOADED_PLAYLIST_ID).unwrap();
        assert_eq!(pl.name, crate::collection::DOWNLOADED_PLAYLIST_NAME);
        assert_eq!(pl.tracks.len(), 1);
        assert_eq!(pl.tracks[0].title, "Offline Song");
        assert!(pl.tracks[0].has_cover);
        assert!(pl.tracks[0].artwork.is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
