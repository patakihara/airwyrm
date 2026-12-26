//! The person's Auralis music lists, as playlists in Audion's own database, so that every page and the car's browser
//! has them. `playlists.auralis_id` says which list one is; a playlist without it is the phone's own and is never
//! touched here. The server is the truth: an edit is made there first, and what it answers is written here.
//!
//! A song on a list that the library lacks has a row of its own with `tracks.listed_only`, which keeps it out of the
//! library's songs and artists. It goes when no playlist holds it.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Mutex;

use futures::StreamExt;
use reqwest::Method;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::State;

use super::library::{COVER, Ref, SOURCE, SYNCING, TRACK};
use super::{Auralis, auralis, refusal};
use crate::db::{Database, models::TrackInsert, playlists, queries};

/// How many lists are read at once.
const AT_ONCE: usize = 4;
/// How many unfinished imports a look at the lists follows. The server runs one at a time, the oldest first.
const FOLLOWED: usize = 2;

/// What edits and a sync must know of each other.
struct Edits {
    /// One edit at a time, so that the answers are written in the order the server gave them.
    one: tokio::sync::Mutex<()>,
    /// The lists edited here since the sync under way began: what it read of them may be older. Read and written
    /// with the database held.
    since: Mutex<Option<HashSet<String>>>,
}

impl Edits {
    const fn new() -> Edits {
        Edits { one: tokio::sync::Mutex::const_new(()), since: Mutex::new(None) }
    }

    fn note(&self, list: &str) {
        if let Some(edited) = self.since.lock().unwrap().as_mut() {
            edited.insert(list.into());
        }
    }
}

static EDITS: Edits = Edits::new();

/// The server, as far as the lists need it.
pub(crate) trait Server: Sync {
    fn ask(&self, method: Method, path: &str, body: Option<Value>) -> impl Future<Output = Answered> + Send;
    fn token(&self) -> Option<String>;
}

type Answered = Result<(u16, Value), String>;

impl Server for Auralis {
    fn ask(&self, method: Method, path: &str, body: Option<Value>) -> impl Future<Output = Answered> + Send {
        self.call(method, path, body)
    }

    fn token(&self) -> Option<String> {
        self.saved().token
    }
}

/// The lists, on the server and in the database.
pub(crate) struct Playlists<'a, S> {
    server: &'a S,
    db: &'a Database,
    edits: &'a Edits,
}

/// The person's own.
pub(crate) fn mine(db: &Database) -> Result<Playlists<'_, Auralis>, String> {
    Ok(Playlists { server: auralis()?, db, edits: &EDITS })
}

#[derive(Deserialize)]
struct Lists {
    lists: Vec<Summary>,
}

#[derive(Deserialize)]
struct Summary {
    id: String,
    kind: String,
    name: String,
    count: usize,
}

#[derive(Deserialize)]
struct List {
    id: String,
    name: String,
    items: Vec<Item>,
    #[serde(default)]
    import: Option<Import>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "ref")]
    id: Ref,
    title: String,
    /// Its artists, as one name.
    sub: Option<String>,
    art: Option<String>,
    duration: Option<f64>,
}

/// Where a list's import from Spotify stands, kept with the playlist for its page to say.
#[derive(Clone, Serialize, Deserialize)]
pub struct Import {
    state: String,
    done: u32,
    total: u32,
    #[serde(default)]
    unmatched: Vec<Unmatched>,
    #[serde(default)]
    stopped: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Unmatched {
    reason: String,
    title: Option<String>,
    #[serde(default)]
    artists: Vec<String>,
}

impl Import {
    fn runs(&self) -> bool {
        self.state == "reading" || self.state == "matching"
    }
}

/// A list as the database has it.
struct Known {
    name: String,
    count: usize,
    importing: bool,
}

#[derive(Serialize)]
pub struct Looked {
    /// Whether the playlists must be read again.
    pub changed: bool,
    /// Whether an import still fills one.
    pub importing: bool,
}

// ── From the server ─────────────────────────────────────────────────────────

/// Looks for what changed in the lists alone, for the cost of one request when nothing did.
#[tauri::command]
pub async fn auralis_sync_lists(db: State<'_, Database>) -> Result<Looked, String> {
    let _one = SYNCING.lock().await;
    mine(&db)?.sync(false).await
}

impl<S: Server> Playlists<'_, S> {
    /// Brings the playlists in line with the lists on the server, reading `all` of them or those that seem changed.
    /// The caller holds `SYNCING`.
    pub(super) async fn sync(&self, all: bool) -> Result<Looked, String> {
        *self.edits.since.lock().unwrap() = Some(HashSet::new());
        let token = self.server.token();
        let lists = music_lists(self.server.ask(Method::GET, "/api/lists", None).await?)?;
        let known = {
            let conn = self.db.conn.lock().map_err(|e| e.to_string())?;
            known(&conn).map_err(|e| e.to_string())?
        };
        let wanted = if all { lists.iter().map(|l| l.id.clone()).collect() } else { seem_changed(&lists, &known) };
        // One that cannot be read is left as it is here.
        let read: Vec<List> = futures::stream::iter(wanted)
            .map(|id| async move {
                let list = self.read(&id).await;
                list.inspect_err(|e| tracing::warn!("[AURALIS] a playlist was not read: {e}")).ok()
            })
            .buffered(AT_ONCE)
            .filter_map(std::future::ready)
            .collect()
            .await;
        let ids = lists.into_iter().map(|l| l.id).collect();
        self.write(&token, |tx| {
            let edited = self.edits.since.lock().unwrap().take().unwrap_or_default();
            let changed = write_all(tx, &ids, &read, &edited)?;
            let importing = self::known(tx)?.values().any(|list| list.importing);
            Ok(Looked { changed, importing })
        })
    }

    async fn read(&self, id: &str) -> Result<List, String> {
        list(self.server.ask(Method::GET, &path(id), None).await?)
    }

    /// Writes unless the person signed out, or in as another, since `token` was read. Signing out takes the token
    /// away before it empties the database, so nothing written here outlives it.
    fn write<T>(
        &self,
        token: &Option<String>,
        write: impl FnOnce(&Transaction) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        let mut conn = self.db.conn.lock().map_err(|e| e.to_string())?;
        if token.is_none() || self.server.token() != *token {
            return Err("Not signed in to Auralis".into());
        }
        let both = || -> rusqlite::Result<T> {
            let tx = conn.transaction()?;
            let done = write(&tx)?;
            tx.commit()?;
            Ok(done)
        };
        both().map_err(|e| e.to_string())
    }
}

fn music_lists((status, answer): (u16, Value)) -> Result<Vec<Summary>, String> {
    if status != 200 {
        return Err(refusal(status, &answer));
    }
    let all: Lists = serde_json::from_value(answer).map_err(|_| "Auralis sent an odd answer")?;
    Ok(all.lists.into_iter().filter(|l| l.kind == "music").collect())
}

fn list((status, answer): (u16, Value)) -> Result<List, String> {
    if status != 200 {
        return Err(refusal(status, &answer));
    }
    serde_json::from_value(answer).map_err(|_| "Auralis sent an odd answer".into())
}

fn path(id: &str) -> String {
    format!("/api/lists/{id}")
}

/// The lists that are new, that another name or number of songs tells apart, or whose import goes on.
fn seem_changed(lists: &[Summary], known: &HashMap<String, Known>) -> Vec<String> {
    let mut followed = 0;
    let changed = lists.iter().filter(|list| {
        let Some(here) = known.get(&list.id) else { return true };
        let follow = here.importing && followed < FOLLOWED;
        followed += usize::from(follow);
        follow || here.name != list.name || here.count != list.count
    });
    changed.map(|list| list.id.clone()).collect()
}

// ── In the database ─────────────────────────────────────────────────────────

fn known(conn: &Connection) -> rusqlite::Result<HashMap<String, Known>> {
    conn.prepare(
        "SELECT p.auralis_id, p.name, p.auralis_import, COUNT(pt.track_id) FROM playlists p
         LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
         WHERE p.auralis_id IS NOT NULL GROUP BY p.id",
    )?
    .query_map([], |row| {
        let import: Option<String> = row.get(2)?;
        Ok((row.get(0)?, Known {
            name: row.get(1)?,
            count: row.get::<_, i64>(3)? as usize,
            importing: parsed(import).is_some_and(|i| i.runs()),
        }))
    })?
    .collect()
}

fn parsed(import: Option<String>) -> Option<Import> {
    serde_json::from_str(&import?).ok()
}

/// Writes the lists `read`, and takes out those the server no longer names in `ids`, but leaves the `edited` ones.
/// Says whether anything changed.
fn write_all(tx: &Transaction, ids: &HashSet<String>, read: &[List], edited: &HashSet<String>) -> rusqlite::Result<bool> {
    let mut changed = false;
    for list in read.iter().filter(|list| !edited.contains(&list.id)) {
        changed |= write_list(tx, list)?.1;
    }
    for id in known(tx)?.into_keys().filter(|id| !ids.contains(id) && !edited.contains(id)) {
        tx.execute("DELETE FROM playlists WHERE auralis_id = ?1", [id])?;
        changed = true;
    }
    prune(tx)?;
    Ok(changed)
}

/// The playlist a list is, made if there is none, and whether anything of it changed.
fn write_list(tx: &Transaction, list: &List) -> rusqlite::Result<(i64, bool)> {
    let import = list.import.as_ref().and_then(|i| serde_json::to_string(i).ok());
    let here: Option<(i64, String, Option<String>)> = tx
        .query_row(
            "SELECT id, name, auralis_import FROM playlists WHERE auralis_id = ?1",
            [&list.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let (id, mut changed) = match here {
        Some((id, name, was)) => (id, name != list.name || was != import),
        None => (playlists::create_playlist(tx, &list.name, None)?, true),
    };
    if changed {
        tx.execute(
            "UPDATE playlists SET name = ?1, auralis_id = ?2, auralis_import = ?3 WHERE id = ?4",
            params![list.name, list.id, import, id],
        )?;
    }
    let wanted: Vec<String> = list.items.iter().map(|item| item.id.key()).collect();
    if order(tx, id)? != wanted {
        changed = true;
        tx.execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", [id])?;
        for (position, (item, key)) in list.items.iter().zip(&wanted).enumerate() {
            let track = track_row(tx, item, key)?;
            playlists::set_playlist_track_position(tx, id, track, position as i32)?;
        }
    }
    Ok((id, changed))
}

/// The Auralis list a playlist is, and its name. None for the phone's own.
pub(super) fn named(conn: &Connection, playlist: i64) -> rusqlite::Result<Option<(String, String)>> {
    conn.query_row(
        "SELECT auralis_id, name FROM playlists WHERE id = ?1 AND auralis_id IS NOT NULL",
        [playlist],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// The refs of a playlist's songs, in its order.
pub(super) fn order(conn: &Connection, playlist: i64) -> rusqlite::Result<Vec<String>> {
    conn.prepare(
        "SELECT COALESCE(t.external_id, '') FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id
         WHERE pt.playlist_id = ?1 ORDER BY pt.position",
    )?
    .query_map([playlist], |row| row.get(0))?
    .collect()
}

/// The row of a song, wherever it came from: the library, a search, or a file saved of it. Else one of its own.
fn track_row(tx: &Transaction, item: &Item, key: &str) -> rusqlite::Result<i64> {
    let here: Option<i64> = tx
        .prepare_cached("SELECT id FROM tracks WHERE external_id = ?1 ORDER BY listed_only, id LIMIT 1")?
        .query_row([key], |row| row.get(0))
        .optional()?;
    if let Some(id) = here {
        return Ok(id);
    }
    let (id, _) = queries::insert_or_update_track(tx, &TrackInsert {
        path: format!("{TRACK}{key}"),
        title: Some(item.title.clone()),
        artist: item.sub.clone(),
        album: None,
        album_artist: None,
        track_number: None,
        disc_number: None,
        duration: item.duration.map(|d| d.round() as i32),
        album_art: None,
        track_cover: None,
        format: None,
        bitrate: None,
        source_type: Some(SOURCE.into()),
        cover_url: item.art.as_ref().map(|art| format!("{COVER}{art}")),
        external_id: Some(key.into()),
        content_hash: None,
        local_src: None,
        musicbrainz_recording_id: None,
        metadata_json: None,
        file_id: None,
        mtime: None,
        size: None,
    })?;
    tx.execute("UPDATE tracks SET listed_only = 1 WHERE id = ?1", [id])?;
    Ok(id)
}

/// Takes out the songs that were here only for a playlist, once none holds them.
fn prune(tx: &Transaction) -> rusqlite::Result<()> {
    let gone = tx.execute(
        "DELETE FROM tracks WHERE listed_only = 1 AND id NOT IN (SELECT track_id FROM playlist_tracks)",
        [],
    )?;
    if gone > 0 {
        crate::commands::subsonic::prune_orphaned_library_entities(tx)?;
    }
    Ok(())
}

/// Takes every Auralis playlist out, as signing out does.
pub(super) fn clear(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM playlists WHERE auralis_id IS NOT NULL", [])?;
    Ok(())
}

// ── Edits ───────────────────────────────────────────────────────────────────

/// The Auralis list a playlist is, or None for the phone's own.
pub fn list_of(db: &Database, playlist: i64) -> Result<Option<String>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    conn.query_row("SELECT auralis_id FROM playlists WHERE id = ?1", [playlist], |row| row.get(0))
        .optional()
        .map(Option::flatten)
        .map_err(|e| e.to_string())
}

/// Makes a playlist in Auralis.
#[tauri::command]
pub async fn auralis_list_create(name: String, db: State<'_, Database>) -> Result<i64, String> {
    mine(&db)?.create(&name).await
}

/// Puts a song on an Auralis playlist by its ref, so that one from a search need not be in the library.
#[tauri::command]
pub async fn auralis_list_add(playlist_id: i64, item: String, db: State<'_, Database>) -> Result<(), String> {
    let list = list_of(&db, playlist_id)?.ok_or("Not an Auralis playlist")?;
    mine(&db)?.add(&list, &item).await
}

#[tauri::command]
pub fn auralis_list_import(playlist_id: i64, db: State<'_, Database>) -> Result<Option<Import>, String> {
    let conn = db.conn.lock().map_err(|e| e.to_string())?;
    let import = conn
        .query_row("SELECT auralis_import FROM playlists WHERE id = ?1", [playlist_id], |row| row.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(parsed(import.flatten()))
}

/// What the page says in words, as it does a refusal's code.
const ONLY_ON_PHONE: &str = "Not on Auralis: only_on_phone";
const CHANGED: &str = "Changed on the server: list_changed";

/// Whether Auralis can have a song on a list, by its ref: the library's songs and those that stream.
fn known_ref(item: &str) -> bool {
    super::is_song(item) && !item.contains('#')
}

impl<S: Server> Playlists<'_, S> {
    /// Asks the server for a change, and writes what it made of it. Gives the playlist.
    async fn change(&self, method: Method, path: &str, body: Value) -> Result<i64, String> {
        let _one = self.edits.one.lock().await;
        let token = self.server.token();
        let list = list(self.server.ask(method, path, Some(body)).await?)?;
        self.write_edited(&token, &list)
    }

    fn write_edited(&self, token: &Option<String>, list: &List) -> Result<i64, String> {
        self.write(token, |tx| {
            let (id, _) = write_list(tx, list)?;
            prune(tx)?;
            self.edits.note(&list.id);
            Ok(id)
        })
    }

    async fn create(&self, name: &str) -> Result<i64, String> {
        self.change(Method::POST, "/api/lists", json!({ "kind": "music", "name": name })).await
    }

    pub(crate) async fn rename(&self, list: &str, name: &str) -> Result<(), String> {
        self.change(Method::PATCH, &path(list), json!({ "name": name })).await.map(drop)
    }

    pub(crate) async fn delete(&self, list: &str) -> Result<(), String> {
        let _one = self.edits.one.lock().await;
        let token = self.server.token();
        match self.server.ask(Method::DELETE, &path(list), None).await? {
            // Deleted elsewhere before is as good.
            (200 | 404, _) => {}
            (status, answer) => return Err(refusal(status, &answer)),
        }
        self.write(&token, |tx| {
            tx.execute("DELETE FROM playlists WHERE auralis_id = ?1", [list])?;
            prune(tx)?;
            self.edits.note(list);
            Ok(())
        })
    }

    async fn add(&self, list: &str, item: &str) -> Result<(), String> {
        let (source, id) = item.split_once(':').filter(|_| known_ref(item)).ok_or(ONLY_ON_PHONE)?;
        let body = json!({ "ref": { "source": source, "id": id } });
        self.change(Method::POST, &format!("{}/items", path(list)), body).await.map(drop)
    }

    pub(crate) async fn add_track(&self, list: &str, track: i64) -> Result<(), String> {
        self.add(list, &self.ref_of(track)?.ok_or(ONLY_ON_PHONE)?).await
    }

    pub(crate) async fn remove_track(&self, list: &str, track: i64) -> Result<(), String> {
        let Some(key) = self.ref_of(track)? else { return Ok(()) };
        self.reset(list, |keys| Some(keys.into_iter().filter(|k| *k != key).collect())).await
    }

    pub(crate) async fn reorder(&self, list: &str, playlist: i64, from: usize, to: usize) -> Result<(), String> {
        let here = {
            let conn = self.db.conn.lock().map_err(|e| e.to_string())?;
            order(&conn, playlist).map_err(|e| e.to_string())?
        };
        self.reset(list, |keys| moved(keys, &here, from, to)).await
    }

    /// Sets the songs of a list to what `edit` makes of those the server has now, which may be more than are here.
    /// When it makes nothing of them, what the server has is written here all the same.
    async fn reset(&self, id: &str, edit: impl FnOnce(Vec<String>) -> Option<Vec<String>>) -> Result<(), String> {
        let _one = self.edits.one.lock().await;
        let token = self.server.token();
        let now = self.read(id).await?;
        let Some(keys) = edit(now.items.iter().map(|item| item.id.key()).collect()) else {
            self.write_edited(&token, &now)?;
            return Err(CHANGED.into());
        };
        let refs: Vec<Value> = keys
            .iter()
            .filter_map(|key| key.split_once(':'))
            .map(|(source, id)| json!({ "source": source, "id": id }))
            .collect();
        let body = json!({ "refs": refs });
        let after = list(self.server.ask(Method::PUT, &format!("{}/items", path(id)), Some(body)).await?)?;
        self.write_edited(&token, &after).map(drop)
    }

    fn ref_of(&self, track: i64) -> Result<Option<String>, String> {
        let conn = self.db.conn.lock().map_err(|e| e.to_string())?;
        let id: Option<String> = conn
            .query_row("SELECT external_id FROM tracks WHERE id = ?1", [track], |row| row.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .flatten();
        Ok(id.filter(|id| known_ref(id)))
    }
}

/// `keys` with the song that is at `from` in `here` put where the one at `to` is, on the side it came from. None when
/// either is no longer among them.
fn moved(mut keys: Vec<String>, here: &[String], from: usize, to: usize) -> Option<Vec<String>> {
    let (song, beside) = (here.get(from)?, here.get(to)?);
    if from == to {
        return Some(keys);
    }
    let at = keys.iter().position(|key| key == song)?;
    let song = keys.remove(at);
    let place = keys.iter().position(|key| key == beside)?;
    keys.insert(if to > from { place + 1 } else { place }, song);
    Some(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that keeps lists as Auralis does, and refuses what `down` begins.
    struct Fake {
        lists: Mutex<Vec<Value>>,
        down: Mutex<Vec<String>>,
        asked: Mutex<Vec<String>>,
        token: Mutex<Option<String>>,
    }

    impl Fake {
        fn with(lists: Vec<Value>) -> Fake {
            Fake {
                lists: Mutex::new(lists),
                down: Mutex::default(),
                asked: Mutex::default(),
                token: Mutex::new(Some("a token".into())),
            }
        }

        fn set(&self, id: &str, field: &str, value: Value) {
            let mut lists = self.lists.lock().unwrap();
            lists.iter_mut().find(|l| l["id"] == id).unwrap()[field] = value;
        }

        fn keys(&self, id: &str) -> Vec<String> {
            let lists = self.lists.lock().unwrap();
            let list = lists.iter().find(|l| l["id"] == id).unwrap();
            let items = list["items"].as_array().unwrap().iter();
            items.map(|i| format!("{}:{}", text(&i["ref"]["source"]), text(&i["ref"]["id"]))).collect()
        }

        fn fail(&self, what: &str) {
            self.down.lock().unwrap().push(what.into());
        }

        fn asked(&self) -> Vec<String> {
            std::mem::take(&mut self.asked.lock().unwrap())
        }

        fn answer(&self, method: &Method, path: &str, body: Option<Value>) -> Answered {
            let asked = format!("{method} {path}");
            self.asked.lock().unwrap().push(asked.clone());
            if self.down.lock().unwrap().iter().any(|down| asked.starts_with(down)) {
                return Ok((502, json!({ "error": "upstream_failed" })));
            }
            let mut lists = self.lists.lock().unwrap();
            if path == "/api/lists" {
                if *method == Method::POST {
                    let name = body.unwrap()["name"].clone();
                    lists.push(list_of_songs("made", text(&name), &[]));
                    return Ok((200, lists.last().unwrap().clone()));
                }
                let all: Vec<Value> = lists.iter().map(summary).collect();
                return Ok((200, json!({ "lists": all })));
            }
            let (id, items) = match path.strip_prefix("/api/lists/").unwrap().split_once('/') {
                Some((id, _)) => (id, true),
                None => (path.strip_prefix("/api/lists/").unwrap(), false),
            };
            let Some(at) = lists.iter().position(|l| l["id"] == id) else {
                return Ok((404, json!({ "error": "not_found" })));
            };
            if *method == Method::DELETE {
                lists.remove(at);
                return Ok((200, json!({ "ok": true })));
            }
            let list = &mut lists[at];
            match (method.as_str(), items) {
                ("PATCH", false) => list["name"] = body.unwrap()["name"].clone(),
                ("POST", true) => {
                    let item = song_of(&body.unwrap()["ref"]);
                    list["items"].as_array_mut().unwrap().push(item);
                }
                ("PUT", true) => {
                    let refs = body.unwrap()["refs"].as_array().unwrap().iter().map(song_of).collect();
                    list["items"] = Value::Array(refs);
                }
                _ => {}
            }
            Ok((200, list.clone()))
        }
    }

    impl Server for Fake {
        fn ask(&self, method: Method, path: &str, body: Option<Value>) -> impl Future<Output = Answered> + Send {
            std::future::ready(self.answer(&method, path, body))
        }

        fn token(&self) -> Option<String> {
            self.token.lock().unwrap().clone()
        }
    }

    fn text(value: &Value) -> &str {
        value.as_str().unwrap()
    }

    fn song_of(id: &Value) -> Value {
        json!({
            "ref": id, "kind": "song", "title": format!("Song {}", text(&id["id"])), "sub": "An Artist",
            "art": format!("/api/media/{}:{}/art", text(&id["source"]), text(&id["id"])),
            "duration": 200.4, "publishedAt": null, "progress": null, "finished": false,
        })
    }

    fn list_of_songs(id: &str, name: &str, keys: &[&str]) -> Value {
        let items: Vec<Value> = keys
            .iter()
            .map(|key| key.split_once(':').unwrap())
            .map(|(source, id)| song_of(&json!({ "source": source, "id": id })))
            .collect();
        json!({ "id": id, "kind": "music", "name": name, "items": items, "import": null })
    }

    fn summary(list: &Value) -> Value {
        let count = list["items"].as_array().unwrap().len();
        json!({ "id": list["id"], "kind": list["kind"], "name": list["name"], "count": count })
    }

    fn import(state: &str, done: u32) -> Value {
        json!({
            "source": "spotify", "state": state, "done": done, "total": 9, "duplicates": 0, "stopped": null, "importedAt": 1,
            "unmatched": [{ "position": 0, "reason": "noMatch", "title": "Lost", "artists": ["Them"], "album": null, "duration": null }],
        })
    }

    /// The library holds `jellyfin:a` and `jellyfin:b`, and the phone a file and a playlist of its own with it.
    fn database() -> Database {
        let db = Database::new_in_memory();
        {
            let conn = db.conn.lock().unwrap();
            queries::init_fts(&conn).unwrap();
            conn.execute_batch(
                "INSERT INTO tracks (id, path, title, source_type, external_id) VALUES
                   (1, 'auralis://jellyfin:a', 'A', 'auralis', 'jellyfin:a'),
                   (2, 'auralis://jellyfin:b', 'B', 'auralis', 'jellyfin:b'),
                   (3, '/music/own.mp3', 'Own', 'local', NULL);
                 INSERT INTO playlists (id, name) VALUES (1, 'Phone');
                 INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (1, 3, 0);",
            )
            .unwrap();
        }
        db
    }

    fn lists<'a>(server: &'a Fake, db: &'a Database, edits: &'a Edits) -> Playlists<'a, Fake> {
        Playlists { server, db, edits }
    }

    /// Each playlist's name and its songs' refs.
    fn shown(db: &Database) -> Vec<(String, Vec<String>)> {
        let conn = db.conn.lock().unwrap();
        let all = queries::get_all_playlists(&conn).unwrap();
        all.iter()
            .map(|p| {
                let songs = queries::get_playlist_tracks(&conn, p.id).unwrap();
                (p.name.clone(), songs.into_iter().map(|t| t.external_id.unwrap_or(t.path)).collect())
            })
            .collect()
    }

    fn row(name: &str, songs: &[&str]) -> (String, Vec<String>) {
        (name.into(), songs.iter().map(|s| s.to_string()).collect())
    }

    fn id_of(db: &Database, list: &str) -> i64 {
        let conn = db.conn.lock().unwrap();
        conn.query_row("SELECT id FROM playlists WHERE auralis_id = ?1", [list], |r| r.get(0)).unwrap()
    }

    fn track_of(db: &Database, key: &str) -> Option<i64> {
        let conn = db.conn.lock().unwrap();
        conn.query_row("SELECT id FROM tracks WHERE external_id = ?1", [key], |r| r.get(0)).optional().unwrap()
    }

    fn library(db: &Database) -> Vec<String> {
        let conn = db.conn.lock().unwrap();
        queries::get_all_tracks_with_paths(&conn).unwrap().into_iter().map(|t| t.path).collect()
    }

    fn phone() -> (String, Vec<String>) {
        row("Phone", &["/music/own.mp3"])
    }

    #[tokio::test]
    async fn a_music_list_is_a_playlist_in_its_order_and_no_other_list_is() {
        let db = database();
        let mut spoken = list_of_songs("s", "Spoken", &[]);
        spoken["kind"] = json!("listening");
        let server = Fake::with(vec![spoken, list_of_songs("m", "Mix", &["jellyfin:b", "ytmusic:x", "jellyfin:a"])]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        assert!(mine.sync(true).await.unwrap().changed);
        assert_eq!(shown(&db), [row("Mix", &["jellyfin:b", "ytmusic:x", "jellyfin:a"]), phone()]);
        let conn = db.conn.lock().unwrap();
        let streamed = queries::get_track_by_id(&conn, conn.query_row(
            "SELECT id FROM tracks WHERE external_id = 'ytmusic:x'", [], |r| r.get(0)).unwrap()).unwrap().unwrap();
        assert_eq!(streamed.path, "auralis://ytmusic:x");
        assert_eq!(streamed.source_type.as_deref(), Some("auralis"));
        assert_eq!(streamed.cover_url.as_deref(), Some("auralis-cover:///api/media/ytmusic:x/art"));
        assert_eq!(streamed.duration, Some(200));
    }

    #[tokio::test]
    async fn a_second_sync_changes_nothing_and_a_later_one_reorders_renames_and_removes() {
        let db = database();
        let server = Fake::with(vec![
            list_of_songs("m", "Mix", &["jellyfin:a", "jellyfin:b"]),
            list_of_songs("n", "Nights", &["jellyfin:a"]),
        ]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        let id = id_of(&db, "m");
        assert!(!mine.sync(true).await.unwrap().changed);

        *server.lists.lock().unwrap() = vec![list_of_songs("m", "Mornings", &["jellyfin:b", "jellyfin:a"])];
        assert!(mine.sync(true).await.unwrap().changed);
        assert_eq!(shown(&db), [row("Mornings", &["jellyfin:b", "jellyfin:a"]), phone()]);
        assert_eq!(id_of(&db, "m"), id);
    }

    #[tokio::test]
    async fn a_song_here_only_for_a_playlist_is_not_in_the_library() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &["ytmusic:x"])]);
        let edits = Edits::new();
        lists(&server, &db, &edits).sync(true).await.unwrap();
        assert!(!library(&db).contains(&"auralis://ytmusic:x".to_string()));
        let conn = db.conn.lock().unwrap();
        assert!(queries::get_all_artists(&conn).unwrap().is_empty());
        assert!(queries::get_tracks_by_artist(&conn, "An Artist").unwrap().is_empty());
        assert!(queries::search_tracks(&conn, "Song", 10, 0).unwrap().is_empty());
        assert!(queries::search_artists_by_name(&conn, "An", 10).unwrap().is_empty());
        assert_eq!(queries::get_tracks_paginated(&conn, 10, 0).unwrap().len(), 3);
        assert!(queries::get_all_albums(&conn).unwrap().is_empty());
    }

    #[tokio::test]
    async fn such_a_song_goes_with_the_last_playlist_that_holds_it() {
        let db = database();
        let server = Fake::with(vec![
            list_of_songs("m", "Mix", &["ytmusic:x", "ytmusic:y"]),
            list_of_songs("n", "Nights", &["ytmusic:x"]),
        ]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        {
            // On a playlist of the phone's own as well.
            let conn = db.conn.lock().unwrap();
            conn.execute("INSERT INTO playlist_tracks SELECT 1, id, 1 FROM tracks WHERE external_id = 'ytmusic:x'", []).unwrap();
        }
        server.lists.lock().unwrap().clear();
        mine.sync(true).await.unwrap();
        assert_eq!(track_of(&db, "ytmusic:y"), None);
        assert!(track_of(&db, "ytmusic:x").is_some());
        {
            let conn = db.conn.lock().unwrap();
            conn.execute("DELETE FROM playlist_tracks WHERE position = 1", []).unwrap();
        }
        mine.sync(true).await.unwrap();
        assert_eq!(track_of(&db, "ytmusic:x"), None);
        assert_eq!(shown(&db), [phone()]);
    }

    #[tokio::test]
    async fn a_song_added_from_a_search_or_saved_as_a_file_stays_without_a_playlist() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &["ytmusic:added", "ytmusic:later", "ytmusic:saved"])]);
        let from_search = |id: i64| {
            let conn = db.conn.lock().unwrap();
            let track = queries::get_track_by_id(&conn, id).unwrap().unwrap();
            let again = TrackInsert {
                path: track.path, title: track.title, artist: track.artist, album: None, album_artist: None,
                track_number: None, disc_number: None, duration: track.duration, album_art: None, track_cover: None,
                format: None, bitrate: None, source_type: track.source_type, cover_url: track.cover_url,
                external_id: track.external_id, content_hash: None, local_src: None, musicbrainz_recording_id: None,
                metadata_json: None, file_id: None, mtime: None, size: None,
            };
            queries::insert_or_update_track(&conn, &again).unwrap();
        };
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO tracks (id, path, title, source_type, external_id)
                 VALUES (9, 'auralis://ytmusic:added', 'Added', 'auralis', 'ytmusic:added')",
                [],
            )
            .unwrap();
        }
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        assert_eq!(track_of(&db, "ytmusic:added"), Some(9));
        // Added from a search, and downloaded, after the playlist brought them.
        from_search(track_of(&db, "ytmusic:later").unwrap());
        let saved = track_of(&db, "ytmusic:saved").unwrap();
        queries::update_track_after_download(&db.conn.lock().unwrap(), saved, "/music/saved.opus").unwrap();
        assert!(!mine.sync(true).await.unwrap().changed);

        server.lists.lock().unwrap().clear();
        mine.sync(true).await.unwrap();
        let all = library(&db);
        for path in ["auralis://ytmusic:added", "auralis://ytmusic:later", "/music/saved.opus"] {
            assert!(all.contains(&path.to_string()), "{path}");
        }
    }

    #[tokio::test]
    async fn what_cannot_be_read_deletes_nothing() {
        let db = database();
        let server = Fake::with(vec![
            list_of_songs("m", "Mix", &["jellyfin:a", "ytmusic:x"]),
            list_of_songs("n", "Nights", &["jellyfin:b"]),
        ]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        let before = shown(&db);

        // One list of two.
        server.fail("GET /api/lists/m");
        server.set("m", "items", json!([]));
        server.set("n", "name", json!("Late"));
        mine.sync(true).await.unwrap();
        assert_eq!(shown(&db), [row("Late", &["jellyfin:b"]), before[0].clone(), phone()]);

        server.fail("GET /api/lists");
        assert!(mine.sync(true).await.is_err());
        assert_eq!(shown(&db).len(), 3);
    }

    #[test]
    fn an_odd_answer_or_an_older_server_is_an_error_and_not_an_empty_list() {
        assert!(music_lists((404, json!({ "error": "not_found" }))).is_err());
        assert!(music_lists((200, Value::Null)).is_err());
        assert!(music_lists((200, json!({ "items": [] }))).is_err());
        assert!(music_lists((200, json!({ "lists": [] }))).unwrap().is_empty());
    }

    #[tokio::test]
    async fn signing_out_takes_the_auralis_playlists_and_no_other() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &["jellyfin:a", "ytmusic:x"])]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        *server.token.lock().unwrap() = None;
        {
            let mut conn = db.conn.lock().unwrap();
            let tx = conn.transaction().unwrap();
            super::super::library::wipe(&tx).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(shown(&db), [phone()]);
        assert_eq!(library(&db), ["/music/own.mp3"]);
        // What a sync still under way brings then is not written.
        assert!(mine.sync(true).await.is_err());
        assert_eq!(shown(&db), [phone()]);
    }

    #[tokio::test]
    async fn an_edit_is_made_on_the_server_and_then_here() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &["jellyfin:a"])]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        let id = id_of(&db, "m");

        mine.rename("m", "Mornings").await.unwrap();
        mine.add_track("m", 2).await.unwrap();
        mine.add("m", "ytmusic:x").await.unwrap();
        assert_eq!(shown(&db), [row("Mornings", &["jellyfin:a", "jellyfin:b", "ytmusic:x"]), phone()]);
        mine.reorder("m", id, 2, 0).await.unwrap();
        assert_eq!(server.keys("m"), ["ytmusic:x", "jellyfin:a", "jellyfin:b"]);
        mine.reorder("m", id, 0, 1).await.unwrap();
        assert_eq!(server.keys("m"), ["jellyfin:a", "ytmusic:x", "jellyfin:b"]);
        assert_eq!(shown(&db)[0].1, server.keys("m"));

        mine.remove_track("m", track_of(&db, "ytmusic:x").unwrap()).await.unwrap();
        assert_eq!(server.keys("m"), ["jellyfin:a", "jellyfin:b"]);
        assert_eq!(track_of(&db, "ytmusic:x"), None);

        let made = mine.create("New").await.unwrap();
        assert_eq!(id_of(&db, "made"), made);
        mine.delete("m").await.unwrap();
        assert_eq!(shown(&db), [row("New", &[]), phone()]);
    }

    #[tokio::test]
    async fn an_edit_the_server_refuses_changes_nothing_here() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &["jellyfin:a", "ytmusic:x"])]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        let (before, id) = (shown(&db), id_of(&db, "m"));
        for down in ["PATCH", "POST", "PUT", "DELETE"] {
            server.fail(down);
        }
        assert!(mine.rename("m", "Other").await.is_err());
        assert!(mine.add_track("m", 2).await.is_err());
        assert!(mine.remove_track("m", 1).await.is_err());
        assert!(mine.reorder("m", id, 0, 1).await.is_err());
        assert!(mine.delete("m").await.is_err());
        assert!(mine.create("New").await.is_err());
        assert_eq!(shown(&db), before);
    }

    #[tokio::test]
    async fn a_song_only_on_the_phone_is_refused_before_the_server_is_asked() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &[])]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        server.asked();
        assert_eq!(mine.add_track("m", 3).await, Err(ONLY_ON_PHONE.into()));
        assert_eq!(server.asked(), [""; 0]);
    }

    #[tokio::test]
    async fn an_edit_keeps_what_was_added_elsewhere_meanwhile() {
        let db = database();
        let server = Fake::with(vec![list_of_songs("m", "Mix", &["jellyfin:a", "jellyfin:b"])]);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        mine.sync(true).await.unwrap();
        let id = id_of(&db, "m");
        *server.lists.lock().unwrap() = vec![list_of_songs("m", "Mix", &["jellyfin:a", "ytmusic:n", "jellyfin:b"])];
        mine.reorder("m", id, 1, 0).await.unwrap();
        assert_eq!(server.keys("m"), ["jellyfin:b", "jellyfin:a", "ytmusic:n"]);
        mine.remove_track("m", 1).await.unwrap();
        assert_eq!(server.keys("m"), ["jellyfin:b", "ytmusic:n"]);

        // The song to move was taken off elsewhere: nothing is set, and the page then has what is there.
        *server.lists.lock().unwrap() = vec![list_of_songs("m", "Mix", &["ytmusic:n"])];
        assert_eq!(mine.reorder("m", id, 0, 1).await, Err(CHANGED.into()));
        assert_eq!(shown(&db)[0], row("Mix", &["ytmusic:n"]));
    }

    #[test]
    fn what_a_sync_read_before_an_edit_does_not_undo_it() {
        let db = database();
        let mut conn = db.conn.lock().unwrap();
        let tx = conn.transaction().unwrap();
        let older = |keys: &[&str], id: &str| serde_json::from_value::<List>(list_of_songs(id, "Mix", keys)).unwrap();
        write_list(&tx, &older(&["jellyfin:a", "jellyfin:b"], "m")).unwrap();
        write_list(&tx, &older(&[], "made")).unwrap();
        let edited = HashSet::from(["m".to_string(), "made".to_string()]);
        let named = HashSet::from(["m".to_string()]);
        assert!(!write_all(&tx, &named, &[older(&["jellyfin:a"], "m")], &edited).unwrap());
        assert_eq!(known(&tx).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_look_reads_only_what_seems_changed_and_the_imports_under_way() {
        let db = database();
        let mut all: Vec<Value> = ["p", "q", "r"].map(|id| list_of_songs(id, id, &[])).into();
        all.iter_mut().for_each(|l| l["import"] = import("reading", 0));
        all.push(list_of_songs("m", "Mix", &["jellyfin:a"]));
        let server = Fake::with(all);
        let edits = Edits::new();
        let mine = lists(&server, &db, &edits);
        assert!(mine.sync(false).await.unwrap().importing);
        assert_eq!(server.asked().len(), 5);

        let look = mine.sync(false).await.unwrap();
        assert!(!look.changed && look.importing);
        assert_eq!(server.asked(), ["GET /api/lists", "GET /api/lists/p", "GET /api/lists/q"]);

        for id in ["p", "q", "r"] {
            server.set(id, "import", import("done", 9));
        }
        server.set("p", "items", list_of_songs("p", "p", &["jellyfin:b"])["items"].clone());
        assert!(mine.sync(false).await.unwrap().changed);
        assert!(!mine.sync(false).await.unwrap().importing);
        server.asked();
        assert!(!mine.sync(false).await.unwrap().changed);
        assert_eq!(server.asked(), ["GET /api/lists"]);

        let conn = db.conn.lock().unwrap();
        let kept: Option<String> = conn
            .query_row("SELECT auralis_import FROM playlists WHERE auralis_id = 'p'", [], |r| r.get(0))
            .unwrap();
        let kept = parsed(kept).unwrap();
        assert_eq!((kept.state.as_str(), kept.done, kept.unmatched.len()), ("done", 9, 1));
    }
}
