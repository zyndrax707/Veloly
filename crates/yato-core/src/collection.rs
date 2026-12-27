//! Ta collection : titres likés, playlists et historique d'écoute, gardés sur disque dans un
//! petit fichier JSON.
//!
//! Les morceaux sont enregistrés en entier (titre, pochette, emplacement du son…) : une playlist
//! se lit sans refaire de recherche, et mélange librement bibliothèque locale, Deezer et YouTube.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{Error, Result, Track};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteArtist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub picture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteAlbum {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewedPage {
    pub kind: String,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub artwork: Option<String>,
    pub at: u64,
}

pub const DOWNLOADED_PLAYLIST_ID: &str = "system-downloaded-music";
pub const DOWNLOADED_PLAYLIST_NAME: &str = "Downloaded Music";

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Création, en millisecondes depuis 1970.
    #[serde(default)]
    pub created: u64,
    /// Image choisie (adresse https ou image `data:`) ; sinon, mosaïque des pochettes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Playlist système gérée automatiquement par Veloly (ex. `Downloaded Music`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub system: bool,
}

/// Taille maximale d'une image de playlist enregistrée (l'interface la réduit avant).
const COVER_MAX: usize = 2_000_000;

/// Un morceau écouté, et quand (millisecondes depuis 1970).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Played {
    pub track: Track,
    pub at: u64,
}

/// Nombre d'écoutes gardées dans l'historique (chaque écoute compte, même d'un même morceau).
const HISTORY_MAX: usize = 2000;

/// Tout ce que l'interface affiche : likes et historique (le plus récent en premier), playlists.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionData {
    #[serde(default)]
    pub liked: Vec<Track>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub history: Vec<Played>,
    #[serde(default)]
    pub favorite_artists: Vec<FavoriteArtist>,
    #[serde(default)]
    pub favorite_albums: Vec<FavoriteAlbum>,
    #[serde(default)]
    pub viewed_pages: Vec<ViewedPage>,
}

pub struct Collection {
    path: PathBuf,
    data: Mutex<CollectionData>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Identifiant unique, même pour deux playlists créées dans la même milliseconde.
fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("pl-{:x}-{:x}", now_ms(), COUNTER.fetch_add(1, Ordering::Relaxed))
}

impl Collection {
    /// Charge la collection (vide si le fichier n'existe pas ; s'il est illisible, il est
    /// d'abord mis de côté, voir [`load_json`]).
    pub fn load(path: &Path) -> Self {
        Self { path: path.to_owned(), data: Mutex::new(load_json(path)) }
    }

    pub fn get(&self) -> CollectionData {
        self.data.lock().clone()
    }

    /// Remplace la collection (restauration d'une sauvegarde choisie par l'utilisateur).
    pub fn replace(&self, replacement: CollectionData) -> Result<CollectionData> {
        self.update(|data| {
            *data = replacement;
            Ok(())
        })
    }

    /// Applique une modification, enregistre (écriture atomique) et renvoie l'état à jour.
    fn update<T>(&self, f: impl FnOnce(&mut CollectionData) -> Result<T>) -> Result<CollectionData> {
        let mut data = self.data.lock();
        let mut next = data.clone();
        f(&mut next)?;
        save_json(&self.path, &next)?;
        *data = next;
        Ok(data.clone())
    }

    /// Like ou retire le like d'un morceau.
    pub fn toggle_like(&self, track: Track) -> Result<CollectionData> {
        self.update(|d| {
            if let Some(i) = d.liked.iter().position(|t| t.id == track.id) {
                d.liked.remove(i);
            } else {
                d.liked.insert(0, track);
            }
            Ok(())
        })
    }

    pub fn toggle_favorite_artist(&self, artist: FavoriteArtist) -> Result<CollectionData> {
        self.update(|d| {
            if let Some(i) = d.favorite_artists.iter().position(|a| a.id == artist.id) { d.favorite_artists.remove(i); }
            else { d.favorite_artists.insert(0, artist); }
            Ok(())
        })
    }

    pub fn toggle_favorite_album(&self, album: FavoriteAlbum) -> Result<CollectionData> {
        self.update(|d| {
            if let Some(i) = d.favorite_albums.iter().position(|a| a.id == album.id) { d.favorite_albums.remove(i); }
            else { d.favorite_albums.insert(0, album); }
            Ok(())
        })
    }

    pub fn record_page_view(&self, kind: String, id: String, name: String, artist: Option<String>, artwork: Option<String>) -> Result<CollectionData> {
        if kind != "artist" && kind != "album" { return Err(Error::Other("unsupported page history kind".into())); }
        self.update(|d| {
            d.viewed_pages.retain(|p| !(p.kind == kind && p.id == id));
            d.viewed_pages.insert(0, ViewedPage { kind, id, name, artist, artwork, at: now_ms() });
            d.viewed_pages.truncate(500);
            Ok(())
        })
    }

    /// Like d'un coup plusieurs morceaux (import), placés en tête dans l'ordre donné ; ceux déjà
    /// likés ne bougent pas.
    pub fn like_all(&self, tracks: Vec<Track>) -> Result<CollectionData> {
        self.update(|d| {
            let mut new: Vec<Track> = Vec::new();
            for t in tracks {
                if !d.liked.iter().any(|x| x.id == t.id) && !new.iter().any(|x| x.id == t.id) {
                    new.push(t);
                }
            }
            new.append(&mut d.liked);
            d.liked = new;
            Ok(())
        })
    }

    /// Nouvelle playlist, éventuellement déjà remplie. Son identifiant est celui de la dernière.
    pub fn create_playlist(&self, name: String, tracks: Vec<Track>) -> Result<CollectionData> {
        self.update(|d| {
            let name = clean_name(&name, d.playlists.len());
            let mut p = Playlist { id: new_id(), name, tracks: Vec::new(), created: now_ms(), cover: None, system: false };
            push_unique(&mut p.tracks, tracks);
            d.playlists.push(p);
            Ok(())
        })
    }

    /// Synchronise la playlist système `Downloaded Music` avec les vrais fichiers locaux sur disque.
    /// - La crée automatiquement si elle n'existe pas, sans jamais la dupliquer.
    /// - Ne conserve que les morceaux réellement présents sur l'appareil (`Location::File`).
    /// - Préserve l'ordre existant, évite tout doublon (par chemin ou identifiant).
    /// - N'écrit sur disque que si la playlist a réellement changé.
    pub fn sync_downloaded_playlist(&self, downloaded_tracks: Vec<Track>) -> Result<CollectionData> {
        let mut data = self.data.lock();
        let mut next = data.clone();

        // Ne garder que les fichiers réellement présents sur l'appareil, sans doublons.
        let mut valid_by_path: std::collections::HashMap<PathBuf, Track> = std::collections::HashMap::new();
        let mut ordered_valid: Vec<(PathBuf, Track)> = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();
        for mut track in downloaded_tracks {
            let crate::Location::File { ref path } = track.location else {
                continue;
            };
            if !path.is_file() {
                continue;
            }
            let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            if valid_by_path.contains_key(&key) || !seen_ids.insert(track.id.clone()) {
                continue;
            }
            // Les morceaux téléchargés doivent rester 100 % hors ligne (pas d'URL distante requise).
            if track.has_cover {
                track.artwork = None;
            }
            valid_by_path.insert(key.clone(), track.clone());
            ordered_valid.push((key, track));
        }

        // Récupérer l'éventuelle playlist existante et supprimer tout doublon d'ID.
        let mut existing: Option<Playlist> = None;
        let mut existing_index: Option<usize> = None;
        let mut deduped = Vec::with_capacity(next.playlists.len());
        for p in next.playlists.into_iter() {
            if p.id == DOWNLOADED_PLAYLIST_ID {
                if existing.is_none() {
                    existing_index = Some(deduped.len());
                    existing = Some(p);
                }
            } else {
                deduped.push(p);
            }
        }

        let mut merged_tracks: Vec<Track> = Vec::new();
        let mut placed_paths = std::collections::HashSet::new();
        let created = existing.as_ref().map_or_else(now_ms, |p| p.created);
        let cover = existing.as_ref().and_then(|p| p.cover.clone());

        if let Some(prev) = existing {
            for t in prev.tracks {
                let crate::Location::File { ref path } = t.location else {
                    continue;
                };
                let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
                if let Some(fresh) = valid_by_path.get(&key) {
                    if placed_paths.insert(key) {
                        merged_tracks.push(fresh.clone());
                    }
                }
            }
        }

        for (key, track) in ordered_valid {
            if placed_paths.insert(key) {
                merged_tracks.push(track);
            }
        }

        let synced = Playlist {
            id: DOWNLOADED_PLAYLIST_ID.to_owned(),
            name: DOWNLOADED_PLAYLIST_NAME.to_owned(),
            tracks: merged_tracks,
            created,
            cover,
            system: true,
        };

        let insert_at = existing_index.unwrap_or(0).min(deduped.len());
        deduped.insert(insert_at, synced);
        next.playlists = deduped;

        if next != *data {
            save_json(&self.path, &next)?;
            *data = next;
        }
        Ok(data.clone())
    }

    pub fn rename_playlist(&self, id: &str, name: String) -> Result<CollectionData> {
        if id == DOWNLOADED_PLAYLIST_ID {
            return Err(Error::Other("The Downloaded Music system playlist cannot be renamed".into()));
        }
        self.update(|d| {
            let i = index_of(d, id)?;
            d.playlists[i].name = clean_name(&name, i);
            Ok(())
        })
    }

    /// Change l'image d'une playlist (`None` : revenir à la mosaïque des pochettes).
    pub fn set_playlist_cover(&self, id: &str, cover: Option<String>) -> Result<CollectionData> {
        let cover = cover.filter(|c| !c.trim().is_empty());
        if let Some(c) = &cover {
            if !(c.starts_with("https://") || c.starts_with("data:image/")) {
                return Err(Error::Other("Unsupported image.".into()));
            }
            if c.len() > COVER_MAX {
                return Err(Error::Other("Image too large.".into()));
            }
        }
        self.update(|d| {
            let i = index_of(d, id)?;
            d.playlists[i].cover = cover;
            Ok(())
        })
    }

    pub fn delete_playlist(&self, id: &str) -> Result<CollectionData> {
        self.update(|d| {
            let i = index_of(d, id)?;
            d.playlists.remove(i);
            Ok(())
        })
    }

    /// Ajoute les morceaux à la fin. Les occurrences répétées sont conservées.
    pub fn add_to_playlist(&self, id: &str, tracks: Vec<Track>) -> Result<CollectionData> {
        if id == DOWNLOADED_PLAYLIST_ID {
            return Err(Error::Other("Download songs to add them to Downloaded Music".into()));
        }
        self.update(|d| {
            let i = index_of(d, id)?;
            d.playlists[i].tracks.extend(tracks);
            Ok(())
        })
    }

    pub fn remove_from_playlist(&self, id: &str, index: usize) -> Result<CollectionData> {
        self.update(|d| {
            let i = index_of(d, id)?;
            if index < d.playlists[i].tracks.len() {
                d.playlists[i].tracks.remove(index);
            }
            Ok(())
        })
    }

    /// Note une écoute, en tête de l'historique. Chaque écoute est gardée (page Historique) ;
    /// l'interface retire les doublons là où il le faut (« Écoutés récemment »).
    pub fn record_play(&self, track: Track) -> Result<CollectionData> {
        self.update(|d| {
            d.history.insert(0, Played { track, at: now_ms() });
            d.history.truncate(HISTORY_MAX);
            Ok(())
        })
    }

    pub fn clear_history(&self) -> Result<CollectionData> {
        self.update(|d| {
            d.history.clear();
            d.viewed_pages.clear();
            Ok(())
        })
    }

    /// Déplace un morceau dans une playlist (glisser-déposer).
    pub fn move_in_playlist(&self, id: &str, from: usize, to: usize) -> Result<CollectionData> {
        self.update(|d| {
            let i = index_of(d, id)?;
            let tracks = &mut d.playlists[i].tracks;
            if from >= tracks.len() {
                return Ok(());
            }
            let t = tracks.remove(from);
            tracks.insert(to.min(tracks.len()), t);
            Ok(())
        })
    }
}

fn index_of(d: &CollectionData, id: &str) -> Result<usize> {
    d.playlists.iter().position(|p| p.id == id).ok_or_else(|| Error::Other("this playlist no longer exists".into()))
}

fn clean_name(name: &str, n: usize) -> String {
    let name = name.trim();
    if name.is_empty() { format!("My playlist #{}", n + 1) } else { name.to_owned() }
}

fn push_unique(list: &mut Vec<Track>, tracks: Vec<Track>) {
    for t in tracks {
        if !list.iter().any(|x| x.id == t.id) {
            list.push(t);
        }
    }
}

/// Lit un fichier JSON ; valeur par défaut s'il n'existe pas. S'il est illisible ou invalide,
/// il est copié à côté (`<nom>.corrompu-<millisecondes>`) avant de repartir de zéro : la
/// prochaine écriture ne fait alors rien perdre.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    let err = match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => return v,
            Err(e) => e.to_string(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(e) => e.to_string(),
    };
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".corrompu-{}", now_ms()));
    let backup = path.with_file_name(name);
    match fs::copy(path, &backup) {
        Ok(_) => eprintln!("{} illisible ({err}) : copie gardée dans {}", path.display(), backup.display()),
        Err(e) => eprintln!("{} illisible ({err}), copie impossible : {e}", path.display()),
    }
    T::default()
}

/// Écrit un fichier JSON d'un coup (fichier temporaire puis renommage : jamais à moitié écrit).
pub(crate) fn save_json<T: Serialize>(path: &Path, data: &T) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(data).map_err(|e| Error::Other(e.to_string()))?)?;
    fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Location;

    fn track(id: &str) -> Track {
        Track {
            id: id.into(), source: "deezer".into(), title: id.into(), artist: "A".into(), album: None, album_id: None,
            duration: None, track_number: None, disc_number: None, artwork: None, has_cover: false,
            location: Location::Remote { remote_id: id.into() }, artists: Vec::new(), explicit: None, download_allowed: None, license_url: None,
        }
    }

    #[test]
    fn likes_and_playlists_survive_a_reload() {
        let dir = std::env::temp_dir().join(format!("yato-collection-{}", new_id()));
        let path = dir.join("collection.json");
        let c = Collection::load(&path);
        c.toggle_like(track("a")).unwrap();
        c.toggle_like(track("b")).unwrap();
        let d = c.toggle_like(track("a")).unwrap();
        assert_eq!(d.liked.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["b"]);

        let d = c.like_all(vec![track("a"), track("b")]).unwrap();
        assert_eq!(d.liked.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        let d = c.like_all(vec![track("c"), track("a"), track("c")]).unwrap();
        assert_eq!(d.liked.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
        let d = c.create_playlist("  ".into(), vec![track("x"), track("x"), track("y")]).unwrap();
        let id = d.playlists[0].id.clone();
        assert_eq!(d.playlists[0].name, "My playlist #1");
        assert_eq!(d.playlists[0].tracks.len(), 2);
        c.add_to_playlist(&id, vec![track("y"), track("z")]).unwrap();
        c.move_in_playlist(&id, 2, 0).unwrap();
        c.remove_from_playlist(&id, 1).unwrap();
        c.rename_playlist(&id, "Été".into()).unwrap();

        let d = Collection::load(&path).get();
        assert_eq!(d.liked.len(), 3);
        assert_eq!(d.playlists[0].name, "Été");
        assert_eq!(d.playlists[0].tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["y", "y", "z"]);
        c.record_play(track("h1")).unwrap();
        c.record_play(track("h2")).unwrap();
        let d = c.record_play(track("h1")).unwrap();
        assert_eq!(d.history.iter().map(|p| p.track.id.as_str()).collect::<Vec<_>>(), ["h1", "h2", "h1"]);
        assert!(c.clear_history().unwrap().history.is_empty());
        c.delete_playlist(&id).unwrap();
        assert!(Collection::load(&path).get().playlists.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn downloaded_music_playlist_is_unique_local_and_rebuilds() {
        let dir = std::env::temp_dir().join(format!("yato-dl-pl-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("collection.json");
        let file1 = dir.join("song1.m4a");
        let file2 = dir.join("song2.m4a");
        fs::write(&file1, b"audio1").unwrap();
        fs::write(&file2, b"audio2").unwrap();

        let local = |p: &Path, id: &str, title: &str| Track {
            id: id.into(),
            source: "local".into(),
            title: title.into(),
            artist: "Offline Artist".into(),
            album: Some("Offline Album".into()),
            album_id: None,
            duration: Some(123.0),
            track_number: None,
            disc_number: None,
            artwork: Some("https://example.com/remote.jpg".into()),
            has_cover: true,
            location: Location::File { path: p.to_path_buf() },
            artists: Vec::new(),
            explicit: None,
            download_allowed: None,
            license_url: None,
        };

        let c = Collection::load(&path);
        // Crée automatiquement, ignore les morceaux distants et dédoublonne.
        let t1 = local(&file1, "local:1", "Song 1");
        let t2 = local(&file2, "local:2", "Song 2");
        let d = c.sync_downloaded_playlist(vec![track("remote:1"), t1.clone(), t1.clone()]).unwrap();
        assert_eq!(d.playlists.iter().filter(|p| p.id == DOWNLOADED_PLAYLIST_ID).count(), 1);
        let pl = d.playlists.iter().find(|p| p.id == DOWNLOADED_PLAYLIST_ID).unwrap();
        assert_eq!(pl.name, DOWNLOADED_PLAYLIST_NAME);
        assert!(pl.system);
        assert_eq!(pl.tracks.len(), 1);
        assert!(pl.tracks[0].artwork.is_none()); // pochette locale servie hors ligne

        // Refuser rename et add_to_playlist manuel.
        assert!(c.rename_playlist(DOWNLOADED_PLAYLIST_ID, "Other".into()).is_err());
        assert!(c.add_to_playlist(DOWNLOADED_PLAYLIST_ID, vec![track("remote:2")]).is_err());

        // Ajout d'un second morceau : ordre conservé, pas de doublon.
        let d = c.sync_downloaded_playlist(vec![t2.clone(), t1.clone()]).unwrap();
        let pl = d.playlists.iter().find(|p| p.id == DOWNLOADED_PLAYLIST_ID).unwrap();
        assert_eq!(pl.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Song 1", "Song 2"]);

        // Suppression de la playlist : ne supprime PAS les fichiers audio, et se reconstruit proprement.
        c.delete_playlist(DOWNLOADED_PLAYLIST_ID).unwrap();
        assert!(file1.is_file() && file2.is_file());
        let d = Collection::load(&path).sync_downloaded_playlist(vec![t1.clone(), t2.clone()]).unwrap();
        assert_eq!(d.playlists.iter().filter(|p| p.id == DOWNLOADED_PLAYLIST_ID).count(), 1);
        assert_eq!(d.playlists[0].tracks.len(), 2);

        // Si un fichier est supprimé du disque, il est automatiquement retiré.
        fs::remove_file(&file1).unwrap();
        let d = c.sync_downloaded_playlist(vec![t1, t2]).unwrap();
        let pl = d.playlists.iter().find(|p| p.id == DOWNLOADED_PLAYLIST_ID).unwrap();
        assert_eq!(pl.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Song 2"]);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("yato-collection-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("collection.json");
        fs::write(&path, b"{ pas du json").unwrap();
        let c = Collection::load(&path);
        assert!(c.get().liked.is_empty());
        c.toggle_like(track("a")).unwrap();
        let backups: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("collection.json.corrompu-"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(backups[0].path()).unwrap(), b"{ pas du json");
        let _ = fs::remove_dir_all(dir);
    }
}
