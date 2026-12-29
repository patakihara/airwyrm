//! The app around the player of Auralis's queue: where a song plays from, the engine, the page and the sign-in.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{Manager, State};
use tokio::sync::oneshot;

use super::library::{COVER, TRACK, stream_url};
use super::line::{self as file, Entry, Media, Origin, OriginKind, Speed};
use super::lists;
use super::plays::{Play, Told};
use super::queue::{Adopted, CRASHED, Downloaded, Effect, Event, Handed, Noted, Page, Snapshot, Song, Sound, Tap, World};
use super::remote::Sign;
use super::rules::Luck;
use super::shell::{self, Message, Outside, Who};
use super::{Auralis, auralis, media_base};
use crate::android_auto::{resolve_leaf, resolve_playback_context};
use crate::audio::player::QueueMirror;
use crate::audio::worker::{AudioCommand, Place};
use crate::audio::{AudioEvent, PlaybackStateSync, PlayerStateSync};
use crate::db::{Database, models::Track, queries};
use crate::sync::SyncState;

/// The engine answers at once, unless it is gone.
const ENGINE_ANSWERS: Duration = Duration::from_secs(2);
/// How long a song may wait for the audio cache to be told of it.
const CACHE_TAKES: Duration = Duration::from_millis(100);

/// How loudness is evened out, by the settings on the page. Whether it is at all, the engine knows.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loudness {
    /// By the album's loudness, and not each song's.
    album: bool,
    preamp: f32,
    prevent_clipping: bool,
}

impl Default for Loudness {
    fn default() -> Loudness {
        Loudness { album: false, preamp: 0.0, prevent_clipping: true }
    }
}

/// What the database knows of a song's loudness, in decibels and as a part of the loudest there is.
#[derive(Clone, Copy, Default)]
struct Measured {
    track_db: Option<f32>,
    track_peak: Option<f32>,
    album_db: Option<f32>,
    album_peak: Option<f32>,
}

impl Loudness {
    /// The gain for a song, as `resolveTrackReplayGainDb` on the page has it.
    fn gain(&self, of: Measured) -> Option<f32> {
        let (db, peak) = match of.album_db.filter(|_| self.album) {
            Some(db) => (db, of.album_peak.or(of.track_peak)),
            None => (of.track_db?, of.track_peak.or(of.album_peak)),
        };
        let most = peak.filter(|peak| self.prevent_clipping && *peak > 0.0).map(|peak| -20.0 * peak.log10());
        let gain = db + self.preamp;
        Some(most.map_or(gain, |most| gain.min(most)).clamp(-24.0, 6.0))
    }
}

/// A song the audio cache keeps, or is to keep: where it is streamed from, and its id there.
struct Cached {
    url: String,
    id: i64,
}

pub(super) struct Here {
    me: &'static Auralis,
    /// One of the player's own, which waits for no sync or scan that has the app's.
    db: Option<Connection>,
    /// By the path that plays.
    cached: HashMap<String, Cached>,
    /// What the library knows of the song shown last outside the page.
    looks: Option<(Media, Looks)>,
}

/// What a song has for an album and a cover.
#[derive(Clone, Default)]
struct Looks {
    album: Option<String>,
    /// A file on this device.
    file: Option<String>,
    /// An address, or a cover that `cover_path` knows.
    cover: Option<String>,
}

/// A song's file on this device, if there is one.
#[derive(Default)]
struct Found {
    file: Option<String>,
    /// Whether that is the audio cache's.
    in_cache: bool,
    id: Option<i64>,
    measured: Measured,
}

/// Looks for the song `key` in the database, by indexes only.
fn find(db: &Connection, key: &str, is_there: impl Fn(&str) -> bool) -> rusqlite::Result<Found> {
    let mut rows = db.prepare_cached(
        "SELECT t.id, t.local_src, c.file_path, t.replay_gain_track_db, t.replay_gain_track_peak,
                t.replay_gain_album_db, t.replay_gain_album_peak
         FROM tracks t LEFT JOIN audio_cache_entries c ON c.track_id = t.id
         WHERE t.external_id = ?1",
    )?;
    let mut found = Found::default();
    let mut rows = rows.query(params![key])?;
    while let Some(row) = rows.next()? {
        let measured = Measured {
            track_db: row.get(3)?,
            track_peak: row.get(4)?,
            album_db: row.get(5)?,
            album_peak: row.get(6)?,
        };
        let id = Some(row.get(0)?);
        let there = |path: Option<String>| path.filter(|path| is_there(path));
        let cached = there(row.get(2)?);
        // The app notes a file of the cache as the song's own too.
        let own = there(row.get(1)?).filter(|own| Some(own) != cached.as_ref());
        if own.is_some() {
            return Ok(Found { file: own, in_cache: false, id, measured });
        }
        if found.id.is_none() || cached.is_some() {
            found = Found { in_cache: cached.is_some(), file: cached, id, measured };
        }
    }
    if found.id.is_none() {
        let mut cache = db.prepare_cached("SELECT file_path FROM audio_cache_entries WHERE track_id = ?1")?;
        let file: Option<String> = cache.query_row(params![song_id(key)], |row| row.get(0)).optional()?;
        found.file = file.filter(|path| is_there(path));
        found.in_cache = found.file.is_some();
    }
    Ok(found)
}

/// The song that the database has as `what`: its key, or a file of it, whether saved or kept by the audio cache.
fn song_of(db: &Connection, what: &str) -> rusqlite::Result<Option<Song>> {
    let mut row = db.prepare_cached(
        "SELECT t.external_id, t.title, t.artist, t.duration FROM tracks t
         LEFT JOIN audio_cache_entries c ON c.track_id = t.id
         WHERE (t.external_id = ?1 OR t.path = ?1 OR t.local_src = ?1 OR c.file_path = ?1)
             AND t.external_id IS NOT NULL
         ORDER BY t.id LIMIT 1",
    )?;
    let song = row.query_row(params![what], |row| {
        let (title, sub, duration): (Option<String>, _, _) = (row.get(1)?, row.get(2)?, row.get(3)?);
        let media = named(&row.get::<_, String>(0)?);
        Ok(media.map(|media| Song { media, title: title.unwrap_or_default(), sub, duration, art: None }))
    });
    Ok(song.optional()?.flatten())
}

/// A song of Auralis's by chance, none of `but` if there is another: a download, or without any what the audio cache
/// keeps.
fn any_song(db: &Connection, but: &[Media], is_there: impl Fn(&str) -> bool) -> rusqlite::Result<Option<Song>> {
    let mut rows = db.prepare_cached(
        "SELECT t.external_id, coalesce(t.local_src, c.file_path) FROM tracks t
         LEFT JOIN audio_cache_entries c ON c.track_id = t.id
         WHERE t.external_id IS NOT NULL AND coalesce(t.local_src, c.file_path) IS NOT NULL
         ORDER BY t.local_src IS NULL OR t.local_src IS c.file_path, random()",
    )?;
    let mut rows = rows.query([])?;
    let mut heard = None;
    while let Some(row) = rows.next()? {
        let (key, file): (String, String) = (row.get(0)?, row.get(1)?);
        let Some(media) = named(&key).filter(|_| is_there(&file)) else { continue };
        if !but.contains(&media) {
            return song_of(db, &key);
        }
        heard.get_or_insert(key);
    }
    heard.map_or(Ok(None), |key| song_of(db, &key))
}

/// How the library has the song `key` look. One saved on this device comes first.
fn looks_of(db: &Connection, key: &str, is_there: impl Fn(&str) -> bool) -> rusqlite::Result<Option<Looks>> {
    let mut row = db.prepare_cached(
        "SELECT t.album, t.track_cover_path, a.art_path, t.cover_url
         FROM tracks t LEFT JOIN albums a ON a.id = t.album_id
         WHERE t.external_id = ?1 ORDER BY t.local_src IS NULL, t.id LIMIT 1",
    )?;
    let there = |path: Option<String>| path.filter(|path| is_there(path));
    row.query_row(params![key], |row| {
        Ok(Looks { album: row.get(0)?, file: there(row.get(1)?).or(there(row.get(2)?)), cover: row.get(3)? })
    })
    .optional()
}

/// Where on the server a cover of the library's is, as `coverPath` on the page has it.
pub(super) fn cover_path(cover: &str) -> Option<String> {
    let of = cover.strip_prefix(COVER)?;
    Some(if of.starts_with('/') { of.into() } else { format!("/api/media/{of}/art") })
}

/// What Auralis calls the album or playlist of `page`. None when it is not on Auralis, or `songs` are not all of it in
/// its order.
fn whole(db: &Connection, page: &Page, songs: &[Song]) -> rusqlite::Result<Option<Origin>> {
    let (from, order) = match page {
        Page::Album(id) => {
            let tracks = queries::get_tracks_by_album(db, *id)?;
            // The library names an album's cover by the album. An album without a cover has no other name here.
            let covers = tracks.iter().filter_map(|track| track.cover_url.as_deref()?.strip_prefix(COVER));
            let covers: HashSet<&str> = covers.collect();
            let mut covers = covers.into_iter();
            let (Some(media), None) = (covers.next().and_then(named), covers.next()) else { return Ok(None) };
            let title = tracks.first().and_then(|track| track.album.clone());
            let order: Vec<String> =
                tracks.into_iter().map(|track| track.external_id.unwrap_or_default()).collect();
            (Origin { kind: OriginKind::Album, media: Some(media), list: None, title }, order)
        }
        Page::Playlist(id) => {
            let Some((list, title)) = lists::named(db, *id)? else { return Ok(None) };
            let from = Origin { kind: OriginKind::Playlist, media: None, list: Some(list), title: Some(title) };
            (from, lists::order(db, *id)?)
        }
    };
    let shown: Vec<String> = songs.iter().map(|song| song.media.key()).collect();
    Ok((shown == order).then_some(from))
}

/// The album of the library's song `track` as songs of Auralis, which of them that is, and the album. None when there is
/// one that Auralis cannot name.
fn album_with(db: &Connection, track: i64) -> rusqlite::Result<Option<(Vec<Song>, usize, Option<Page>)>> {
    let Some(track) = resolve_leaf(db, &format!("track:{track}"))? else { return Ok(None) };
    let (tracks, from) = resolve_playback_context(db, &track)?;
    let page = track.album_id.map(Page::Album);
    let songs = tracks.into_iter().map(|track| {
        Some(Song {
            media: named(track.external_id.as_deref()?)?,
            title: track.title.unwrap_or_default(),
            sub: track.artist,
            duration: track.duration.map(f64::from),
            art: track.cover_url.as_deref().and_then(cover_path),
        })
    });
    Ok(songs.collect::<Option<Vec<_>>>().map(|songs| (songs, from, page)))
}

/// The song `key` as Auralis names it. A book, an episode, or another server's song is none.
fn named(key: &str) -> Option<Media> {
    let (source, id) = key.split_once(':').filter(|(_, id)| !id.contains('#'))?;
    super::is_song(key).then(|| Media { source: source.into(), id: id.into() })
}

/// The id of a song that is in no library, as `songId` on the page has it. The audio cache keeps songs by their id.
fn song_id(key: &str) -> i64 {
    let hash = key.encode_utf16().fold(5381u32, |hash, unit| hash.wrapping_mul(33).wrapping_add(unit.into()));
    -i64::from(hash % 899_999_999) - 100_000_000
}

/// What the engine is to be told, in order.
fn commands(effect: Effect) -> Vec<AudioCommand> {
    match effect {
        Effect::Play { sound, from, .. } => {
            let mut commands = vec![AudioCommand::Play(sound.path, sound.gain)];
            if from > 0.0 {
                // While a song is being opened, that is where it is to start.
                commands.push(AudioCommand::SeekAbsolute(from));
            }
            commands
        }
        // The engine has the crossfade from the settings.
        Effect::Load(sound) => vec![AudioCommand::Preload(sound.path, sound.gain, 0)],
        Effect::Unload => vec![AudioCommand::ClearPreload],
        Effect::Pause => vec![AudioCommand::Pause],
        Effect::Resume => vec![AudioCommand::Resume],
        Effect::Seek(to) => vec![AudioCommand::SeekAbsolute(to)],
        Effect::Stop => vec![AudioCommand::Stop],
        Effect::Loop(on) => vec![AudioCommand::SetRepeatOne(on)],
        Effect::Speed(speed) => vec![AudioCommand::SetSpeed(speed as f32)],
        Effect::Log(_)
        | Effect::TakeBack(_)
        | Effect::Heard { .. }
        | Effect::Plan(_)
        | Effect::ReadSession { .. }
        | Effect::Wake { .. }
        | Effect::Show(_) => vec![],
    }
}

/// How fast and how loud things play, by the page's settings, and over how many seconds one song fades into the next.
#[derive(Clone, Copy, Debug)]
pub(super) struct Manner {
    spoken: f32,
    music: f32,
    pub(super) crossfade: u32,
    boosts: Boosts,
}

/// How many times as loud as its files each kind plays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Boosts {
    spoken: f32,
    music: f32,
}

impl Default for Boosts {
    fn default() -> Boosts {
        Boosts { spoken: 1.0, music: 1.0 }
    }
}

/// How fast music plays, and what is `spoken` while Auralis has said no speed for it, as an older one never does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Speeds {
    spoken: f32,
    music: f32,
}

impl Default for Speeds {
    fn default() -> Speeds {
        Speeds { spoken: 1.0, music: 1.0 }
    }
}

impl Manner {
    pub(super) fn new(Speeds { spoken, music }: Speeds, boosts: Boosts) -> Manner {
        Manner { spoken, music, crossfade: 0, boosts }
    }

    fn boost(self, is_spoken: bool) -> AudioCommand {
        AudioCommand::SetBoost(if is_spoken { self.boosts.spoken } else { self.boosts.music })
    }

    /// Each book and show has a speed `kept` for it, and their files never fade into each other.
    fn commands(self, is_spoken: bool, kept: Option<f64>) -> [AudioCommand; 2] {
        let spoken = kept.map_or(self.spoken, |speed| speed as f32);
        let (speed, crossfade) = if is_spoken { (spoken, 0) } else { (self.music, self.crossfade) };
        [AudioCommand::SetSpeed(speed), AudioCommand::SetCrossfadeSeconds(crossfade)]
    }
}

/// What the player hears of the engine's word, if anything.
pub(super) fn heard(event: &AudioEvent) -> Option<Event> {
    match event {
        AudioEvent::TrackAdvanced { new_path, .. } => Some(Event::Advanced { path: new_path.clone() }),
        AudioEvent::TrackFinished { .. } => Some(Event::Finished),
        AudioEvent::Error { message } => Some(Event::Failed { message: message.clone() }),
        _ => None,
    }
}

impl Here {
    pub(super) fn new(me: &'static Auralis) -> Here {
        let db = me.db.open_secondary_connection();
        if let Err(e) = &db {
            tracing::error!("[AURALIS] the queue finds no files on this device: {e}");
        }
        Here { me, db: db.ok(), cached: HashMap::new(), looks: None }
    }

    /// `sign` with what the library knows of its song, and a cover that can be loaded without the page.
    fn dressed(&mut self, sign: Sign) -> Sign {
        if self.looks.as_ref().is_none_or(|(media, _)| *media != sign.media) {
            let looks = self.db.as_ref().map(|db| looks_of(db, &sign.media.key(), |path| Path::new(path).exists()));
            let looks = looks.and_then(|looks| looks.inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok()).flatten();
            self.looks = Some((sign.media.clone(), looks.unwrap_or_default()));
        }
        let Looks { album, file, cover } = self.looks.as_ref().map(|(_, looks)| looks.clone()).unwrap_or_default();
        let on_server = |path: String| format!("{}{path}", media_base(&self.me.saved()));
        let file = file.or_else(|| self.me.shelf.cover(self.me, &sign.media));
        let art = file.map(|file| format!("file://{file}")).or_else(|| match (sign.art, cover) {
            (Some(path), _) if path.starts_with('/') => Some(on_server(path)),
            (_, Some(cover)) => cover_path(&cover).map(on_server).or(Some(cover)),
            (art, None) => art,
        });
        Sign { album, art, ..sign }
    }

    fn tell_engine(&self, command: AudioCommand) {
        if let Some(engine) = self.me.engine() {
            let _ = engine.send(command);
        }
    }

    /// Has the audio cache keep a stream that is about to be opened, and notes that a file of it is in use.
    fn use_cache(&mut self, sound: &Sound) {
        let Some(Cached { url, id }) = self.cached.remove(&sound.path) else { return };
        let Some(app) = self.me.app.get().cloned() else { return };
        briefly(move || {
            let (db, sync) = (app.state::<Database>(), app.try_state::<SyncState>());
            if let Some(sync) = sync {
                let _ = tauri::async_runtime::block_on(crate::audio::resolve_audio_path(&url, Some(id), &db, &sync));
            }
        });
    }
}

/// Does `work` beside the player's thread, which waits for it only for a moment: a sync of the library may have the
/// database for long. A song that starts before the cache knows of it is not kept this time.
fn briefly(work: impl FnOnce() + Send + 'static) {
    let (done, is_done) = crossbeam::channel::bounded::<()>(1);
    std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    let _ = is_done.recv_timeout(CACHE_TAKES);
}

impl Luck for Here {
    fn new_id(&mut self) -> String {
        uuid::Uuid::new_v4().to_string()
    }

    fn below(&mut self, n: usize) -> usize {
        (uuid::Uuid::new_v4().as_u128() % n as u128) as usize
    }
}

impl World for Here {
    fn now(&self) -> i64 {
        shell::now()
    }

    fn whole(&mut self, page: &Page, songs: &[Song]) -> Option<Origin> {
        whole(self.db.as_ref()?, page, songs).inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok()?
    }

    fn sound(&mut self, entry: &Entry) -> Option<Sound> {
        let key = entry.item.named.media.key();
        let found = self.db.as_ref().map(|db| find(db, &key, |path| Path::new(path).exists()));
        let found = found.and_then(|found| found.inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok()).unwrap_or_default();
        let gain = self.me.loudness.lock().unwrap().gain(found.measured);
        let url = stream_url(&format!("{TRACK}{key}"));
        let id = found.id.unwrap_or_else(|| song_id(&key));
        let streamed = found.file.is_none();
        let path = found.file.or_else(|| url.clone())?;
        if let Some(url) = url.filter(|_| streamed || found.in_cache) {
            self.cached.insert(path.clone(), Cached { url, id });
        }
        Some(Sound { path, gain, streamed, part: None })
    }

    fn any_song(&mut self, but: &[Media]) -> Option<Song> {
        let db = self.db.as_ref().filter(|_| self.me.saved().autoplays())?;
        let song = any_song(db, but, |path| Path::new(path).exists());
        song.inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok()?
    }

    fn address(&mut self, media: &Media, track: &file::Track) -> Option<String> {
        // The engine plays files, and no list of pieces.
        let is_file = !track.mime.to_ascii_lowercase().contains("mpegurl") && track.url.starts_with('/');
        let base = media_base(&self.me.saved());
        // As `belongs_to` reads it.
        is_file.then(|| format!("{base}{}?item={}&at={}", track.url, media.key(), track.offset))
    }

    fn file(&mut self, media: &Media, track: &file::Track) -> Option<String> {
        self.me.shelf.file(self.me, media, track)
    }

    fn downloaded(&mut self, media: &Media) -> Option<Downloaded> {
        self.me.shelf.downloaded(self.me, media)
    }

    fn notes(&mut self, media: &Media, what: Noted) {
        self.me.shelf.notes(self.me, media, what);
    }
}

impl Auralis {
    /// Tells the engine how loud what plays now is to be.
    fn say_boost(&self) {
        let Some(engine) = self.engine() else { return };
        // Held until it is sent: of two who say it at once, the later one has what holds by then.
        let manner = self.manner.lock().unwrap();
        let is_spoken = if super::queue_plays() { &self.plays_spoken } else { &self.page_spoken };
        let _ = engine.send(manner.boost(is_spoken.load(Relaxed)));
    }
}

impl Outside for Here {
    fn who(&self) -> Who {
        let saved = self.me.saved();
        Who { queue: saved.has_queue(), owns: saved.owns_queue(), person: saved.person }
    }

    fn person_is(&self, person: String) {
        self.me.update(|s| s.person = Some(person));
    }

    fn plays_here(&self, here: bool) {
        *self.me.queue_plays.write().unwrap() = here;
        if !here && self.me.plays_spoken.swap(false, Relaxed) {
            // How fast it plays from here on, the page says.
            let [_, crossfade] = self.me.manner.lock().unwrap().commands(false, None);
            self.tell_engine(crossfade);
        }
        self.me.say_boost();
    }

    fn engine(&mut self, effect: Effect) {
        if let Effect::Play { sound, .. } | Effect::Load(sound) = &effect {
            self.use_cache(sound);
        }
        let Some(engine) = self.me.engine() else { return };
        let plays = matches!(effect, Effect::Play { .. } | Effect::Resume);
        if let Effect::Play { sound, speed, .. } = &effect {
            let is_spoken = sound.part.is_some();
            if self.me.plays_spoken.swap(is_spoken, Relaxed) || is_spoken {
                self.me.manner.lock().unwrap().commands(is_spoken, *speed).into_iter().for_each(|command| self.tell_engine(command));
            }
            // Said each time, as nobody else says it where a car started the app without its page.
            self.me.say_boost();
        }
        for command in commands(effect) {
            if let Err(e) = engine.send(command) {
                tracing::error!("[AURALIS] the engine is gone: {e}");
                if plays {
                    return super::engine_crashed(format!("{CRASHED}. Start the app again"));
                }
            }
        }
    }

    fn settle(&mut self) -> bool {
        let (say, settled) = crossbeam::channel::bounded(1);
        let sent = self.me.engine().is_some_and(|engine| engine.send(AudioCommand::Settle(say)).is_ok());
        sent && settled.recv_timeout(ENGINE_ANSWERS).unwrap_or(false)
    }

    fn song_at(&mut self, path: &str) -> Option<Song> {
        let url = self.me.tracker.lock().unwrap().saved_files.get(path).cloned();
        let key = self.me.belongs_to(url.as_deref().unwrap_or(path)).map(|(item, _)| item);
        let song = self.db.as_ref().and_then(|db| {
            let song = song_of(db, key.as_deref().unwrap_or(path));
            song.inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok().flatten()
        });
        song.or_else(|| {
            let media = named(&key?)?;
            Some(Song { media, title: String::new(), sub: None, duration: None, art: None })
        })
    }

    fn show(&self, shown: Option<Box<Snapshot>>) {
        self.me.emit("auralis-queue", shown);
    }

    fn sign(&mut self, sign: Option<Sign>) {
        let sign = sign.map(|sign| self.dressed(sign));
        if !self.me.desk.elsewhere.load(Relaxed) {
            tell(sign.map_or_else(|| json!({ "type": "hide" }), |sign| json!({ "type": "show", "sign": sign })));
        }
    }

    fn album_with(&mut self, track: i64) -> Option<(Vec<Song>, usize, Option<Page>)> {
        album_with(self.db.as_ref()?, track).inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok()?
    }

    fn play_as_own(&self, track: i64) {
        tell(json!({ "type": "playTrack", "id": format!("track:{track}") }));
    }

    fn reached(&self) {
        let _ = self.me.plays.send(Told::Retry);
    }

    fn took_back(&self) {
        self.me.emit("auralis-queue-taken", ());
    }

    fn broke(&self) {
        self.me.emit("auralis-queue-broke", ());
    }

    fn give_up(&self, tap: Tap) -> Option<i64> {
        if self.me.app.get().is_some() {
            self.me.emit("auralis-queue-gives-up", tap);
            return None;
        }
        // A car's, without the page: Audion's queue has the song if this phone does.
        let Tap::PlayList { songs, from, .. } = tap else { return None };
        let found = tracks_of(self.db.as_ref()?, &[songs.get(from)?.media.key()]);
        found.inspect_err(|e| tracing::warn!("[AURALIS] {e}")).ok()?.first().map(|track| track.id)
    }

    fn heard(&self, play: Play, over: bool) {
        let _ = self.me.plays.send(if over { Told::Over(play) } else { Told::Playing(play) });
    }
}

/// Has Android show something, or play a song the old way. Elsewhere the page does all that.
pub(super) fn tell(what: Value) {
    #[cfg(target_os = "android")]
    super::android::tell(&what.to_string());
    #[cfg(not(target_os = "android"))]
    let _ = what;
}

// ── What the page asks ──────────────────────────────────────────────────────

/// Passes on what a person does. What comes of it is told with the event `auralis-queue`.
#[tauri::command]
pub fn auralis_queue(tap: Tap) -> Result<(), String> {
    auralis()?.tell_queue(Message::Tap(tap));
    Ok(())
}

/// What there is to show now.
#[tauri::command]
pub async fn auralis_queue_now() -> Result<Option<Snapshot>, String> {
    let (reply, now) = oneshot::channel();
    auralis()?.tell_queue(Message::Now(reply));
    now.await.map_err(|_| "The queue is not ready".into())
}

/// Has Auralis's queue fall silent, for Audion's own to play something else until the next tap. With `clear`, no music
/// that was still to come is kept.
#[tauri::command]
pub async fn auralis_queue_aside(clear: bool) -> Result<(), String> {
    let (done, silent) = oneshot::channel();
    auralis()?.tell_queue(Message::SetAside { clear, done });
    silent.await.map_err(|_| "The queue is not ready".into())
}

/// Begins to hand what plays over to Audion's queue, and gives what that goes on from. None when it has it already.
#[tauri::command]
pub async fn auralis_queue_hand_over() -> Result<Option<Box<Handed>>, String> {
    let (reply, handed) = oneshot::channel();
    auralis()?.tell_queue(Message::HandOver(reply));
    handed.await.map_err(|_| "The queue is not ready".into())
}

/// Gives the engine to Audion's queue, which is ready to go on, and says what it has. None when that came too late.
#[tauri::command]
pub async fn auralis_queue_handed_over(tells: bool) -> Result<Option<Adopted>, String> {
    let (reply, adopted) = oneshot::channel();
    auralis()?.tell_queue(Message::HandedOver { tells, reply });
    adopted.await.map_err(|_| "The queue is not ready".into())
}

#[tauri::command]
pub fn auralis_queue_loudness(loudness: Loudness) -> Result<(), String> {
    *auralis()?.loudness.lock().unwrap() = loudness;
    Ok(())
}

/// How fast music plays, and what is spoken while Auralis has said no speed for it.
#[tauri::command]
pub fn auralis_queue_speeds(spoken: f32, music: f32) -> Result<(), String> {
    let me = auralis()?;
    {
        let mut manner = me.manner.lock().unwrap();
        *manner = Manner { spoken, music, ..*manner };
    }
    let speeds = Speeds { spoken, music };
    if me.saved().speeds != speeds {
        me.update(|s| s.speeds = speeds);
    }
    Ok(())
}

/// How many times as loud as their files books and podcasts play from now on, and music.
#[tauri::command]
pub fn auralis_queue_boosts(spoken: f32, music: f32) -> Result<(), String> {
    let me = auralis()?;
    let boosts = Boosts { spoken, music };
    me.manner.lock().unwrap().boosts = boosts;
    if me.saved().boosts != boosts {
        me.update(|s| s.boosts = boosts);
    }
    me.say_boost();
    Ok(())
}

/// Whether what the page shows as playing is a book or an episode, for the boost while Audion's own queue plays.
#[tauri::command]
pub fn auralis_page_plays(spoken: bool) -> Result<(), String> {
    let me = auralis()?;
    if me.page_spoken.swap(spoken, Relaxed) != spoken {
        me.say_boost();
    }
    Ok(())
}

/// How fast a book or a show plays from now on, on every device.
#[tauri::command]
pub fn auralis_speed(speed: Speed) -> Result<(), String> {
    auralis()?.tell_queue(Message::PlayAt(speed));
    Ok(())
}

/// What Audion's own queue plays already as the page starts, or has paused: a car may have started it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnPlays {
    #[serde(flatten)]
    queue: QueueMirror,
    /// The library's of them.
    tracks: Vec<Track>,
    position: f64,
    playing: bool,
}

/// None when it has nothing, or not the engine.
#[tauri::command]
pub async fn auralis_own_plays(app: tauri::AppHandle) -> Result<Option<OwnPlays>, String> {
    if super::queue_plays() {
        return Ok(None);
    }
    let read = tauri::async_runtime::spawn_blocking(move || {
        let Some(Place { position, playing }) = app.state::<PlaybackStateSync>().place()? else { return Ok(None) };
        let queue = app.state::<PlayerStateSync>().mirror()?;
        let db = app.state::<Database>();
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        let tracks: rusqlite::Result<Vec<_>> = queue.ids.iter().map(|id| queries::get_track_by_id(&conn, *id)).collect();
        let tracks = tracks.map_err(|e| e.to_string())?.into_iter().flatten().collect();
        Ok(Some(OwnPlays { queue, tracks, position, playing }))
    });
    read.await.map_err(|e| e.to_string())?
}

/// The library's tracks for the refs `keys`, those it has.
#[tauri::command]
pub async fn auralis_queue_tracks(keys: Vec<String>, db: State<'_, Database>) -> Result<Vec<Track>, String> {
    let db = db.inner().clone();
    let read = tauri::async_runtime::spawn_blocking(move || {
        let conn = db.conn.lock().map_err(|e| e.to_string())?;
        tracks_of(&conn, &keys).map_err(|e| e.to_string())
    });
    read.await.map_err(|e| e.to_string())?
}

fn tracks_of(conn: &Connection, keys: &[String]) -> rusqlite::Result<Vec<Track>> {
    // One saved on this device comes first.
    let mut ids =
        conn.prepare_cached("SELECT id FROM tracks WHERE external_id = ?1 ORDER BY local_src IS NULL, id LIMIT 1")?;
    let mut tracks = Vec::new();
    for key in keys {
        let id: Option<i64> = ids.query_row(params![key], |row| row.get(0)).optional()?;
        if let Some(id) = id {
            tracks.extend(queries::get_track_by_id(conn, id)?);
        }
    }
    Ok(tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::schema::init_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO tracks (id, path, title, content_hash, external_id, local_src, replay_gain_track_db) VALUES
               (1, 'auralis://jellyfin:a', 'a', '1', 'jellyfin:a', NULL, NULL),
               (2, '/music/b.flac', 'b', '2', 'jellyfin:b', '/music/b.flac', -4.5),
               (3, 'auralis://jellyfin:c', 'c', '3', 'jellyfin:c', '/cache/3.audio', NULL),
               (4, 'auralis://jellyfin:b', 'b', '4', 'jellyfin:b', NULL, NULL);
             INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at) VALUES
               (3, '/cache/3.audio', 1, 1, 1);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn a_song_plays_from_its_download_then_the_cache_and_else_from_the_server() {
        let conn = database();
        let of = |key: &str| find(&conn, key, |_| true).unwrap();
        assert_eq!((of("jellyfin:a").file, of("jellyfin:a").id), (None, Some(1)));
        let saved = of("jellyfin:b");
        assert_eq!((saved.file.as_deref(), saved.in_cache, saved.id), (Some("/music/b.flac"), false, Some(2)));
        assert_eq!(saved.measured.track_db, Some(-4.5));
        let cached = of("jellyfin:c");
        assert_eq!((cached.file.as_deref(), cached.in_cache, cached.id), (Some("/cache/3.audio"), true, Some(3)));
        // A file that was deleted is as good as none.
        let gone = find(&conn, "jellyfin:b", |_| false).unwrap();
        assert_eq!((gone.file, gone.id), (None, Some(2)));
    }

    #[test]
    fn a_song_by_chance_is_a_download_then_one_the_cache_keeps_and_not_one_just_heard() {
        let conn = database();
        conn.execute_batch(
            "INSERT INTO tracks (id, path, title, content_hash, external_id, local_src) VALUES
               (5, '/music/own.mp3', 'own', '5', NULL, '/music/own.mp3'),
               (6, '/music/book.mp3', 'book', '6', 'abs:book', '/music/book.mp3'),
               (7, '/music/d.flac', 'd', '7', 'jellyfin:d', '/music/d.flac');",
        )
        .unwrap();
        let media = |key: &str| named(key).unwrap();
        let by_chance = |but: &[&str], gone: &str| {
            let but: Vec<Media> = but.iter().map(|key| media(key)).collect();
            any_song(&conn, &but, |path| !gone.contains(path)).unwrap().map(|song| song.media.key())
        };
        let mut met: Vec<_> = (0..60).filter_map(|_| by_chance(&[], "")).collect();
        met.sort();
        met.dedup();
        assert_eq!(met, ["jellyfin:b", "jellyfin:d"]);
        assert_eq!(by_chance(&["jellyfin:b"], "").as_deref(), Some("jellyfin:d"));
        assert_eq!(by_chance(&["jellyfin:b", "jellyfin:d"], "").as_deref(), Some("jellyfin:c"));
        // With no other, one of those heard. A file that was deleted is as good as none.
        assert_eq!(by_chance(&["jellyfin:b", "jellyfin:c"], "/music/d.flac").as_deref(), Some("jellyfin:b"));
        assert_eq!(by_chance(&[], "/music/b.flac /music/d.flac").as_deref(), Some("jellyfin:c"));
        assert_eq!(by_chance(&[], "/music/b.flac /music/d.flac /cache/3.audio"), None);
    }

    #[test]
    fn a_song_of_no_library_is_in_the_cache_by_the_page_s_id_for_it() {
        // As `songId` in `provider.ts` has it.
        assert_eq!(song_id("ytmusic:abc"), -468828695);
        let conn = database();
        assert!(find(&conn, "ytmusic:abc", |_| true).unwrap().file.is_none());
        conn.execute(
            "INSERT INTO audio_cache_entries (track_id, file_path, size_bytes, last_accessed, created_at)
             VALUES (?1, '/cache/abc.audio', 1, 1, 1)",
            params![song_id("ytmusic:abc")],
        )
        .unwrap();
        let found = find(&conn, "ytmusic:abc", |_| true).unwrap();
        assert_eq!((found.file.as_deref(), found.in_cache), (Some("/cache/abc.audio"), true));
    }

    #[test]
    fn a_file_is_known_by_its_song_whether_saved_or_kept_and_the_phone_s_own_is_not() {
        let conn = database();
        conn.execute_batch(
            "INSERT INTO tracks (id, path, title, content_hash, external_id) VALUES
               (5, '/music/own.mp3', 'own', '5', NULL), (6, 'subsonic://1', 'other', '6', 'tr-1'),
               (7, '/music/book.mp3', 'book', '7', 'abs:book');",
        )
        .unwrap();
        let of = |what: &str| song_of(&conn, what).unwrap().map(|song| song.media.key());
        assert_eq!(of("jellyfin:b").as_deref(), Some("jellyfin:b"));
        assert_eq!(of("/music/b.flac").as_deref(), Some("jellyfin:b"));
        assert_eq!(of("/cache/3.audio").as_deref(), Some("jellyfin:c"));
        for unknown in ["/music/own.mp3", "subsonic://1", "/music/book.mp3", "/nowhere"] {
            assert_eq!(of(unknown), None);
        }
    }

    #[test]
    fn the_album_and_the_cover_shown_outside_the_page_are_the_library_s() {
        let conn = database();
        conn.execute_batch(
            "INSERT INTO albums (id, name, artist, art_path) VALUES (1, 'One', 'Her', '/covers/1.jpg');
             UPDATE tracks SET album = 'One', album_id = 1, cover_url = 'auralis-cover://jellyfin:one' WHERE id IN (1, 3);
             UPDATE tracks SET track_cover_path = '/covers/c.jpg' WHERE id = 3;",
        )
        .unwrap();
        let of = |key: &str| looks_of(&conn, key, |_| true).unwrap().map(|looks| (looks.album, looks.file));
        let looks = |file: &str| Some((Some("One".to_string()), Some(file.to_string())));
        assert_eq!(of("jellyfin:a"), looks("/covers/1.jpg"));
        assert_eq!(of("jellyfin:c"), looks("/covers/c.jpg"));
        assert_eq!(of("ytmusic:abc"), None);
        let gone = looks_of(&conn, "jellyfin:a", |_| false).unwrap().unwrap();
        assert_eq!(gone.file, None);
        assert_eq!(cover_path(&gone.cover.unwrap()).as_deref(), Some("/api/media/jellyfin:one/art"));
        assert_eq!(cover_path("auralis-cover:///api/x/art").as_deref(), Some("/api/x/art"));
        assert_eq!(cover_path("https://elsewhere/art"), None);
    }

    #[test]
    fn a_song_tapped_in_a_car_comes_with_its_album_when_auralis_can_name_all_of_it() {
        let conn = database();
        conn.execute_batch(
            "INSERT INTO albums (id, name) VALUES (1, 'One'), (2, 'Two');
             UPDATE tracks SET album_id = 1, track_number = id WHERE id IN (1, 3);
             INSERT INTO tracks (id, path, title, content_hash, external_id, album_id) VALUES
               (5, '/music/own.mp3', 'own', '5', NULL, 2), (6, 'auralis://jellyfin:d', 'd', '6', 'jellyfin:d', 2);",
        )
        .unwrap();
        let of = |track: i64| {
            let (songs, from, page) = album_with(&conn, track).unwrap()?;
            Some((songs.iter().map(|song| song.title.clone()).collect::<Vec<_>>().join(" "), from, page))
        };
        assert_eq!(of(3), Some(("a c".into(), 1, Some(Page::Album(1)))));
        // A song of no album comes alone.
        assert_eq!(of(2), Some(("b".into(), 0, None)));
        assert_eq!((of(5), of(6), of(99)), (None, None, None));
    }

    /// Songs as the page has them, by their keys.
    fn shown(keys: &str) -> Vec<Song> {
        let song = |key| Song { media: named(key).unwrap(), title: key.into(), sub: None, duration: None, art: None };
        keys.split(' ').map(song).collect()
    }

    #[test]
    fn an_album_is_named_by_its_cover_when_all_of_it_is_shown_in_its_order() {
        let conn = database();
        conn.execute_batch(
            "INSERT INTO albums (id, name) VALUES (1, 'One');
             UPDATE tracks SET album = 'One', album_id = 1, track_number = id, cover_url = 'auralis-cover://jellyfin:one'
               WHERE id IN (1, 3);",
        )
        .unwrap();
        let of = |keys: &str| whole(&conn, &Page::Album(1), &shown(keys)).unwrap();
        let one = Origin { kind: OriginKind::Album, media: named("jellyfin:one"), list: None, title: Some("One".into()) };
        assert_eq!(of("jellyfin:a jellyfin:c"), Some(one));
        // Sorted another way, filtered, or with a song of another.
        for other in ["jellyfin:c jellyfin:a", "jellyfin:a", "jellyfin:a jellyfin:c jellyfin:b"] {
            assert_eq!(of(other), None, "{other}");
        }
        assert_eq!(whole(&conn, &Page::Album(2), &shown("jellyfin:a")).unwrap(), None);
        for cover in ["NULL", "'https://elsewhere/art'", "'auralis-cover:///api/x/art'", "'auralis-cover://jellyfin:two'"] {
            conn.execute_batch(&format!("UPDATE tracks SET cover_url = {cover} WHERE id = 3")).unwrap();
            // A song without one of Auralis's says nothing of the album. Two albums' covers do not say which it is.
            let is_named = !cover.contains("auralis-cover");
            assert_eq!(of("jellyfin:a jellyfin:c").is_some(), is_named, "{cover}");
        }
        conn.execute_batch("UPDATE tracks SET cover_url = NULL").unwrap();
        assert_eq!(of("jellyfin:a jellyfin:c"), None);
    }

    #[test]
    fn a_playlist_is_named_by_its_list_on_auralis_when_all_of_it_is_shown_in_its_order() {
        let conn = database();
        conn.execute_batch(
            "INSERT INTO playlists (id, name, auralis_id) VALUES (1, 'Mine', 'list-1'), (2, 'The phone’s', NULL);
             INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES
               (1, 3, 0), (1, 1, 1), (2, 3, 0), (2, 1, 1);",
        )
        .unwrap();
        let of = |id: i64, keys: &str| whole(&conn, &Page::Playlist(id), &shown(keys)).unwrap();
        let mine = Origin {
            kind: OriginKind::Playlist,
            media: None,
            list: Some("list-1".into()),
            title: Some("Mine".into()),
        };
        assert_eq!(of(1, "jellyfin:c jellyfin:a"), Some(mine));
        assert_eq!(of(1, "jellyfin:a jellyfin:c"), None);
        assert_eq!(of(2, "jellyfin:c jellyfin:a"), None);
        assert_eq!(of(3, "jellyfin:c jellyfin:a"), None);
    }

    #[test]
    fn the_library_s_tracks_come_in_the_order_asked_and_without_those_it_lacks() {
        let conn = database();
        let keys = ["jellyfin:c", "ytmusic:abc", "jellyfin:b"].map(String::from);
        let ids: Vec<i64> = tracks_of(&conn, &keys).unwrap().iter().map(|track| track.id).collect();
        assert_eq!(ids, [3, 2]);
    }

    #[test]
    fn loudness_is_evened_out_as_the_page_does_it() {
        let song = Measured { track_db: Some(3.0), track_peak: Some(0.5), album_db: Some(-2.0), album_peak: Some(1.0) };
        let plain = Loudness::default();
        assert_eq!(plain.gain(Measured::default()), None);
        assert_eq!(plain.gain(song), Some(3.0));
        assert_eq!(Loudness { album: true, ..plain }.gain(song), Some(-2.0));
        // A peak close to the loudest there is leaves less than a decibel.
        let louder = Loudness { preamp: 5.0, ..plain };
        assert!((louder.gain(Measured { track_peak: Some(0.9), ..song }).unwrap() - 0.915).abs() < 0.01);
        assert_eq!(Loudness { prevent_clipping: false, ..louder }.gain(song), Some(6.0));
    }

    #[test]
    fn a_song_is_noted_for_the_cache_before_it_starts_but_does_not_wait_for_a_database_in_use() {
        let database = std::sync::Arc::new(std::sync::Mutex::new(0));
        let note = || {
            let database = database.clone();
            briefly(move || *database.lock().unwrap() += 1);
        };
        note();
        assert_eq!(*database.lock().unwrap(), 1);
        let in_use = database.lock().unwrap();
        // This returns at all.
        note();
        assert_eq!(*in_use, 1);
    }

    #[test]
    fn the_engine_is_told_each_thing_in_its_own_words() {
        let told = |effect: Effect| -> Vec<String> {
            let name = |command| match command {
                AudioCommand::Play(path, gain) => format!("play {path} {gain:?}"),
                AudioCommand::Preload(path, gain, _) => format!("preload {path} {gain:?}"),
                AudioCommand::ClearPreload => "clear preload".into(),
                AudioCommand::Pause => "pause".into(),
                AudioCommand::Resume => "resume".into(),
                AudioCommand::Stop => "stop".into(),
                AudioCommand::SeekAbsolute(to) => format!("seek {to}"),
                AudioCommand::SetRepeatOne(on) => format!("repeat one {on}"),
                AudioCommand::SetSpeed(speed) => format!("speed {speed}"),
                _ => "something else".into(),
            };
            commands(effect).into_iter().map(name).collect()
        };
        let sound = || Sound { path: "/a".into(), gain: Some(-2.0), streamed: false, part: None };
        assert_eq!(told(Effect::Play { sound: sound(), from: 0.0, speed: None }), ["play /a Some(-2.0)"]);
        assert_eq!(told(Effect::Play { sound: sound(), from: 8.5, speed: None }), ["play /a Some(-2.0)", "seek 8.5"]);
        assert_eq!(told(Effect::Load(sound())), ["preload /a Some(-2.0)"]);
        assert_eq!(told(Effect::Unload), ["clear preload"]);
        assert_eq!(told(Effect::Pause), ["pause"]);
        assert_eq!(told(Effect::Resume), ["resume"]);
        assert_eq!(told(Effect::Seek(3.0)), ["seek 3"]);
        assert_eq!(told(Effect::Stop), ["stop"]);
        assert_eq!(told(Effect::Loop(true)), ["repeat one true"]);
        assert_eq!(told(Effect::Speed(1.5)), ["speed 1.5"]);
        assert_eq!(told(Effect::Show(None)), [""; 0]);
    }

    #[test]
    fn a_book_has_a_speed_of_its_own_and_never_fades() {
        let manner = Manner { spoken: 1.25, music: 1.0, crossfade: 6, boosts: Boosts::default() };
        assert!(matches!(
            manner.commands(true, Some(1.5)),
            [AudioCommand::SetSpeed(1.5), AudioCommand::SetCrossfadeSeconds(0)]
        ));
        assert!(matches!(manner.commands(true, None), [AudioCommand::SetSpeed(1.25), _]));
        assert!(matches!(
            manner.commands(false, None),
            [AudioCommand::SetSpeed(1.0), AudioCommand::SetCrossfadeSeconds(6)]
        ));
    }
}
