//! The person's Auralis music in Audion's own database, beside the phone's files, so that every list, playlist,
//! like, search and the car's browser has it. A track's path is `auralis://<ref>`, as the address it plays from
//! changes: `stream_url` gives that. Its cover is `auralis-cover://<album ref>` until the album's art is saved.
//!
//! Auralis names each album and artist exactly, so albums are matched by title and artist here, and an artist's
//! name is never split the way a file's tag is.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use futures::StreamExt;
use reqwest::Method;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{Emitter, Manager};

use super::plays::Listens;
use super::{Auralis, auralis, downloads, lists, media_base, refusal};
use crate::db::{Database, models::TrackInsert, queries};
use crate::scanner::cover_storage;

pub(super) const SOURCE: &str = "auralis";
pub(super) const TRACK: &str = "auralis://";
pub(super) const COVER: &str = "auralis-cover://";
/// Changes when what a sync writes does, so that the next one runs even if the server's answer has not changed.
const SHAPE: &str = "4";

pub(super) static SYNCING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Deserialize)]
pub(super) struct Ref {
    source: String,
    id: String,
}

impl Ref {
    pub(super) fn key(&self) -> String {
        format!("{}:{}", self.source, self.id)
    }
}

#[derive(Deserialize)]
struct Music {
    albums: Vec<Album>,
}

#[derive(Deserialize)]
struct Album {
    #[serde(rename = "ref")]
    id: Ref,
    title: String,
    artists: Vec<String>,
    art: Option<String>,
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Track {
    #[serde(rename = "ref")]
    id: Ref,
    title: String,
    artists: Vec<String>,
    number: Option<i32>,
    disc: Option<i32>,
    duration: Option<f64>,
}

#[derive(Serialize)]
pub struct Synced {
    /// Whether the library must be read again.
    changed: bool,
    tracks: usize,
    /// Whether an import still fills a playlist.
    importing: bool,
}

/// Where a synced track plays from now, or None when signed out or for any other path.
pub fn stream_url(path: &str) -> Option<String> {
    let item = path.strip_prefix(TRACK)?;
    let saved = auralis().ok()?.saved();
    saved.token.as_ref()?;
    Some(format!("{}/api/media/{item}/tracks/0?item={item}&at=0", media_base(&saved)))
}

/// Brings the database in line with the person's music and playlists on the server. `downloads` is the folder songs
/// are downloaded to.
#[tauri::command]
pub async fn auralis_sync_library(downloads: Option<String>) -> Result<Synced, String> {
    let me = auralis()?;
    let _one = SYNCING.lock().await;
    if me.saved().lacks_queue {
        // It may be newer by now.
        let _ = me.find_person().await;
    }
    let (status, answer) = me.call(Method::GET, "/api/library/music/tracks", None).await?;
    if status != 200 {
        return Err(refusal(status, &answer));
    }
    let print = super::base64url(&Sha256::digest(format!("{SHAPE}{}{answer}", me.saved().server)));
    let music: Music = serde_json::from_value(answer).map_err(|_| "Auralis sent an odd answer")?;
    let count = music.albums.iter().map(|a| a.tracks.len()).sum();
    let db = me.app.state::<Database>().inner().clone();
    let known = me.saved().library;
    let new = print.clone();
    let (changed, covers) = tauri::async_runtime::spawn_blocking(move || {
        let mut conn = db.conn.lock().map_err(|e| e.to_string())?;
        // The count tells of a library emptied in Settings.
        let changed = known.as_deref() != Some(&new) || present(&conn)?.len() != count;
        if changed {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            write(&tx, &music).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        Ok::<_, String>((changed, covers_missing(&conn).map_err(|e| e.to_string())?))
    })
    .await
    .map_err(|e| e.to_string())??;
    // The songs stand without the playlists, which an older server may not have and which stay as they were.
    let lists = lists::mine(&me.app.state::<Database>())?.sync(true).await.unwrap_or_else(|e| {
        tracing::warn!("[AURALIS] playlists not synced: {e}");
        lists::Looked { changed: false, importing: false }
    });
    // Signed out while this ran: what it wrote goes too.
    if me.saved().token.is_none() {
        clear(me)?;
        return Err("Not signed in to Auralis".into());
    }
    if let (true, Some(folder)) = (changed || lists.changed, downloads) {
        let db = me.app.state::<Database>().inner().clone();
        let joined = tauri::async_runtime::spawn_blocking(move || downloads::rejoin_all(&db, &folder)).await;
        if let Err(e) = joined.map_err(|e| e.to_string()).and_then(|joined| joined) {
            tracing::warn!("[AURALIS] downloads not joined with their songs: {e}");
        }
    }
    me.update(|s| s.library = Some(print));
    if !covers.is_empty() {
        tauri::async_runtime::spawn(save_covers(me, covers));
    }
    Ok(Synced { changed: changed || lists.changed, tracks: count, importing: lists.importing })
}

/// Every track a sync brought, by its ref: its id, and whether it was since saved as a file, which keeps it. A
/// song added from a search, which only streams, has a `ytmusic:` ref and is not a sync's to take away. Nor is one
/// that is here only for a playlist.
fn present(conn: &Connection) -> Result<HashMap<String, (i64, bool)>, String> {
    let read = || -> rusqlite::Result<HashMap<String, (i64, bool)>> {
        conn.prepare(
            "SELECT external_id, id, source_type IS NOT ?1 FROM tracks
             WHERE external_id LIKE 'jellyfin:%' AND listed_only IS NOT 1",
        )?
        .query_map([SOURCE], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect()
    };
    read().map_err(|e| e.to_string())
}

fn write(tx: &Transaction, music: &Music) -> rusqlite::Result<()> {
    let present = present(tx).map_err(|_| rusqlite::Error::InvalidQuery)?;
    let mut kept: HashSet<String> = HashSet::new();
    let mut taken: HashSet<i64> = HashSet::new();
    for album in &music.albums {
        if album.tracks.is_empty() {
            continue;
        }
        let artist = joined(&album.artists).or_else(|| joined(&album.tracks[0].artists));
        let id = album_row(tx, &album.title, artist.as_deref(), &taken)?;
        taken.insert(id);
        if !album.artists.is_empty() {
            crate::db::artists::set_album_artists(tx, id, &album.artists)?;
        }
        let cover = album.art.as_ref().map(|_| format!("{COVER}{}", album.id.key()));
        for track in &album.tracks {
            let key = track.id.key();
            kept.insert(key.clone());
            if present.get(&key).is_some_and(|(_, saved)| *saved) {
                continue;
            }
            let names = if track.artists.is_empty() { &album.artists } else { &track.artists };
            // The album is set below: by itself, `insert_or_update_track` would match it by title alone.
            let (row, _) = queries::insert_or_update_track(tx, &TrackInsert {
                path: format!("{TRACK}{key}"),
                title: Some(track.title.clone()),
                artist: joined(names),
                album: None,
                album_artist: None,
                track_number: track.number,
                disc_number: track.disc,
                duration: track.duration.map(|d| d.round() as i32),
                album_art: None,
                track_cover: None,
                format: None,
                bitrate: None,
                source_type: Some(SOURCE.into()),
                cover_url: cover.clone(),
                external_id: Some(key),
                content_hash: None,
                local_src: None,
                musicbrainz_recording_id: None,
                metadata_json: None,
                file_id: None,
                mtime: None,
                size: None,
            })?;
            tx.execute("UPDATE tracks SET album = ?1, album_id = ?2 WHERE id = ?3", params![album.title, id, row])?;
            crate::db::artists::set_track_artists(tx, row, names)?;
        }
    }
    for (key, (id, saved)) in &present {
        if !saved && !kept.contains(key) {
            tx.execute("DELETE FROM tracks WHERE id = ?1", [id])?;
        }
    }
    crate::commands::subsonic::prune_orphaned_library_entities(tx)
}

fn joined(names: &[String]) -> Option<String> {
    if names.is_empty() { None } else { Some(names.join(", ")) }
}

/// The album of this title and artist, made if there is none. The phone's own files of it join it.
fn album_row(tx: &Transaction, title: &str, artist: Option<&str>, taken: &HashSet<i64>) -> rusqlite::Result<i64> {
    let same: Vec<i64> = tx
        .prepare_cached("SELECT id FROM albums WHERE name = ?1 AND (artist = ?2 COLLATE NOCASE OR artist IS ?2)")?
        .query_map(params![title, artist], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // One a rescan of the phone's own files left with no artist is the same album still.
    let unsigned = tx
        .prepare_cached("SELECT id FROM albums WHERE name = ?1 AND artist IS NULL")?
        .query_map([title], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?
        .into_iter()
        .find(|id| !taken.contains(id));
    // Two of the server's albums may share a title and an artist: each keeps its own.
    if let Some(id) = same.into_iter().find(|id| !taken.contains(id)) {
        return Ok(id);
    }
    if let Some(id) = unsigned {
        tx.execute("UPDATE albums SET artist = ?1 WHERE id = ?2", params![artist, id])?;
        return Ok(id);
    }
    tx.execute("INSERT INTO albums (name, artist) VALUES (?1, ?2)", params![title, artist])?;
    Ok(tx.last_insert_rowid())
}

/// The albums with no art saved, and the ref of the art the server has.
fn covers_missing(conn: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    let rows: Vec<(i64, Option<String>, String)> = conn
        .prepare(
            "SELECT a.id, a.art_path, MIN(t.cover_url) FROM albums a JOIN tracks t ON t.album_id = a.id
             WHERE t.source_type = ?1 AND t.cover_url IS NOT NULL GROUP BY a.id",
        )?
        .query_map([SOURCE], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, art, _)| !art.as_ref().is_some_and(|art| Path::new(art).exists()))
        .filter_map(|(id, _, cover)| Some((id, cover.strip_prefix(COVER)?.to_string())))
        .collect())
}

async fn save_covers(me: &'static Auralis, covers: Vec<(i64, String)>) {
    let saved = futures::stream::iter(covers)
        .map(|(album, item)| async move { save_cover(me, album, &item).await.is_some() })
        .buffer_unordered(4)
        .filter(|ok| std::future::ready(*ok))
        .count()
        .await;
    if saved > 0 {
        let _ = me.app.emit("auralis-covers", saved);
    }
}

async fn save_cover(me: &Auralis, album: i64, item: &str) -> Option<()> {
    let saved = me.saved();
    let response = me
        .media
        .get(format!("{}/api/media/{item}/art", saved.server))
        .bearer_auth(saved.token?)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response.bytes().await.ok()?;
    let db = me.app.state::<Database>();
    let conn = db.conn.lock().ok()?;
    // Gone meanwhile, its id may be another album's soon.
    conn.query_row("SELECT 1 FROM albums WHERE id = ?1", [album], |_| Ok(())).optional().ok()??;
    let file = cover_storage::save_album_art(album, &bytes).ok()?;
    queries::update_album_art_path(&conn, album, Some(&file)).ok()
}

/// Takes everything synced out again. What was saved as a file stays, as the phone's own.
pub fn clear(me: &Auralis) -> Result<(), String> {
    me.update(|s| s.library = None);
    let db = me.app.state::<Database>();
    let mut conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut all = || -> rusqlite::Result<()> {
        let tx = conn.transaction()?;
        wipe(&tx)?;
        tx.commit()
    };
    all().map_err(|e| e.to_string())
}

pub(super) fn wipe(tx: &Transaction) -> rusqlite::Result<()> {
    lists::clear(tx)?;
    tx.execute("DELETE FROM tracks WHERE source_type = ?1", [SOURCE])?;
    crate::commands::subsonic::prune_orphaned_library_entities(tx)
}
