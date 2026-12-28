//! Couche Tauri : expose le cœur (`yato-core`) à l'interface. Aucune logique métier ici.

#[cfg(target_os = "android")]
mod android_media;
mod cover;
mod discord_presence;
#[cfg(any(desktop, target_os = "ios"))]
mod media;
mod settings;

use std::{
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use yato_core::{
    ArtistRef, Collection, CollectionData, FavoriteAlbum, FavoriteArtist, Controller, Error, ListenLog, ListenLogData, ListenTracker, MusicSource, Period, RecentSearches, Repeat, Session,
    Location, Snapshot, SourceInfo, SourceRegistry, Stats, Track,
    collection::DOWNLOADED_PLAYLIST_ID,
    discover::{self, Discover, Section},
    downloader::{self, DownloadedEntry},
    lyrics::{Lyrics, LyricsClient},
    sources::{
        DeezerSource, LocalLibrary, YouTubeMusicSource,
        deezer::{AlbumPage, ArtistPage},
        read_cover,
    },
    ytdlp::{YtDlp, YtDlpStatus},
};
use percent_encoding::percent_decode_str;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use settings::Settings;
use tauri::{Emitter, Manager, RunEvent, State, http};
use tauri_plugin_fs::FsExt;

type Res<T> = Result<T, Error>;

struct AppState {
    controller: Arc<Controller>,
    lyrics: LyricsClient,
    ytdlp: Arc<YtDlp>,
    library: Arc<LocalLibrary>,
    /// Source d'infos : fiches d'artistes et albums.
    deezer: Arc<DeezerSource>,
    /// Catalogue Jamendo.
    jamendo: Arc<yato_core::sources::JamendoSource>,
    collection: Collection,
    /// Journal des écoutes (page Stats, récap de l'année).
    listens: ListenLog,
    /// Page Découvrir : sections en cache.
    discover: Arc<Discover>,
    /// Suivi de l'écoute en cours, pour noter sa durée réelle.
    tracker: Mutex<ListenTracker>,
    searches: RecentSearches,
    youtube: Arc<YouTubeMusicSource>,
    client: yato_core::reqwest::Client,
    cache_path: PathBuf,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    /// Écoute en cours, gardée pour le prochain lancement.
    session_path: PathBuf,
    /// Téléchargements 100 % locaux pour écoute hors ligne.
    downloads_dir: PathBuf,
    downloads_path: PathBuf,
    downloads: Mutex<Vec<DownloadedEntry>>,
    downloading: Mutex<HashSet<String>>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioImportReport {
    imported: usize,
    duplicates: usize,
    failed: usize,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncSnapshot {
    version: u8,
    collection: CollectionData,
    listen_log: ListenLogData,
    settings: Settings,
}

fn portable_track(track: &Track) -> Track {
    let mut portable = track.clone();
    strip_local_artwork(&mut portable.artwork);
    if matches!(portable.location, Location::File { .. }) {
        let fingerprint = format!("{}\n{}\n{}\n{}", portable.title, portable.artist, portable.album.as_deref().unwrap_or(""), portable.duration.unwrap_or_default());
        let hash = Sha256::digest(fingerprint.as_bytes());
        let id = hash.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        portable.id = format!("local-sync:{id}");
        portable.source = "local".into();
        portable.location = Location::File { path: PathBuf::new() };
        if portable.artwork.is_none() {
            portable.has_cover = false;
        }
    }
    portable
}

fn strip_local_artwork(artwork: &mut Option<String>) {
    let Some(value) = artwork.as_deref() else { return; };
    let bytes = value.as_bytes();
    let windows_path = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let local_path = value.starts_with('/') || value.starts_with("\\\\") || windows_path;
    let local_uri = ["data:", "file:", "content:", "asset:"]
        .iter()
        .any(|scheme| value.to_ascii_lowercase().starts_with(scheme));
    if local_path || local_uri {
        *artwork = None;
    }
}

fn portable_collection(mut collection: CollectionData) -> CollectionData {
    // La playlist système Downloaded Music référence exclusivement des fichiers locaux de cet appareil.
    collection.playlists.retain(|playlist| playlist.id != DOWNLOADED_PLAYLIST_ID);
    for track in &mut collection.liked { *track = portable_track(track); }
    for playlist in &mut collection.playlists {
        for track in &mut playlist.tracks { *track = portable_track(track); }
        strip_local_artwork(&mut playlist.cover);
    }
    for played in &mut collection.history { played.track = portable_track(&played.track); }
    for artist in &mut collection.favorite_artists { strip_local_artwork(&mut artist.picture); }
    for album in &mut collection.favorite_albums { strip_local_artwork(&mut album.cover); }
    for page in &mut collection.viewed_pages { strip_local_artwork(&mut page.artwork); }
    collection
}

fn local_audio_fingerprint(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut digest = Sha256::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        match std::io::Read::read(&mut file, &mut chunk)? {
            0 => break,
            n => digest.update(&chunk[..n]),
        }
    }
    Ok(format!("{:x}", digest.finalize()))
}

impl AppState {
    fn save_session(&self) {
        if self.settings.lock().resume {
            let _ = settings::save(&self.session_path, &self.controller.session());
        }
    }
}

const SEARCH_LIMIT: usize = 50;

// ---------- Bibliothèque ----------

#[tauri::command]
fn list_sources(state: State<'_, AppState>) -> Vec<SourceInfo> {
    state.controller.sources().list()
}

#[tauri::command]
fn library_tracks(state: State<'_, AppState>) -> Vec<Track> {
    state.library.tracks()
}

#[tauri::command]
fn library_size(state: State<'_, AppState>) -> u64 {
    state.library.size_bytes()
}

#[tauri::command]
fn library_folders(state: State<'_, AppState>) -> Vec<PathBuf> {
    state.library.folders()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryHealth {
    missing_files: usize,
    missing_folders: Vec<PathBuf>,
}

#[tauri::command]
async fn library_health(state: State<'_, AppState>) -> Res<LibraryHealth> {
    let library = state.library.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let missing_folders = library.folders().into_iter().filter(|path| !path.is_dir()).collect();
        let mut seen = HashSet::new();
        let missing_files = library.tracks().into_iter().filter_map(|track| match track.location {
            Location::File { path } if seen.insert(path.clone()) && !path.is_file() => Some(path),
            _ => None,
        }).count();
        Ok::<LibraryHealth, Error>(LibraryHealth { missing_files, missing_folders })
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))?
}

/// Lance une opération de scan hors du thread de l'interface, puis sauvegarde le cache.
async fn with_library<T, F>(state: &AppState, f: F) -> Res<T>
where
    T: Send + 'static,
    F: FnOnce(&LocalLibrary) -> T + Send + 'static,
{
    let lib = state.library.clone();
    let cache = state.cache_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let n = f(&lib);
        lib.save(&cache)?;
        Ok(n)
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))?
}

#[tauri::command]
async fn add_folder(state: State<'_, AppState>, path: PathBuf) -> Res<usize> {
    with_library(&state, move |lib| lib.add_folder(path)).await
}

/// Copie les fichiers choisis dans le sélecteur mobile dans l'espace privé de Veloly, puis les
/// ajoute à la bibliothèque. Le plugin fs sait lire les `content://` Android et les URL iOS.
#[tauri::command]
async fn import_audio_files(app: tauri::AppHandle, state: State<'_, AppState>, paths: Vec<String>) -> Res<AudioImportReport> {
    if paths.len() > 250 {
        return Err(Error::Other("Choose at most 250 audio files at a time".into()));
    }
    if paths.is_empty() {
        return Ok(AudioImportReport { imported: 0, duplicates: 0, failed: 0 });
    }

    let imported_dir = app.path().app_data_dir()
        .map_err(|e| Error::Other(e.to_string()))?
        .join("Veloly")
        .join("Imported audio");
    std::fs::create_dir_all(&imported_dir).map_err(|e| Error::Other(e.to_string()))?;

    let fs_app = app.clone();
    let target_dir = imported_dir.clone();
    let copied = tauri::async_runtime::spawn_blocking(move || {
        let mut report = AudioImportReport { imported: 0, duplicates: 0, failed: 0 };
        // Re-hash legacy timestamp-named imports once, so duplicate checks keep working after
        // upgrading from builds that did not use content-addressed filenames.
        let mut known_fingerprints = HashSet::new();
        if let Ok(entries) = std::fs::read_dir(&target_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() || path.extension().and_then(|ext| ext.to_str()) != Some("veloly-audio") {
                    continue;
                }
                let named_fingerprint = path.file_stem().and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix("audio-"))
                    .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
                    .map(str::to_ascii_lowercase);
                if let Some(fingerprint) = named_fingerprint.or_else(|| local_audio_fingerprint(&path).ok()) {
                    known_fingerprints.insert(fingerprint);
                }
            }
        }
        for (index, source) in paths.into_iter().enumerate() {
            // Accept only file locations returned by the native picker, never arbitrary URL schemes.
            if source.contains("://")
                && !(source.starts_with("content://") || source.starts_with("file://"))
            {
                report.failed += 1;
                continue;
            }
            let source_path = match tauri_plugin_fs::FilePath::from_str(&source) {
                Ok(path) => path,
                Err(error) => {
                    eprintln!("bibliothèque : chemin mobile ignoré : {error}");
                    report.failed += 1;
                    continue;
                }
            };
            let mut input = match fs_app.fs().open(source_path, tauri_plugin_fs::OpenOptions::new()) {
                Ok(file) => file,
                Err(error) => {
                    eprintln!("bibliothèque : fichier mobile ignoré : {error}");
                    report.failed += 1;
                    continue;
                }
            };
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos());
            let temporary = target_dir.join(format!(".import-{stamp}-{index}.tmp"));
            let mut output = match std::fs::File::create(&temporary) {
                Ok(file) => file,
                Err(error) => {
                    eprintln!("bibliothèque : fichier temporaire mobile impossible : {error}");
                    report.failed += 1;
                    continue;
                }
            };
            match std::io::copy(&mut input, &mut output) {
                Ok(bytes) if bytes > 0 => {}
                Ok(_) => {
                    let _ = std::fs::remove_file(temporary);
                    report.failed += 1;
                    continue;
                }
                Err(error) => {
                    let _ = std::fs::remove_file(temporary);
                    eprintln!("bibliothèque : copie mobile ignorée : {error}");
                    report.failed += 1;
                    continue;
                }
            }
            if let Err(error) = output.flush() {
                let _ = std::fs::remove_file(temporary);
                eprintln!("bibliothèque : écriture mobile ignorée : {error}");
                report.failed += 1;
                continue;
            }
            drop(output);

            let fingerprint = match local_audio_fingerprint(&temporary) {
                Ok(fingerprint) => fingerprint,
                Err(error) => {
                    let _ = std::fs::remove_file(&temporary);
                    eprintln!("bibliothèque : vérification du fichier ignorée : {error}");
                    report.failed += 1;
                    continue;
                }
            };
            let destination = target_dir.join(format!("audio-{fingerprint}.veloly-audio"));
            if known_fingerprints.contains(&fingerprint) || destination.exists() {
                let _ = std::fs::remove_file(&temporary);
                report.duplicates += 1;
            } else if let Err(error) = std::fs::rename(&temporary, &destination) {
                let _ = std::fs::remove_file(&temporary);
                eprintln!("bibliothèque : installation du fichier ignorée : {error}");
                report.failed += 1;
            } else {
                known_fingerprints.insert(fingerprint);
                report.imported += 1;
            }
        }
        Ok::<AudioImportReport, Error>(report)
    }).await.map_err(|e| Error::Other(e.to_string()))??;

    with_library(&state, move |lib| {
        lib.add_folder(imported_dir);
        copied
    }).await
}

#[tauri::command]
async fn remove_folder(state: State<'_, AppState>, path: PathBuf) -> Res<usize> {
    with_library(&state, move |lib| lib.remove_folder(&path)).await
}

#[tauri::command]
async fn rescan(state: State<'_, AppState>) -> Res<usize> {
    with_library(&state, |lib| lib.rescan()).await
}

#[tauri::command]
async fn edit_track_tags(
    state: State<'_, AppState>,
    path: PathBuf,
    title: String,
    artist: String,
    album: Option<String>,
) -> Res<usize> {
    let target = path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        yato_core::sources::local::write_tags(&target, &title, &artist, album.as_deref(), None)
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))??;
    with_library(&state, |lib| lib.rescan()).await
}

// ---------- Téléchargements 100 % locaux ----------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadResult {
    entry: DownloadedEntry,
    track: Track,
    collection: CollectionData,
}

fn prune_downloads(entries: &mut Vec<DownloadedEntry>) -> bool {
    let before = entries.len();
    entries.retain(|entry| entry.path.is_file());
    entries.len() != before
}

fn read_downloaded_tracks(entries: &[DownloadedEntry]) -> Vec<Track> {
    let mut tracks = Vec::with_capacity(entries.len());
    for entry in entries {
        if !entry.path.is_file() {
            continue;
        }
        if let Some(track) = yato_core::sources::local::read_track(&entry.path) {
            tracks.push(track);
        }
    }
    tracks
}

fn reconcile_downloaded_playlist(state: &AppState) -> Res<CollectionData> {
    let entries = {
        let mut list = state.downloads.lock();
        if prune_downloads(&mut list) {
            let _ = settings::save(&state.downloads_path, &*list);
        }
        list.clone()
    };
    let tracks = read_downloaded_tracks(&entries);
    state.collection.sync_downloaded_playlist(tracks)
}

#[tauri::command]
fn sync_downloaded_playlist(app: tauri::AppHandle, state: State<'_, AppState>) -> Res<CollectionData> {
    let collection = reconcile_downloaded_playlist(&state)?;
    let _ = app.emit("collection", &collection);
    Ok(collection)
}

#[tauri::command]
fn list_downloads(state: State<'_, AppState>) -> Vec<DownloadedEntry> {
    let mut list = state.downloads.lock();
    if prune_downloads(&mut list) {
        let _ = settings::save(&state.downloads_path, &*list);
    }
    list.clone()
}

#[tauri::command]
fn downloads_folder(state: State<'_, AppState>) -> PathBuf {
    state.downloads_dir.clone()
}

#[tauri::command]
async fn download_track(app: tauri::AppHandle, state: State<'_, AppState>, track: Track) -> Res<DownloadResult> {
    if track.source == "local" || matches!(track.location, Location::File { .. }) {
        return Err(Error::Other("This track is already local".into()));
    }

    // Si déjà téléchargé et encore présent sur disque, on resynchronise la playlist et on renvoie l'entrée.
    {
        let existing = {
            let mut list = state.downloads.lock();
            if prune_downloads(&mut list) {
                let _ = settings::save(&state.downloads_path, &*list);
            }
            list.iter().find(|e| e.track_id == track.id).cloned()
        };
        if let Some(entry) = existing {
            let collection = reconcile_downloaded_playlist(&state)?;
            let local_track = yato_core::sources::local::read_track(&entry.path)
                .ok_or_else(|| Error::Other("Downloaded file could not be read".into()))?;
            let _ = app.emit("collection", &collection);
            return Ok(DownloadResult { entry, track: local_track, collection });
        }
    }

    // Anti-doublon si l'utilisateur clique deux fois rapidement.
    if !state.downloading.lock().insert(track.id.clone()) {
        return Err(Error::Other("Download already in progress".into()));
    }
    struct InflightGuard<'a>(&'a Mutex<HashSet<String>>, String);
    impl Drop for InflightGuard<'_> {
        fn drop(&mut self) {
            self.0.lock().remove(&self.1);
        }
    }
    let _guard = InflightGuard(&state.downloading, track.id.clone());

    let downloads_dir = state.downloads_dir.clone();
    let result = match track.source.as_str() {
        "youtube" => {
            let video_id = match &track.location {
                Location::Remote { remote_id } if !remote_id.is_empty() => remote_id.clone(),
                _ => return Err(Error::Other("Missing YouTube track ID".into())),
            };
            downloader::download_youtube_audio(
                &state.youtube,
                &state.ytdlp,
                &state.client,
                &video_id,
                &track,
                &downloads_dir,
            )
            .await
        }
        "deezer" => {
            let video_id = state.deezer.youtube_id(&track).await?;
            downloader::download_youtube_audio(
                &state.youtube,
                &state.ytdlp,
                &state.client,
                &video_id,
                &track,
                &downloads_dir,
            )
            .await
        }
        "jamendo" => {
            if track.download_allowed == Some(false) {
                return Err(Error::Other("This Jamendo artist disabled offline downloads".into()));
            }
            match state.jamendo.resolve(&track).await? {
                yato_core::StreamData::Http { url, ranged_len, .. } => {
                    downloader::download_http_audio(&state.client, &url, "mp3", ranged_len, &track, &downloads_dir).await
                }
                _ => Err(Error::Other("Unsupported Jamendo stream".into())),
            }
        }
        other => Err(Error::Other(format!("Downloads are not supported for source \"{other}\""))),
    }?;

    let entry = DownloadedEntry { track_id: track.id.clone(), path: result.clone() };
    let list_snapshot = {
        let mut list = state.downloads.lock();
        list.retain(|e| e.track_id != entry.track_id);
        list.push(entry.clone());
        let _ = settings::save(&state.downloads_path, &*list);
        list.clone()
    };

    let dir_for_scan = downloads_dir.clone();
    with_library(&state, move |lib| {
        lib.add_folder(dir_for_scan);
    })
    .await?;

    let local_track = yato_core::sources::local::read_track(&result)
        .ok_or_else(|| Error::Other("Downloaded file could not be read".into()))?;
    let collection = reconcile_downloaded_playlist(&state)?;

    let _ = app.emit("downloads", &list_snapshot);
    let _ = app.emit("collection", &collection);
    Ok(DownloadResult { entry, track: local_track, collection })
}

#[tauri::command]
async fn remove_download(app: tauri::AppHandle, state: State<'_, AppState>, track_id: String) -> Res<bool> {
    let target = {
        let mut list = state.downloads.lock();
        let found = list.iter().position(|e| e.track_id == track_id).map(|i| list.remove(i));
        if found.is_some() {
            let _ = settings::save(&state.downloads_path, &*list);
        }
        found
    };
    let Some(entry) = target else {
        return Ok(false);
    };

    // Sécurité : ne jamais supprimer un fichier hors du dossier Downloads de Veloly.
    let base = std::fs::canonicalize(&state.downloads_dir).ok();
    let candidate = std::fs::canonicalize(&entry.path).ok();
    if let (Some(base), Some(candidate)) = (base, candidate) {
        if candidate.starts_with(&base) && candidate.is_file() {
            let _ = std::fs::remove_file(&candidate);
        }
    }

    with_library(&state, |lib| {
        lib.rescan();
    })
    .await?;

    let list_snapshot = state.downloads.lock().clone();
    let collection = reconcile_downloaded_playlist(&state)?;
    let _ = app.emit("downloads", &list_snapshot);
    let _ = app.emit("collection", &collection);
    Ok(true)
}

// ---------- Collection : likes et playlists ----------
// Chaque commande renvoie la collection entière : l'interface la remplace d'un bloc.

#[tauri::command]
fn collection(state: State<'_, AppState>) -> CollectionData {
    state.collection.get()
}

#[tauri::command]
fn export_collection(state: State<'_, AppState>, path: PathBuf) -> Res<()> {
    let json = serde_json::to_vec_pretty(&state.collection.get()).map_err(|e| Error::Other(e.to_string()))?;
    std::fs::write(path, json).map_err(|e| Error::Other(e.to_string()))
}

#[tauri::command]
fn export_collection_data(state: State<'_, AppState>) -> Res<String> {
    serde_json::to_string_pretty(&state.collection.get()).map_err(|e| Error::Other(e.to_string()))
}

#[tauri::command]
fn import_collection(state: State<'_, AppState>, path: PathBuf) -> Res<CollectionData> {
    const MAX_BACKUP_BYTES: u64 = 100 * 1024 * 1024;
    let metadata = std::fs::metadata(&path).map_err(|e| Error::Other(e.to_string()))?;
    if metadata.len() > MAX_BACKUP_BYTES {
        return Err(Error::Other("collection backup is larger than 100 MiB".into()));
    }
    let bytes = std::fs::read(path).map_err(|e| Error::Other(e.to_string()))?;
    let data: CollectionData = serde_json::from_slice(&bytes).map_err(|e| Error::Other(e.to_string()))?;
    state.collection.replace(data)?;
    reconcile_downloaded_playlist(&state)
}

#[tauri::command]
fn import_collection_data(state: State<'_, AppState>, data: String) -> Res<CollectionData> {
    const MAX_BACKUP_BYTES: usize = 100 * 1024 * 1024;
    if data.len() > MAX_BACKUP_BYTES {
        return Err(Error::Other("collection backup is larger than 100 MiB".into()));
    }
    let collection: CollectionData = serde_json::from_str(&data).map_err(|e| Error::Other(e.to_string()))?;
    state.collection.replace(collection)?;
    reconcile_downloaded_playlist(&state)
}

#[tauri::command]
fn export_sync_snapshot(state: State<'_, AppState>) -> Res<String> {
    let mut listen_log = state.listens.export_data();
    let mut id_map = std::collections::HashMap::new();
    for track in &mut listen_log.tracks {
        let safe = portable_track(track);
        id_map.insert(track.id.clone(), safe.id.clone());
        *track = safe;
    }
    for listen in listen_log.listens.iter_mut().chain(listen_log.skips.iter_mut()) {
        if let Some(id) = id_map.get(&listen.id) { listen.id = id.clone(); }
    }
    let mut portable_settings = state.settings.lock().clone();
    portable_settings.output_device = None;
    portable_settings.output_profiles.clear();
    serde_json::to_string(&SyncSnapshot {
        version: 1,
        collection: portable_collection(state.collection.get()),
        listen_log,
        settings: portable_settings,
    }).map_err(|error| Error::Other(error.to_string()))
}

#[tauri::command]
fn import_sync_snapshot(app: tauri::AppHandle, state: State<'_, AppState>, data: String) -> Res<CollectionData> {
    const MAX_SYNC_BYTES: usize = 100 * 1024 * 1024;
    if data.len() > MAX_SYNC_BYTES { return Err(Error::Other("sync snapshot is larger than 100 MiB".into())); }
    let mut incoming: SyncSnapshot = serde_json::from_str(&data).map_err(|error| Error::Other(error.to_string()))?;
    if incoming.version != 1 { return Err(Error::Other("unsupported sync snapshot version".into())); }

    // Make a local recovery copy before any remote data can replace this install.
    let backup_dir = state.settings_path.parent().ok_or_else(|| Error::Other("sync backup path unavailable".into()))?.join("sync-backups");
    std::fs::create_dir_all(&backup_dir).map_err(|error| Error::Other(error.to_string()))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |duration| duration.as_millis());
    let backup = SyncSnapshot {
        version: 1,
        collection: state.collection.get(),
        listen_log: state.listens.export_data(),
        settings: state.settings.lock().clone(),
    };
    let backup_path = backup_dir.join(format!("before-sync-{now}.json"));
    std::fs::write(&backup_path, serde_json::to_vec(&backup).map_err(|error| Error::Other(error.to_string()))?)
        .map_err(|error| Error::Other(error.to_string()))?;

    // Reconnect metadata-only local entries to matching files already indexed on this device.
    let local_tracks = state.library.tracks();
    let mut id_map = std::collections::HashMap::new();
    let mut remap = |track: &mut Track| {
        if track.source != "local" || !matches!(track.location, Location::File { .. }) { return; }
        let old_id = track.id.clone();
        let matched = local_tracks.iter().find(|local| {
            local.title.eq_ignore_ascii_case(&track.title)
                && local.artist.eq_ignore_ascii_case(&track.artist)
                && local.album.as_deref().unwrap_or("").eq_ignore_ascii_case(track.album.as_deref().unwrap_or(""))
                && local.duration.zip(track.duration).is_none_or(|(a, b)| (a - b).abs() <= 5.0)
        });
        if let Some(local) = matched {
            *track = local.clone();
            id_map.insert(old_id, local.id.clone());
        }
    };
    for track in &mut incoming.collection.liked { remap(track); }
    for playlist in &mut incoming.collection.playlists { for track in &mut playlist.tracks { remap(track); } }
    for played in &mut incoming.collection.history { remap(&mut played.track); }
    for track in &mut incoming.listen_log.tracks { remap(track); }
    for listen in incoming.listen_log.listens.iter_mut().chain(incoming.listen_log.skips.iter_mut()) {
        if let Some(id) = id_map.get(&listen.id) { listen.id = id.clone(); }
    }

    let _ = state.collection.replace(incoming.collection)?;
    let collection = reconcile_downloaded_playlist(&state)?;
    state.listens.replace_data(incoming.listen_log)?;
    let mut settings = incoming.settings;
    let current = state.settings.lock().clone();
    settings.output_device = current.output_device;
    settings.output_profiles = current.output_profiles;
    settings.fx = settings.fx.clamped();
    settings.retire_removed_sound_options();
    settings.customization.sanitize();
    state.jamendo.set_client_id(settings.jamendo_client_id.clone());
    state.controller.set_crossfade(settings.crossfade);
    state.controller.set_fx(settings.fx);
    *state.settings.lock() = settings.clone();
    settings::save(&state.settings_path, &settings)?;
    let _ = app.emit("collection", collection.clone());
    Ok(collection)
}

#[tauri::command]
fn toggle_like(state: State<'_, AppState>, track: Track) -> Res<CollectionData> {
    state.collection.toggle_like(track)
}

#[tauri::command]
fn toggle_favorite_artist(state: State<'_, AppState>, artist: FavoriteArtist) -> Res<CollectionData> {
    state.collection.toggle_favorite_artist(artist)
}

#[tauri::command]
fn toggle_favorite_album(state: State<'_, AppState>, album: FavoriteAlbum) -> Res<CollectionData> {
    state.collection.toggle_favorite_album(album)
}

#[tauri::command]
fn record_page_view(state: State<'_, AppState>, kind: String, id: String, name: String, artist: Option<String>, artwork: Option<String>) -> Res<CollectionData> {
    state.collection.record_page_view(kind, id, name, artist, artwork)
}

#[tauri::command]
fn create_playlist(state: State<'_, AppState>, name: String, tracks: Option<Vec<Track>>) -> Res<CollectionData> {
    state.collection.create_playlist(name, tracks.unwrap_or_default())
}

#[tauri::command]
fn rename_playlist(state: State<'_, AppState>, id: String, name: String) -> Res<CollectionData> {
    state.collection.rename_playlist(&id, name)
}

#[tauri::command]
fn set_playlist_cover(state: State<'_, AppState>, id: String, cover: Option<String>) -> Res<CollectionData> {
    state.collection.set_playlist_cover(&id, cover)
}

#[tauri::command]
fn delete_playlist(state: State<'_, AppState>, id: String) -> Res<CollectionData> {
    state.collection.delete_playlist(&id)
}

#[tauri::command]
fn add_to_playlist(state: State<'_, AppState>, id: String, tracks: Vec<Track>) -> Res<CollectionData> {
    state.collection.add_to_playlist(&id, tracks)
}

#[tauri::command]
fn remove_from_playlist(state: State<'_, AppState>, id: String, index: usize) -> Res<CollectionData> {
    state.collection.remove_from_playlist(&id, index)
}

#[tauri::command]
fn clear_history(state: State<'_, AppState>) -> Res<CollectionData> {
    state.collection.clear_history()
}

/// Résultat d'un import : la collection à jour, la nouvelle playlist, et ce qui manque.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportResult {
    collection: CollectionData,
    id: Option<String>,
    added: usize,
    missing: usize,
    /// Les morceaux sont allés dans les titres likés (liens de morceaux Spotify).
    liked: bool,
}

/// Importe une playlist depuis un lien (Spotify, Deezer, YouTube Music) et la crée ici.
/// L'avancement (recherche des morceaux Spotify) arrive par l'événement `import-progress`.
#[tauri::command]
async fn import_playlist(app: tauri::AppHandle, state: State<'_, AppState>, url: String) -> Res<ImportResult> {
    let progress = |done: usize, total: usize| {
        let _ = app.emit("import-progress", (done, total));
    };
    let found = yato_core::import::import(&url, &state.client, &state.deezer, &state.youtube, progress).await?;
    if found.tracks.is_empty() {
        return Err(Error::Other("None of the songs in this playlist could be found.".into()));
    }
    if found.liked {
        let before = state.collection.get().liked.len();
        let collection = state.collection.like_all(found.tracks)?;
        let added = collection.liked.len() - before;
        return Ok(ImportResult { collection, id: None, added, missing: found.missing, liked: true });
    }
    let added = found.tracks.len();
    let mut collection = state.collection.create_playlist(found.name, found.tracks)?;
    let id = collection.playlists.last().map(|p| p.id.clone());
    if let (Some(id), Some(cover)) = (&id, found.cover) {
        // Une image refusée n'empêche pas l'import : la mosaïque reste.
        if let Ok(c) = state.collection.set_playlist_cover(id, Some(cover)) {
            collection = c;
        }
    }
    Ok(ImportResult { collection, id, added, missing: found.missing, liked: false })
}

// ---------- Statistiques d'écoute ----------

/// Statistiques d'une période. `offset` : décalage de l'heure locale sur UTC, en minutes.
#[tauri::command]
fn listening_stats(state: State<'_, AppState>, period: Period, offset: i32) -> Stats {
    state.listens.stats(period, offset)
}

#[tauri::command]
fn clear_stats(state: State<'_, AppState>) -> Res<()> {
    state.listens.clear()
}

// ---------- Découvrir ----------

/// Sections de la page Découvrir, tout de suite (contenu en cache, éventuellement un peu ancien,
/// ou vide en attendant). Si le cache a vieilli, elles sont recalculées en arrière-plan et
/// arrivent une à une par l'événement `discover-section`. `offset` : décalage de l'heure locale
/// sur UTC, en minutes (le choix des sections change à minuit).
async fn fetch_radio_tracks(deezer: &DeezerSource, track: &Track, exclude: &HashSet<String>, limit: usize) -> Vec<Track> {
    let mut artist_id = track
        .artists
        .first()
        .and_then(|a| a.id.clone())
        .filter(|id| !id.is_empty());
    if artist_id.is_none() {
        let name = track.artists.first().map_or(track.artist.as_str(), |a| a.name.as_str());
        if !name.trim().is_empty() && !name.eq_ignore_ascii_case("Unknown artist") {
            artist_id = deezer.find_artist_id(name).await.ok().flatten();
        }
    }
    let Some(id) = artist_id else {
        return Vec::new();
    };
    let mut candidates = deezer.artist_radio(&id, limit + 8).await.unwrap_or_default();
    if candidates.is_empty() {
        candidates = deezer.artist_top(&id, limit + 5).await.unwrap_or_default();
    }
    let mut seen = exclude.clone();
    seen.insert(track.id.clone());
    candidates
        .into_iter()
        .filter(|t| seen.insert(t.id.clone()))
        .take(limit)
        .collect()
}

#[tauri::command]
async fn autoplay_radio(state: State<'_, AppState>, track: Track) -> Res<Vec<Track>> {
    let exclude: HashSet<String> = state.controller.snapshot().up_next.into_iter().map(|q| q.track.id).collect();
    Ok(fetch_radio_tracks(&state.deezer, &track, &exclude, 15).await)
}

#[tauri::command]
fn discover(app: tauri::AppHandle, state: State<'_, AppState>, force: bool, offset: i32) -> Vec<Section> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let day = (now as i64 + i64::from(offset) * 60_000).div_euclid(86_400_000);
    let profile = discover::profile_from(&state.listens, &state.collection.get(), now);
    let plan = discover::plan(&profile, day);
    let (sections, stale) = state.discover.page(&plan, now, force);
    if stale && state.discover.claim(&plan) {
        let (engine, deezer) = (state.discover.clone(), state.deezer.clone());
        tauri::async_runtime::spawn(async move {
            engine
                .build(deezer, plan, &profile, now, day, |s| {
                    let _ = app.emit("discover-section", s);
                })
                .await;
        });
    }
    sections
}

// ---------- Recherches récentes ----------

#[tauri::command]
fn recent_searches(state: State<'_, AppState>) -> Vec<String> {
    state.searches.get()
}

#[tauri::command]
fn add_recent_search(state: State<'_, AppState>, query: String) -> Res<Vec<String>> {
    state.searches.add(&query)
}

#[tauri::command]
fn remove_recent_search(state: State<'_, AppState>, query: String) -> Res<Vec<String>> {
    state.searches.remove(&query)
}

#[tauri::command]
fn clear_recent_searches(state: State<'_, AppState>) -> Res<Vec<String>> {
    state.searches.clear()
}

// ---------- Réglages ----------

#[cfg(desktop)]
static MINI_PLAYER_BOUNDS: std::sync::OnceLock<Mutex<Option<(i32, i32, u32, u32)>>> =
    std::sync::OnceLock::new();

#[tauri::command]
fn set_mini_player(app: tauri::AppHandle, enabled: bool) -> Res<()> {
    #[cfg(desktop)]
    {
        if let Some(window) = app.get_webview_window("main") {
            if enabled {
                let saved = MINI_PLAYER_BOUNDS.get_or_init(|| Mutex::new(None));
                if saved.lock().is_none() {
                    if let (Ok(position), Ok(size)) = (window.outer_position(), window.outer_size()) {
                        *saved.lock() = Some((position.x, position.y, size.width, size.height));
                    }
                }
                let _ = window.set_always_on_top(true);
                let _ = window.set_decorations(false);
                let _ = window.set_shadow(false);
                let _ = window.set_resizable(false);
                let _ = window.set_min_size(Some(tauri::LogicalSize::new(408.0, 72.0)));
                set_widget_bounds(&window, 430.0, 72.0);
            } else {
                let _ = window.set_always_on_top(false);
                let _ = window.set_decorations(true);
                let _ = window.set_shadow(true);
                let _ = window.set_resizable(true);
                let _ = window.set_min_size(Some(tauri::LogicalSize::new(880.0, 560.0)));
                if let Some((x, y, width, height)) = MINI_PLAYER_BOUNDS
                    .get_or_init(|| Mutex::new(None))
                    .lock()
                    .take()
                {
                    let _ = window.set_size(tauri::PhysicalSize::new(width, height));
                    let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
                } else {
                    let _ = window.set_size(tauri::LogicalSize::new(1240.0, 780.0));
                    let _ = window.center();
                }
            }
        }
    }
    #[cfg(not(desktop))]
    let _ = (app, enabled);
    Ok(())
}

/// Keeps the compact widget attached to the lower-right corner, above the Windows taskbar.
#[cfg(desktop)]
fn set_widget_bounds(window: &tauri::WebviewWindow, width: f64, height: f64) {
    if let Ok(Some(monitor)) = window.current_monitor() {
        let scale = monitor.scale_factor();
        let monitor_x = monitor.position().x as f64 / scale;
        let monitor_y = monitor.position().y as f64 / scale;
        let monitor_width = monitor.size().width as f64 / scale;
        let monitor_height = monitor.size().height as f64 / scale;
        let x = monitor_x + monitor_width - width - 18.0;
        // Leave the taskbar and a small breathing space visible below the widget.
        let bottom = monitor_y + monitor_height - 58.0;
        let _ = window.set_size(tauri::LogicalSize::new(width, height));
        let _ = window.set_position(tauri::LogicalPosition::new(x, bottom - height));
    } else {
        let _ = window.set_size(tauri::LogicalSize::new(width, height));
        let _ = window.center();
    }
}

#[tauri::command]
async fn set_mini_player_expanded(app: tauri::AppHandle, expanded: bool) -> Res<()> {
    #[cfg(desktop)]
    if let Some(window) = app.get_webview_window("main") {
        let width = 430.0;
        let target_height = if expanded { 268.0 } else { 72.0 };
        let start_height = window
            .inner_size()
            .map(|size| size.height as f64 / window.scale_factor().unwrap_or(1.0))
            .unwrap_or(if expanded { 72.0 } else { 268.0 });
        if let Ok(Some(monitor)) = window.current_monitor() {
            let scale = monitor.scale_factor();
            let monitor_x = monitor.position().x as f64 / scale;
            let monitor_y = monitor.position().y as f64 / scale;
            let monitor_width = monitor.size().width as f64 / scale;
            let monitor_height = monitor.size().height as f64 / scale;
            let x = monitor_x + monitor_width - width - 18.0;
            let bottom = monitor_y + monitor_height - 58.0;
            // Ease-out resize mirrors the reference flyout: its lower edge stays anchored.
            for frame in 1..=18 {
                let t = frame as f64 / 18.0;
                let eased = 1.0 - (1.0 - t).powi(3);
                let height = start_height + (target_height - start_height) * eased;
                let _ = window.set_size(tauri::LogicalSize::new(width, height));
                let _ = window.set_position(tauri::LogicalPosition::new(x, bottom - height));
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
            let _ = window.set_size(tauri::LogicalSize::new(width, target_height));
            let _ = window.set_position(tauri::LogicalPosition::new(x, bottom - target_height));
        } else {
            let _ = window.set_size(tauri::LogicalSize::new(width, target_height));
        }
    }
    #[cfg(not(desktop))]
    let _ = (app, expanded);
    Ok(())
}

#[tauri::command]
fn set_lyrics_fullscreen(app: tauri::AppHandle, enabled: bool) -> Res<()> {
    #[cfg(desktop)]
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_fullscreen(enabled);
    }
    #[cfg(not(desktop))]
    let _ = (app, enabled);
    Ok(())
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.lock().clone()
}

/// Niveau des basses, médiums, aigus et de l'ensemble, pour le visualiseur.
#[tauri::command]
fn audio_levels(state: State<'_, AppState>) -> [f32; 4] {
    state.controller.levels()
}

#[tauri::command]
fn set_settings(state: State<'_, AppState>, mut value: Settings) -> Res<Settings> {
    value.fx = value.fx.clamped();
    value.retire_removed_sound_options();
    value.customization.sanitize();
    // La sortie audio se règle à part (`set_output_device`) : une page Réglages ouverte avant
    // ne doit pas remettre l'ancien choix.
    let current = state.settings.lock().clone();
    value.output_device = current.output_device.clone();
    let profile_key = current.output_device.as_deref().unwrap_or("system").to_owned();
    value.output_profiles.insert(profile_key, value.fx);
    state.jamendo.set_client_id(value.jamendo_client_id.clone());
    state.controller.set_crossfade(value.crossfade);
    state.controller.set_fx(value.fx);
    *state.settings.lock() = value.clone();
    settings::save(&state.settings_path, &value)?;
    if !value.resume {
        let _ = std::fs::remove_file(&state.session_path);
    }
    Ok(value)
}

fn is_offline_track(track: &Track) -> bool {
    matches!(&track.location, Location::File { .. })
}

fn offline_session(mut session: Session, local_tracks: Vec<Track>) -> Session {
    let old_index = session.index;
    let old_current = session.queued.take().or_else(|| old_index.and_then(|i| session.queue.get(i).cloned()));
    session.queue.retain(is_offline_track);
    session.up_next.retain(is_offline_track);
    let current = old_current.filter(is_offline_track);
    let current_index = current.as_ref().and_then(|t| session.queue.iter().position(|q| q.id == t.id));
    if let Some(current) = current {
        if let Some(index) = current_index {
            session.index = Some(index);
        } else {
            session.queue.insert(0, current);
            session.index = Some(0);
        }
    } else if session.queue.is_empty() {
        session.queue = local_tracks;
        session.index = (!session.queue.is_empty()).then_some(0);
        session.position = 0.0;
    } else {
        session.index = Some(0);
        session.position = 0.0;
    }
    session
}

#[tauri::command]
fn set_offline_mode(state: State<'_, AppState>, enabled: bool) -> Res<Settings> {
    let mut settings = state.settings.lock().clone();
    if settings.offline_only != enabled {
        if enabled {
            let session = offline_session(state.controller.session(), state.library.tracks());
            state.controller.stop();
            state.controller.restore(session);
        }
        settings.offline_only = enabled;
        *state.settings.lock() = settings.clone();
        settings::save(&state.settings_path, &settings)?;
    }
    Ok(settings)
}

/// Sorties audio du système, celle choisie et celle qui joue.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct OutputDevices {
    devices: Vec<yato_core::OutputDevice>,
    selected: Option<String>,
    active: Option<String>,
}

#[tauri::command]
async fn output_devices(state: State<'_, AppState>) -> Res<OutputDevices> {
    let devices = tauri::async_runtime::spawn_blocking(yato_core::output_devices)
        .await
        .map_err(|e| Error::Other(e.to_string()))?;
    Ok(OutputDevices {
        devices,
        selected: state.settings.lock().output_device.clone(),
        active: state.controller.active_output(),
    })
}

/// Passe le son sur une autre sortie (`None` : celle du système), et retient le choix.
#[tauri::command]
async fn set_output_device(state: State<'_, AppState>, id: Option<String>) -> Res<OutputDevices> {
    let c = state.controller.clone();
    let wanted = id.clone();
    tauri::async_runtime::spawn_blocking(move || c.set_output(wanted))
        .await
        .map_err(|e| Error::Other(e.to_string()))??;
    let value = {
        let mut s = state.settings.lock();
        let current_key = s.output_device.as_deref().unwrap_or("system").to_owned();
        let current_fx = s.fx;
        s.output_profiles.insert(current_key, current_fx);
        s.output_device = id;
        let next_key = s.output_device.as_deref().unwrap_or("system");
        s.fx = s.output_profiles.get(next_key).copied().unwrap_or_default().clamped();
        s.clone()
    };
    state.controller.set_fx(value.fx);
    settings::save(&state.settings_path, &value)?;
    output_devices(state).await
}

#[tauri::command]
fn move_in_playlist(state: State<'_, AppState>, id: String, from: usize, to: usize) -> Res<CollectionData> {
    state.collection.move_in_playlist(&id, from, to)
}

// ---------- Recherche ----------

#[tauri::command]
async fn search(state: State<'_, AppState>, query: String, source: Option<String>) -> Res<Vec<Track>> {
    let sources = state.controller.sources();
    match source {
        Some(id) => sources.get(&id)?.search(&query, SEARCH_LIMIT).await,
        None => Ok(sources.search_all(&query, SEARCH_LIMIT).await),
    }
}

#[tauri::command]
async fn featured(state: State<'_, AppState>, source: String) -> Res<Vec<Track>> {
    state.controller.sources().get(&source)?.featured(60).await
}

// ---------- Lecture ----------
// Chaque commande renvoie l'état à jour : l'interface réagit sans attendre le prochain tick.

#[tauri::command]
async fn play_queue(state: State<'_, AppState>, tracks: Vec<Track>, index: usize) -> Res<Snapshot> {
    #[cfg(target_os = "ios")]
    ios_audio_session();
    let (tracks, index) = if state.settings.lock().offline_only {
        let wanted = tracks.get(index).map(|t| t.id.clone());
        let tracks: Vec<_> = tracks.into_iter().filter(is_offline_track).collect();
        if tracks.is_empty() {
            return Err(Error::Other("Ajoute d'abord des fichiers musicaux à ta bibliothèque hors ligne".into()));
        }
        let index = wanted.and_then(|id| tracks.iter().position(|t| t.id == id)).unwrap_or(index.min(tracks.len() - 1));
        (tracks, index)
    } else {
        (tracks, index)
    };
    state.controller.play_queue(tracks, index).await?;
    Ok(state.controller.snapshot())
}

#[tauri::command]
async fn play_index(state: State<'_, AppState>, index: usize) -> Res<Snapshot> {
    #[cfg(target_os = "ios")]
    ios_audio_session();
    state.controller.play_index(index).await?;
    Ok(state.controller.snapshot())
}

#[tauri::command]
async fn toggle(state: State<'_, AppState>) -> Res<Snapshot> {
    #[cfg(target_os = "ios")]
    ios_audio_session();
    state.controller.toggle().await?;
    Ok(state.controller.snapshot())
}

#[tauri::command]
fn stop(state: State<'_, AppState>) -> Snapshot {
    state.controller.stop();
    state.controller.snapshot()
}

#[tauri::command]
async fn next(state: State<'_, AppState>) -> Res<Snapshot> {
    #[cfg(target_os = "ios")]
    ios_audio_session();
    state.controller.next().await?;
    Ok(state.controller.snapshot())
}

#[tauri::command]
async fn previous(state: State<'_, AppState>) -> Res<Snapshot> {
    #[cfg(target_os = "ios")]
    ios_audio_session();
    state.controller.previous().await?;
    Ok(state.controller.snapshot())
}

#[tauri::command]
async fn seek(state: State<'_, AppState>, position: f64) -> Res<Snapshot> {
    // `try_seek` attend le thread audio : on ne bloque pas l'interface pendant ce temps.
    let c = state.controller.clone();
    tauri::async_runtime::spawn_blocking(move || c.seek(position))
        .await
        .map_err(|e| Error::Other(e.to_string()))??;
    Ok(state.controller.snapshot())
}

/// Prépare un morceau à l'avance (survol, premier résultat de recherche).
// `async` : la commande tourne alors dans le runtime tokio, qui exécute la préparation.
#[tauri::command]
async fn prefetch(state: State<'_, AppState>, track: Track) -> Res<()> {
    state.controller.prefetch(track);
    Ok(())
}

/// Préparation légère des morceaux affichés (top, résultats) : un clic démarre aussitôt.
#[tauri::command]
async fn warm(state: State<'_, AppState>, tracks: Vec<Track>) -> Res<()> {
    state.controller.warm(tracks);
    Ok(())
}

/// File d'attente : `first`, les morceaux passent avant ceux déjà prévus (« Lire ensuite »).
#[tauri::command]
fn enqueue(state: State<'_, AppState>, tracks: Vec<Track>, first: bool) -> Snapshot {
    let tracks = if state.settings.lock().offline_only { tracks.into_iter().filter(is_offline_track).collect() } else { tracks };
    state.controller.enqueue(tracks, first);
    state.controller.snapshot()
}

#[tauri::command]
fn remove_queued(state: State<'_, AppState>, key: u64) -> Snapshot {
    state.controller.remove_queued(key);
    state.controller.snapshot()
}

#[tauri::command]
fn move_queued(state: State<'_, AppState>, key: u64, to: usize) -> Snapshot {
    state.controller.move_queued(key, to);
    state.controller.snapshot()
}

#[tauri::command]
fn move_upcoming(state: State<'_, AppState>, from: usize, to: usize) -> Snapshot {
    state.controller.move_upcoming(from, to);
    state.controller.snapshot()
}

#[tauri::command]
fn clear_queued(state: State<'_, AppState>) -> Snapshot {
    state.controller.clear_queued();
    state.controller.snapshot()
}

#[tauri::command]
async fn play_queued(state: State<'_, AppState>, key: u64) -> Res<Snapshot> {
    state.controller.play_queued(key).await?;
    Ok(state.controller.snapshot())
}

#[tauri::command]
fn set_shuffle(state: State<'_, AppState>, on: bool) -> Snapshot {
    state.controller.set_shuffle(on);
    state.controller.snapshot()
}

#[tauri::command]
fn set_repeat(state: State<'_, AppState>, repeat: Repeat) -> Snapshot {
    state.controller.set_repeat(repeat);
    state.controller.snapshot()
}

#[tauri::command]
fn set_volume(state: State<'_, AppState>, volume: f32) -> Snapshot {
    state.controller.set_volume(volume);
    state.controller.snapshot()
}

/// L'app s'appelait « Ondes » (identifiant `app.ondes.player`) : au premier lancement de yato,
/// on reprend ses données (dossiers de la bibliothèque, yt-dlp) plutôt que de repartir de zéro.
fn migrate_old_data(data_dir: &Path) {
    if data_dir.exists() {
        return;
    }
    let Some(old) = data_dir.parent().map(|p| p.join("app.ondes.player")) else { return };
    if old.is_dir() {
        let _ = std::fs::rename(&old, data_dir);
    }
}

/// Copie récursivement un dossier local, sans toucher à sa source.
fn copy_local_dir(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_local_dir(&from, &to)?;
        } else if entry.file_type()?.is_file() {
            std::fs::copy(from, to)?;
        }
    }
    Ok(())
}

/// Le yt-dlp géré localement par l'ancienne version est un outil de lecture, pas une donnée
/// personnelle. On le copie vers le nouvel espace Veloly pour conserver YouTube fonctionnel.
fn migrate_local_ytdlp(shared_data_dir: &Path, veloly_data_dir: &Path) -> std::io::Result<()> {
    let source = shared_data_dir.join("bin").join("yt-dlp");
    let destination = veloly_data_dir.join("bin").join("yt-dlp");
    if !destination.exists() && source.is_dir() {
        copy_local_dir(&source, &destination)?;
    }
    Ok(())
}

// ---------- Artistes et albums (Deezer) ----------

/// Fiche d'un artiste, par son identifiant Deezer ou, à défaut, par son nom.
#[tauri::command]
async fn artist(state: State<'_, AppState>, id: Option<String>, name: String) -> Res<ArtistPage> {
    state.deezer.artist(id.as_deref(), &name).await
}

/// Fiche d'un album, par son identifiant ou, à défaut, par son titre et son artiste.
#[tauri::command]
async fn album(state: State<'_, AppState>, id: Option<String>, title: String, artist: Option<String>) -> Res<AlbumPage> {
    state.deezer.album(id.as_deref(), &title, artist.as_deref()).await
}

/// Tous les artistes d'un morceau, invités compris.
#[tauri::command]
async fn track_artists(state: State<'_, AppState>, track: Track) -> Res<Vec<ArtistRef>> {
    state.deezer.track_artists(&track).await
}

/// Paroles (synchronisées si possible) d'un morceau.
#[tauri::command]
async fn lyrics(state: State<'_, AppState>, track: Track) -> Res<Option<Lyrics>> {
    state.lyrics.fetch(&track).await
}

#[tauri::command]
async fn retry_lyrics(state: State<'_, AppState>, track: Track) -> Res<Option<Lyrics>> {
    state.lyrics.retry(&track).await
}

#[tauri::command]
async fn search_by_lyrics(state: State<'_, AppState>, query: String) -> Res<Vec<yato_core::lyrics::LyricSearchHit>> {
    state.lyrics.search_by_lyrics(&query).await
}

#[tauri::command]
async fn translate_lyrics(state: State<'_, AppState>, lines: Vec<String>, target_lang: String) -> Res<Vec<String>> {
    state.lyrics.translate_lines(&lines, &target_lang).await
}

/// État de yt-dlp (installation, mise à jour…).
#[tauri::command]
fn ytdlp_status(state: State<'_, AppState>) -> YtDlpStatus {
    state.ytdlp.status()
}

#[tauri::command]
fn player_state(state: State<'_, AppState>) -> Snapshot {
    state.controller.snapshot()
}

#[tauri::command]
fn queue(state: State<'_, AppState>) -> Vec<Track> {
    state.controller.queue()
}

// ---------- Pochettes locales ----------
// Servies via le protocole `cover://` : pas de base64, et le webview les met en cache.

fn cover_response(uri_path: &str) -> http::Response<Vec<u8>> {
    let decoded = percent_decode_str(uri_path.trim_start_matches('/')).decode_utf8_lossy();
    match read_cover(Path::new(decoded.as_ref())) {
        Some((bytes, mime)) => http::Response::builder()
            .header(http::header::CONTENT_TYPE, mime)
            .header(http::header::CACHE_CONTROL, "max-age=31536000, immutable")
            .body(bytes),
        None => http::Response::builder().status(404).body(Vec::new()),
    }
    .expect("réponse HTTP valide")
}

// Session audio iOS « lecture » (catégorie AVAudioSessionCategoryPlayback), activée.
#[cfg(target_os = "ios")]
#[link(name = "AVFAudio", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "ios")]
pub(crate) fn ios_audio_session() {
    use objc2::{
        msg_send,
        runtime::{AnyClass, AnyObject, Bool},
    };
    unsafe {
        let (Some(session_class), Some(string_class)) = (AnyClass::get(c"AVAudioSession"), AnyClass::get(c"NSString")) else {
            return;
        };
        let session: *mut AnyObject = msg_send![session_class, sharedInstance];
        let category: *mut AnyObject = msg_send![string_class, stringWithUTF8String: c"AVAudioSessionCategoryPlayback".as_ptr()];
        let no_error = std::ptr::null_mut::<*mut AnyObject>();
        let ok: Bool = msg_send![&*session, setCategory: category, error: no_error];
        let active: Bool = msg_send![&*session, setActive: Bool::YES, error: no_error];
        if !ok.as_bool() || !active.as_bool() {
            eprintln!("session audio iOS : réglage impossible");
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    yato_core::timing::start();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init());
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    // Le plugin Tauri met à jour Windows/macOS. Sur mobile, la distribution passe par l'APK
    // Android ou SideStore (le plugin officiel ne sait pas installer une mise à jour mobile).
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    // Android : lecture écran éteint, notification et écran verrouillé.
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android_media::plugin());
    let app = builder
        .register_asynchronous_uri_scheme_protocol("cover", |_ctx, request, responder| {
            let path = request.uri().path().to_owned();
            tauri::async_runtime::spawn_blocking(move || responder.respond(cover_response(&path)));
        })
        .setup(|app| {
            // iPhone : la WebView ajoute d'elle-même les marges du système (encoche, barre du
            // bas), en plus de celles que l'interface gère déjà (`--sat` / `--sab`) : on les retire.
            #[cfg(target_os = "ios")]
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.with_webview(|wv| unsafe {
                    use objc2::{msg_send, runtime::AnyObject};
                    let webview = &*(wv.inner() as *const AnyObject);
                    let scroll: *mut AnyObject = msg_send![webview, scrollView];
                    // UIScrollViewContentInsetAdjustmentNever
                    let _: () = msg_send![&*scroll, setContentInsetAdjustmentBehavior: 2isize];
                });
            }
            // iPhone : 555 est un lecteur de musique. Sans ça, iOS coupe le son écran verrouillé,
            // appli en arrière-plan ou interrupteur sur « silencieux ».
            #[cfg(target_os = "ios")]
            ios_audio_session();
            let shared_data_dir = app.path().app_data_dir()?;
            migrate_old_data(&shared_data_dir);
            // Veloly est un fork de 555, qui utilise le même identifiant Tauri. Isoler toutes
            // les données persistantes évite de partager playlists, réglages et historique.
            let data_dir = shared_data_dir.join("Veloly");
            std::fs::create_dir_all(&data_dir)?;
            migrate_local_ytdlp(&shared_data_dir, &data_dir)?;
            let cache_dir = app.path().app_cache_dir()?.join("Veloly");
            std::fs::create_dir_all(&cache_dir)?;

            let cache_path = data_dir.join("library.json");
            let library = Arc::new(LocalLibrary::load(&cache_path));
            let collection = Collection::load(&data_dir.join("collection.json"));
            // Stats : au tout premier lancement, l'historique existant sert de point de départ.
            let listens = ListenLog::load(&data_dir.join("listens.jsonl"));
            if let Err(e) = listens.import_history(&collection.get().history) {
                eprintln!("stats : reprise de l'historique impossible : {e}");
            }
            let discover = Arc::new(Discover::load(&cache_dir.join("discover.json")));
            let searches = RecentSearches::load(&data_dir.join("searches.json"));
            let settings_path = data_dir.join("settings.json");
            let session_path = data_dir.join("session.json");
            let downloads_dir = data_dir.join("Downloads");
            let downloads_path = data_dir.join("downloads.json");
            let mut downloads: Vec<DownloadedEntry> = settings::load(&downloads_path);
            if prune_downloads(&mut downloads) {
                let _ = settings::save(&downloads_path, &downloads);
            }
            if downloads_dir.is_dir() && !library.folders().contains(&downloads_dir) {
                library.add_folder(downloads_dir.clone());
                let _ = library.save(&cache_path);
            }
            let _ = collection.sync_downloaded_playlist(read_downloaded_tracks(&downloads));
            let prefs: Settings = settings::load(&settings_path);
            let client = yato_core::http_client();

            // yt-dlp local : Veloly ne le télécharge ni ne le met à jour.
            let ytdlp = YtDlp::new(data_dir.join("bin").join("yt-dlp"), client.clone());
            let youtube = Arc::new(YouTubeMusicSource::new(cache_dir.join("youtube"), ytdlp.clone())?);
            let jamendo = yato_core::sources::JamendoSource::new(client.clone(), prefs.jamendo_client_id.clone());
            // Deezer donne les infos (titres, albums, pochettes, top), YouTube Music le son.
            let deezer = Arc::new(DeezerSource::new(client.clone(), youtube.clone()));

            // L'ordre d'enregistrement = l'ordre des résultats de recherche.
            // YouTube reste cherchable : versions absentes de Deezer (remixes, lives…).
            let mut sources = SourceRegistry::new();
            sources.register(library.clone());
            sources.register(deezer.clone());
            sources.register(jamendo.clone());
            sources.register(youtube.clone());

            let controller = Controller::new(Arc::new(sources), client.clone())?;
            controller.set_crossfade(prefs.crossfade);
            controller.set_fx(prefs.fx);
            if let Some(id) = prefs.output_device.clone() {
                // Hors du lancement : ouvrir un appareil peut prendre un moment.
                let c = controller.clone();
                std::thread::spawn(move || {
                    if let Err(e) = c.set_output(Some(id)) {
                        eprintln!("sortie audio : {e}");
                    }
                });
            }
            if prefs.resume {
                let session = settings::load::<Session>(&session_path);
                controller.restore(if prefs.offline_only { offline_session(session, library.tracks()) } else { session });
            }
            app.manage(AppState {
                controller: controller.clone(),
                lyrics: LyricsClient::new(client.clone()),
                ytdlp: ytdlp.clone(),
                library,
                deezer,
                jamendo,
                collection,
                listens,
                discover,
                tracker: Mutex::new(ListenTracker::new()),
                searches,
                youtube: youtube.clone(),
                client: client.clone(),
                cache_path,
                settings: Mutex::new(prefs),
                settings_path,
                session_path,
                downloads_dir,
                downloads_path,
                downloads: Mutex::new(downloads),
                downloading: Mutex::new(HashSet::new()),
            });

            // Touches multimédia et panneau multimédia du système.
            #[cfg(windows)]
            let hwnd = app
                .get_webview_window("main")
                .and_then(|w| w.hwnd().ok())
                .map(|h| h.0 as *mut std::ffi::c_void);
            #[cfg(any(all(desktop, not(windows)), target_os = "ios"))]
            let hwnd = None;
            // iPhone : écran verrouillé, Dynamic Island, Centre de contrôle, écouteurs.
            #[cfg(any(desktop, target_os = "ios"))]
            let media = media::spawn(hwnd, cache_dir.join("now-playing"), controller.clone());
            // Android : notification du lecteur et lecture écran éteint.
            #[cfg(target_os = "android")]
            let media = android_media::spawn(app.handle(), cache_dir.join("now-playing"), controller.clone());

            // Premier clic rapide : client YouTube Music chauffé (connexion, jetons), et le
            // morceau de la session reprise préparé.
            let c = controller.clone();
            let resumed: Vec<Track> = c.snapshot().track.into_iter().collect();
            tauri::async_runtime::spawn(async move { c.warm(resumed) });

            // Boucle d'état, 4 fois par seconde : enchaîne les morceaux (et les fondus), pousse
            // l'état à l'interface, note les écoutes et garde la session.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                let mut interval = tokio::time::interval(Duration::from_millis(250));
                let mut last: Option<Snapshot> = None;
                let mut recorded: Option<String> = None;
                let mut saved: Option<Session> = None;
                let mut saved_at = std::time::Instant::now();
                let mut radio_for: Option<String> = None;
                loop {
                    interval.tick().await;
                    controller.tick().await;
                    let snap = controller.snapshot();

                    // Radio automatique infinie : quand la file arrive au bout, ajoute des titres
                    // similaires via Deezer Artist Radio sans bloquer la boucle d'état.
                    if snap.status == yato_core::Status::Playing
                        && snap.repeat == Repeat::Off
                        && snap.up_next.is_empty()
                        && snap.upcoming.is_empty()
                    {
                        let (autoplay_on, offline_on) = {
                            let prefs = state.settings.lock();
                            (prefs.autoplay, prefs.offline_only)
                        };
                        if autoplay_on && !offline_on {
                            if let Some(track) = snap.track.clone() {
                                if radio_for.as_deref() != Some(track.id.as_str()) {
                                    radio_for = Some(track.id.clone());
                                    let deezer = state.deezer.clone();
                                    let ctrl = controller.clone();
                                    tauri::async_runtime::spawn(async move {
                                        let exclude: HashSet<String> = ctrl
                                            .snapshot()
                                            .up_next
                                            .into_iter()
                                            .map(|q| q.track.id)
                                            .collect();
                                        let tracks = fetch_radio_tracks(&deezer, &track, &exclude, 15).await;
                                        if !tracks.is_empty() {
                                            let cur = ctrl.snapshot();
                                            if cur.up_next.is_empty() && cur.upcoming.is_empty() {
                                                ctrl.enqueue(tracks, false);
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    }
                    if last.as_ref() != Some(&snap) {
                        if let Some(media) = &media {
                            let _ = media.send(snap.clone());
                        }
                        let _ = handle.emit("player", &snap);
                        last = Some(snap.clone());
                    }


                    // Historique : un morceau compte comme écouté après 20 s (ou la moitié s'il
                    // est court), une fois par passage.
                    if let Some(track) = &snap.track {
                        if recorded.as_deref() != Some(track.id.as_str()) && snap.status == yato_core::Status::Playing {
                            let needed = snap.duration.map_or(20.0, |d| (d / 2.0).min(20.0));
                            if snap.position >= needed {
                                recorded = Some(track.id.clone());
                                if let Ok(c) = state.collection.record_play(track.clone()) {
                                    let _ = handle.emit("collection", &c);
                                }
                            }
                        }
                    }

                    // Stats : durée réellement écoutée de chaque passage ; l'écoute est notée quand
                    // le morceau change, s'il a été écouté 30 s (ou la moitié s'il est court).
                    let playing = snap.status == yato_core::Status::Playing;
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as u64);
                    let done = state.tracker.lock().observe(snap.track.as_ref(), playing, snap.position, snap.duration, now);
                    if let Some((track, listen)) = done {
                        if let Err(e) = state.listens.record(&track, listen) {
                            eprintln!("stats : écoute non notée : {e}");
                        }
                    }
                    // Morceau sauté : noté pour ne pas le reproposer dans Découvrir.
                    let skipped = state.tracker.lock().take_skip();
                    if let Some((track, skip)) = skipped {
                        let _ = state.listens.record_skip(&track, skip);
                    }

                    // Session : enregistrée quand elle change, et toutes les 10 s pendant la lecture.
                    let session = controller.session();
                    let changed = saved.as_ref().is_none_or(|s| {
                        s.index != session.index || s.queue.len() != session.queue.len() || s.shuffle != session.shuffle
                            || s.repeat != session.repeat || s.volume != session.volume
                            || s.up_next.len() != session.up_next.len() || s.queued.is_some() != session.queued.is_some()
                    });
                    if changed || (playing && saved_at.elapsed() >= Duration::from_secs(10)) {
                        if saved.as_ref() != Some(&session) {
                            state.save_session();
                        }
                        saved = Some(session);
                        saved_at = std::time::Instant::now();
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_sources,
            library_tracks,
            library_size,
            library_folders,
            library_health,
            add_folder,
            import_audio_files,
            remove_folder,
            rescan,
            edit_track_tags,
            download_track,
            list_downloads,
            remove_download,
            downloads_folder,
            sync_downloaded_playlist,
            search,
            featured,
            discover,
            autoplay_radio,
            play_queue,
            play_index,
            toggle,
            stop,
            next,
            previous,
            seek,
            set_volume,
            prefetch,
            warm,
            lyrics,
            retry_lyrics,
            search_by_lyrics,
            translate_lyrics,
            artist,
            album,
            track_artists,
            ytdlp_status,
            player_state,
            queue,
            collection,
            export_collection,
            export_collection_data,
            export_sync_snapshot,
            import_collection,
            import_collection_data,
            import_sync_snapshot,
            toggle_like,
            toggle_favorite_artist,
            toggle_favorite_album,
            record_page_view,
            create_playlist,
            rename_playlist,
            set_playlist_cover,
            delete_playlist,
            add_to_playlist,
            remove_from_playlist,
            move_in_playlist,
            clear_history,
            listening_stats,
            clear_stats,
            recent_searches,
            add_recent_search,
            remove_recent_search,
            clear_recent_searches,
            import_playlist,
            get_settings,
            set_settings,
            set_mini_player,
            set_mini_player_expanded,
            set_lyrics_fullscreen,
            discord_presence::set_discord_presence,
            set_offline_mode,
            audio_levels,
            set_shuffle,
            set_repeat,
            enqueue,
            remove_queued,
            move_queued,
            move_upcoming,
            clear_queued,
            play_queued,
            output_devices,
            set_output_device,
        ])
        .build(tauri::generate_context!())
        .expect("erreur au lancement de yato");
    app.run(|handle, event| {
        // En quittant : la position exacte, pour reprendre pile au même endroit.
        if let RunEvent::Exit = event {
            let state = handle.state::<AppState>();
            state.save_session();
            // L'écoute en cours compte aussi.
            let done = state.tracker.lock().finish();
            if let Some((track, listen)) = done {
                let _ = state.listens.record(&track, listen);
            }
        }
    });
}
