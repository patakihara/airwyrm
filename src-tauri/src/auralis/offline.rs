//! Books, episodes and songs that a person has this device keep, to play with no connection.
//!
//! One task fetches them, one file after another. Each goes on where it broke off, also after the app was closed, as
//! long as the server still has the same file. What is kept of a book or an episode is all it takes to play it: its
//! files as they are, its chapters, its cover, what to pass over, and where the person is in it. A song goes to the
//! folder downloads always went to, with its tags, and the library knows it from then on, so nothing of it stays here.
//!
//! What the spoken queue plays next is kept without being asked for, and what was heard goes again (`ahead.rs`).
//!
//! Each person has a list of their own, which stays when they sign out. Who is signed in sees and plays only theirs.

pub(super) mod ahead;

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

use futures::StreamExt;
use reqwest::{Method, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::Notify;

use super::files::{file_of, read_kept, write_private};
use super::line::{Media, Position, Skip, Track, Whole};
use super::queue::{Downloaded, Noted};
use super::{AURALIS, Auralis, auralis, car, is_page, media_base, outside, shell};
use crate::commands::metadata::{DownloadAudioInput, tag_audio};
use crate::scanner::walker::UNFINISHED;

/// How long the server's length of a file may differ from that of the one kept, in seconds.
const LENGTH: f64 = 2.0;
/// Left this close to its end, it is over, and starts anew.
const OVER: f64 = 5.0;
/// The wait after a failure, which doubles with each.
const FIRST_REST: Duration = Duration::from_secs(10);
const LONGEST_REST: Duration = Duration::from_secs(10 * 60);
/// As long as the server may have one rest.
const LONGEST_ASKED: Duration = Duration::from_secs(60 * 60);
/// How much longer than all others one rests that the server did not answer to, so that another has its turn first.
const TURN: Duration = Duration::from_secs(1);
/// How often one is tried while the server is there and only this fails.
const MOST_TRIES: u32 = 8;
/// Two places further apart than this are two, in milliseconds.
const APART: u64 = 60_000;
/// By so much the server may date what it was told from here later than it was.
const DATED_LATER: i64 = 30_000;
/// How long to wait for where the person got to elsewhere, with what was heard here still to be told.
const PLACE_TAKES: Duration = Duration::from_secs(5);
const TELL_EVERY: Duration = Duration::from_millis(500);
/// How long after an episode was fetched the server is asked for the adverts in it, and then again.
const ADVERTS_WAITS: [Duration; 3] = [Duration::ZERO, Duration::from_secs(15), Duration::from_secs(30)];
/// How often what is kept is compared with what the server has.
const REFRESH_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// Whether what is fetched may cost by its size, as over a phone's own network. Android says so, which it may do before
/// anything here has started, and until it has, it may.
static METERED: AtomicBool = AtomicBool::new(cfg!(target_os = "android"));

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Step {
    Waiting,
    Done,
    Failed,
}

/// A song's place in the library, and the tags its file gets.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tagged {
    /// Its id in the library.
    track: i64,
    /// The file it is to be, whose ending is set right by what it turns out to be.
    path: String,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    number: Option<i32>,
    disc: Option<i32>,
    /// `auralis-cover://...`, or an address.
    cover: Option<String>,
}

/// What a person asks to have kept.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    #[serde(rename = "ref")]
    media: Media,
    title: String,
    sub: Option<String>,
    art: Option<String>,
    /// `book` or `episode`.
    kind: Option<String>,
    /// Only of a song.
    song: Option<Tagged>,
}

/// Something heard here while nobody could say whether the person got on in it elsewhere.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Apart {
    /// Where they were before, as far as was known here.
    was: Position,
    here: Position,
    /// Whether the server was asked for the other place and did not answer.
    #[serde(default)]
    missed: bool,
}

/// The place that did not count, as the person was at another later.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Also {
    ms: u64,
    /// Whether it was this device where they were there.
    here: bool,
}

impl Apart {
    /// Whether anything heard here since is about to be told. Until then the server still knows of any other place.
    fn is_heard(&self) -> bool {
        self.here.taken_at > self.was.taken_at
    }

    /// The place to offer, now that the server has the person at `theirs`.
    fn other(&self, theirs: Position) -> Option<Also> {
        let Apart { was, here, .. } = self;
        let is_moved = theirs.taken_at > was.taken_at + DATED_LATER && theirs.ms.abs_diff(was.ms) > APART;
        // At its start, it is finished or as good as new, and there is no place to go to.
        let are_places = self.is_heard() && here.ms.min(theirs.ms) >= APART;
        if !is_moved || !are_places || theirs.ms.abs_diff(here.ms) <= APART {
            return None;
        }
        let is_here_last = here.taken_at >= theirs.taken_at;
        Some(if is_here_last { Also { ms: theirs.ms, here: false } } else { Also { ms: here.ms, here: true } })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Item {
    #[serde(rename = "ref")]
    media: Media,
    title: String,
    sub: Option<String>,
    art: Option<String>,
    /// Its folder's name, which stays when the server renames it.
    folder: String,
    added_at: i64,
    step: Step,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    whole: Option<Whole>,
    #[serde(default)]
    skips: Vec<Skip>,
    #[serde(default)]
    place: Option<Position>,
    #[serde(default)]
    apart: Option<Apart>,
    #[serde(default)]
    also: Option<Also>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    files: Vec<Part>,
    #[serde(default)]
    has_cover: bool,
    #[serde(default)]
    song: Option<Tagged>,
    /// Whether nobody asked for it: the queue was to play it.
    #[serde(default)]
    auto: bool,
    /// When the person finished it, until they are in it again.
    #[serde(default)]
    finished_at: Option<i64>,
    /// Since when the queue no longer comes to it, of one nobody asked for.
    #[serde(default)]
    left_at: Option<i64>,
}

/// A file of an item, or what there is of it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Part {
    /// Its name in the folder, once all of it is there.
    name: Option<String>,
    size: Option<u64>,
    /// What the server calls this very version of it.
    version: Option<String>,
    kind: Option<String>,
}

#[derive(Default)]
struct List {
    items: Vec<Item>,
    /// What was kept of items that this version cannot read. It stays as it was, for one that can.
    odd: Vec<Value>,
    /// Whether nothing is to be fetched now.
    held: bool,
    /// Whether that is done over a metered network too.
    any_network: bool,
    /// Whether what the queue plays next waits to be asked for.
    no_ahead: bool,
    /// Whether what was heard stays.
    keeps_heard: bool,
    /// What the spoken queue plays now and next, as far as the server last said.
    ahead: Vec<Media>,
    /// Those of them that the person took off this device.
    spurned: Vec<Media>,
    person: Option<String>,
    /// What is being fetched, and how many bytes there are of its current file.
    loading: Option<(Media, u64)>,
    /// How often each failed, by its folder, and until when it rests.
    rests: HashMap<String, (u32, Instant)>,
    /// Until when the server had each rest. By the clock, as `Instant` stands still while a phone sleeps.
    asked: HashMap<String, SystemTime>,
    /// How many bytes the best try got of each file, by its item's folder and its number.
    best: HashMap<(String, usize), u64>,
}

/// What the page shows of an item.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    #[serde(rename = "ref")]
    pub(super) media: Media,
    pub(super) title: String,
    pub(super) sub: Option<String>,
    pub(super) art: Option<String>,
    is_song: bool,
    kind: Option<String>,
    /// The file of its cover.
    pub(super) cover: Option<String>,
    /// How much of it was heard, from 0 to 1.
    pub(super) heard: Option<f64>,
    also: Option<Also>,
    /// `waiting`, `loading`, `done` or `failed`.
    pub(super) state: &'static str,
    /// From 0 to 1.
    progress: f64,
    /// On this device by now.
    bytes: u64,
    error: Option<String>,
    added_at: i64,
}

/// What came of a song, whose file the library has from then on.
#[derive(Clone, Serialize)]
struct SongDone {
    track: i64,
    path: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    items: Vec<Shown>,
    held: bool,
    any_network: bool,
    /// Whether nothing is fetched before there is another network than now.
    waits_for_wifi: bool,
    /// Whether what the queue plays next is fetched by itself.
    ahead: bool,
    /// Whether what was heard goes a day later.
    lets_go: bool,
}

/// Why an item is left.
enum Stop {
    /// Nobody wants it now: it was removed, all is held, or the person signed out.
    Dropped,
    /// The server is not there.
    Away,
    /// The connection was cut in the middle of the file, of which it `gained` some or nothing.
    Broke { gained: bool },
    /// The server says when to ask again.
    Rests(Duration),
    /// There is no room on this device.
    Full,
    /// It may work another time.
    Later(String),
    Never(String),
}

pub(super) struct Shelf {
    dir: PathBuf,
    list: Mutex<List>,
    wake: Notify,
    online: Notify,
    /// The queue may have another thing next, or what goes may be due.
    turns: Notify,
    /// What was in the spoken queue when the server was last heard of it.
    queued: Mutex<Vec<String>>,
    told: Mutex<Option<Instant>>,
    /// What Android was last told.
    said: Mutex<Value>,
}

/// Where a song's file is made, in the folder it goes to.
fn copy_of(item: &Item, song: &Tagged) -> PathBuf {
    let path = Path::new(&song.path);
    let end = path.extension().and_then(|end| end.to_str()).unwrap_or("m4a");
    path.with_file_name(format!("{}{UNFINISHED}.{end}", item.folder))
}

fn part_name(n: usize) -> String {
    format!("{n}.part")
}

/// The ending of a file of this kind, which the engine goes by.
fn ending(kind: &str) -> &'static str {
    match kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/x-m4b" | "audio/m4a" | "video/mp4" => "m4a",
        "audio/aac" => "aac",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/webm" | "video/webm" => "webm",
        "audio/wav" | "audio/x-wav" => "wav",
        _ => "",
    }
}

/// Which file of its item an address is of.
fn number_of(track: &Track) -> Option<usize> {
    let (_, number) = track.url.split('?').next()?.rsplit_once("/tracks/")?;
    number.parse().ok()
}

/// Those of `items` that are songs, by their ids in the library.
fn songs_of<'a>(items: impl Iterator<Item = &'a Item>) -> Vec<i64> {
    items.filter_map(|item| Some(item.song.as_ref()?.track)).collect()
}

fn is_same_file(one: &Track, other: &Track) -> bool {
    (one.duration - other.duration).abs() <= LENGTH
}

fn track_url(media: &Media, n: usize) -> String {
    format!("/api/media/{}/tracks/{n}", media.key())
}

impl List {
    fn waits_for_wifi(&self) -> bool {
        !self.any_network && METERED.load(Relaxed)
    }

    fn may_fetch(&self) -> bool {
        !self.held && !self.waits_for_wifi()
    }

    /// For Android, which keeps the app running while `left` is not 0.
    fn sign(&self) -> Value {
        let waiting = || self.items.iter().filter(|item| item.step == Step::Waiting);
        // Only once something comes of it, or a server that has it asked for again and again would keep the app running.
        let loading = self.loading.as_ref().filter(|(_, bytes)| *bytes > 0).and_then(|(media, bytes)| {
            let item = waiting().find(|item| item.media == *media)?;
            Some(json!({ "title": item.title, "percent": (item.progress(*bytes) * 100.0) as u32 }))
        });
        let left = if self.held { 0 } else { waiting().count() };
        json!({ "type": "downloads", "left": left, "anyNetwork": self.any_network, "loading": loading })
    }
}

impl Item {
    /// How many bytes its files have.
    fn size(&self) -> u64 {
        self.files.iter().filter_map(|part| part.size).sum()
    }

    /// Whether it is an episode whose adverts the server looks for, and no YouTube one.
    fn is_podcast(&self) -> bool {
        self.kind.as_deref() == Some("episode") && self.whole.as_ref().is_some_and(|whole| whole.youtube != Some(true))
    }

    fn of(wish: Wish, auto: bool) -> Item {
        let Wish { media, title, sub, art, kind, song } = wish;
        Item {
            files: if song.is_some() { vec![Part::default()] } else { vec![] },
            folder: uuid::Uuid::new_v4().to_string(),
            added_at: shell::now(),
            step: Step::Waiting,
            error: None,
            whole: None,
            skips: vec![],
            place: None,
            apart: None,
            also: None,
            kind,
            has_cover: false,
            media,
            title,
            sub,
            art,
            song,
            auto,
            finished_at: None,
            left_at: None,
        }
    }

    fn is_done(&self) -> bool {
        self.step == Step::Done
    }

    /// Takes in what the server says of it now, if that is of the files kept.
    fn renew(&mut self, new: Whole) -> bool {
        let Some(whole) = &mut self.whole else { return false };
        let is_same = whole.tracks.len() == new.tracks.len()
            && whole.tracks.iter().zip(&new.tracks).all(|(one, other)| is_same_file(one, other));
        if is_same && *whole != new {
            *whole = new;
            return true;
        }
        false
    }

    /// The server has it under another name now.
    fn rename(&mut self, to: Media) {
        if let Some(whole) = &mut self.whole {
            whole.media = to.clone();
            whole.tracks.iter_mut().enumerate().for_each(|(n, track)| track.url = track_url(&to, n));
        }
        self.media = to;
    }

    fn is_at(&mut self, place: Position) -> bool {
        let is_newer = self.place.is_none_or(|old| place.taken_at > old.taken_at);
        if is_newer {
            self.place = Some(place);
            let length = self.whole.as_ref().map_or(f64::MAX, Whole::length);
            if place.ms as f64 / 1000.0 >= length - OVER {
                self.finished_at = Some(place.taken_at);
            } else if place.ms > 0 {
                self.finished_at = None;
            }
        }
        is_newer
    }

    /// Takes in where the server has the person in it, and since when it has it finished.
    fn is_told(&mut self, answer: &Value) -> bool {
        let Ok(place) = Position::deserialize(&answer["place"]) else { return false };
        let is_known = self.place.is_some_and(|old| old.taken_at > place.taken_at);
        let moved = self.is_at(place);
        let finished = answer["finishedAt"].as_i64();
        if is_known || finished == self.finished_at {
            return moved;
        }
        self.finished_at = finished;
        true
    }

    /// How much of it was heard, from 0 to 1.
    fn heard(&self) -> Option<f64> {
        let length = self.whole.as_ref().map(Whole::length).filter(|length| *length > 0.0)?;
        Some((self.place?.ms as f64 / 1000.0 / length).min(1.0))
    }

    /// How much of it is here, from 0 to 1, with `loaded` bytes of its current file.
    fn progress(&self, loaded: u64) -> f64 {
        let lengths: Vec<f64> = match &self.whole {
            Some(whole) => whole.tracks.iter().map(|track| track.duration).collect(),
            None => vec![1.0; self.files.len()],
        };
        let all: f64 = lengths.iter().sum();
        let mut has = 0.0;
        for (length, part) in lengths.iter().zip(&self.files) {
            if part.name.is_none() {
                let of_part = part.size.filter(|size| *size > 0).map_or(0.0, |size| loaded as f64 / size as f64);
                has += length * of_part.min(1.0);
                break;
            }
            has += length;
        }
        if all > 0.0 { (has / all).min(1.0) } else { 0.0 }
    }
}

impl Auralis {
    /// Tells the page that these songs do not come.
    fn gives_up_songs(&self, songs: Vec<i64>, why: &str) {
        for track in songs {
            self.emit("auralis-song-downloaded", SongDone { track, path: None, error: Some(why.into()) });
        }
    }
}

impl Shelf {
    /// `app` is the app's own folder.
    pub(super) fn new(app: &Path) -> Shelf {
        // Android copies what is in the app's folder to the person's account, all or nothing up to a size that one book
        // is over already. What is in this one it leaves out.
        let app = if cfg!(target_os = "android") { app.join("no_backup") } else { app.to_path_buf() };
        Shelf {
            dir: app.join("downloads"),
            list: Mutex::default(),
            wake: Notify::new(),
            online: Notify::new(),
            turns: Notify::new(),
            queued: Mutex::default(),
            told: Mutex::default(),
            said: Mutex::default(),
        }
    }

    fn folder(&self, person: &str, item: &Item) -> PathBuf {
        let of = file_of(&self.dir, "files", person).with_extension("");
        of.join(&item.folder)
    }

    /// Does `work` on the list of who is signed in. None when nobody is.
    fn with<T>(&self, me: &Auralis, work: impl FnOnce(&mut List, &str) -> T) -> Option<T> {
        let saved = me.saved();
        let person = saved.token.and(saved.person);
        let mut left = vec![];
        let mut list = self.list.lock().unwrap();
        if list.person != person {
            left = songs_of(list.items.iter().filter(|item| item.step == Step::Waiting));
            *list = person.as_deref().map(|person| self.read(person)).unwrap_or_default();
            list.person = person.clone();
        }
        let done = person.map(|person| work(&mut list, &person));
        drop(list);
        // They go on once their person is back, but no page waits for that.
        me.gives_up_songs(left, "You signed out of Auralis");
        done
    }

    fn save(&self, list: &List) {
        let Some(person) = &list.person else { return };
        let items = list.items.iter().filter_map(|item| serde_json::to_value(item).ok());
        let items: Vec<Value> = items.chain(list.odd.iter().cloned()).collect();
        let kept = json!({
            "items": items, "held": list.held, "any_network": list.any_network, "no_ahead": list.no_ahead,
            "keeps_heard": list.keeps_heard, "ahead": list.ahead, "spurned": list.spurned,
        });
        let saved = std::fs::create_dir_all(&self.dir)
            .and_then(|()| write_private(&file_of(&self.dir, "downloads", person), &kept));
        if let Err(e) = saved {
            tracing::error!("[AURALIS] the list of downloads could not be saved: {e}");
        }
    }

    /// The list as it was left. What is in it and not on the disk is fetched again. What is on the disk and not in it
    /// goes, but only when the list could be read: else nobody knows what it is, and it may be all there is.
    fn read(&self, person: &str) -> List {
        let file = file_of(&self.dir, "downloads", person);
        let aside = file.with_extension("json.unread");
        let mut kept = read_kept(&file);
        if kept.is_null() {
            // One put aside as the disk did not give it just then may be good.
            let again = std::fs::read(&aside).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            if let Some(again) = again.filter(|_| std::fs::rename(&aside, &file).is_ok()) {
                kept = again;
            }
        }
        let is_read = kept["items"].is_array();
        if !is_read && !kept.is_null() {
            tracing::error!("[AURALIS] the list of downloads is none");
            let _ = std::fs::rename(&file, &aside);
        }
        let mut list =
            List { held: kept["held"] == true, any_network: kept["any_network"] == true, ..List::default() };
        (list.no_ahead, list.keeps_heard) = (kept["no_ahead"] == true, kept["keeps_heard"] == true);
        let medias = |name: &str| Vec::deserialize(&kept[name]).unwrap_or_default();
        (list.ahead, list.spurned) = (medias("ahead"), medias("spurned"));
        for one in kept["items"].as_array().into_iter().flatten() {
            match Item::deserialize(one) {
                Ok(item) => list.items.push(item),
                Err(e) => {
                    tracing::error!("[AURALIS] a download could not be read: {e}");
                    list.odd.push(one.clone());
                }
            }
        }
        for item in &mut list.items {
            let folder = self.folder(person, item);
            for part in &mut item.files {
                if part.name.as_ref().is_some_and(|name| !folder.join(name).is_file()) {
                    *part = Part::default();
                    item.step = Step::Waiting;
                }
            }
        }
        let odd: Vec<Option<String>> = list.odd.iter().map(|one| one["folder"].as_str().map(str::to_string)).collect();
        if !is_read || aside.exists() || odd.contains(&None) {
            return list;
        }
        let all = file_of(&self.dir, "files", person).with_extension("");
        for entry in std::fs::read_dir(all).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let is_listed = list.items.iter().any(|item| name.to_str() == Some(&*item.folder));
            if !is_listed && !odd.contains(&name.to_str().map(str::to_string)) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        list
    }

    /// Tells the page, though not more often than it can show.
    fn tell(&self, me: &Auralis, now: bool) {
        let mut told = self.told.lock().unwrap();
        if now || told.is_none_or(|told| told.elapsed() >= TELL_EVERY) {
            *told = Some(Instant::now());
            drop(told);
            me.emit("auralis-downloads", self.shown(me));
            self.say(me);
        }
    }

    /// Tells Android what is left to fetch, where that has changed.
    fn say(&self, me: &Auralis) {
        // Held meanwhile, so that what is said last is what is so.
        let mut said = self.said.lock().unwrap();
        let sign = self.with(me, |list, _| list.sign()).unwrap_or_else(|| List::default().sign());
        if *said != sign {
            *said = sign.clone();
            outside::tell(sign);
        }
    }

    fn shown(&self, me: &Auralis) -> Listed {
        let listed = self.with(me, |list, person| {
            let items = list.items.iter().map(|item| {
                let loaded = list.loading.as_ref().filter(|(media, _)| *media == item.media).map(|(_, bytes)| *bytes);
                let whole: u64 = item.files.iter().filter(|part| part.name.is_some()).filter_map(|part| part.size).sum();
                Shown {
                    media: item.media.clone(),
                    title: item.title.clone(),
                    sub: item.sub.clone(),
                    art: item.art.clone(),
                    is_song: item.song.is_some(),
                    kind: item.kind.clone(),
                    cover: item.has_cover.then(|| self.folder(person, item).join("cover").to_string_lossy().into_owned()),
                    heard: item.heard(),
                    also: item.also,
                    state: match item.step {
                        Step::Done => "done",
                        Step::Failed => "failed",
                        Step::Waiting if loaded.is_some() => "loading",
                        Step::Waiting => "waiting",
                    },
                    progress: if item.is_done() { 1.0 } else { item.progress(loaded.unwrap_or(0)) },
                    bytes: whole + loaded.unwrap_or(0),
                    error: item.error.clone(),
                    added_at: item.added_at,
                }
            });
            Listed {
                items: items.collect(),
                held: list.held,
                any_network: list.any_network,
                waits_for_wifi: list.waits_for_wifi(),
                ahead: !list.no_ahead,
                lets_go: !list.keeps_heard,
            }
        });
        listed.unwrap_or_default()
    }

    /// Changes the item with this folder and keeps that. False when it is not there any more. Another person's item of the
    /// same name has another folder, and so has one asked for anew.
    fn change(&self, me: &Auralis, folder: &str, change: impl FnOnce(&mut Item) -> bool) -> bool {
        self.change_where(me, |item| item.folder == folder, change)
    }

    fn change_where(
        &self,
        me: &Auralis,
        is_it: impl Fn(&Item) -> bool,
        change: impl FnOnce(&mut Item) -> bool,
    ) -> bool {
        let is_there = self.with(me, |list, _| {
            let item = list.items.iter_mut().find(|item| is_it(item));
            let is_changed = item.map(change);
            if is_changed == Some(true) {
                self.save(list);
            }
            is_changed.is_some()
        });
        is_there == Some(true)
    }

    // ── For the player ──────────────────────────────────────────────────────

    pub(super) fn downloaded(&self, me: &Auralis, media: &Media) -> Option<Downloaded> {
        let found = self.with(me, |list, _| {
            let item = list.items.iter().find(|item| item.media == *media && item.is_done())?;
            let whole = item.whole.clone()?;
            Some(Downloaded { place: item.place, skips: item.skips.clone(), size: item.size(), whole })
        });
        found.flatten()
    }

    pub(super) fn file(&self, me: &Auralis, media: &Media, track: &Track) -> Option<String> {
        let found = self.with(me, |list, person| {
            let item = list.items.iter().find(|item| item.media == *media)?;
            let n = number_of(track)?;
            // One from a feed is as long as the advertisements put in each time it is asked for make it.
            item.whole.as_ref()?.tracks.get(n).filter(|kept| media.is_from_feed() || is_same_file(kept, track))?;
            Some(self.folder(person, item).join(item.files.get(n)?.name.as_ref()?))
        });
        found.flatten().filter(|path| path.is_file())?.to_str().map(str::to_string)
    }

    pub(super) fn cover(&self, me: &Auralis, media: &Media) -> Option<String> {
        let found = self.with(me, |list, person| {
            let item = list.items.iter().find(|item| item.media == *media && item.has_cover)?;
            Some(self.folder(person, item).join("cover"))
        });
        found.flatten().filter(|path| path.is_file())?.to_str().map(str::to_string)
    }

    pub(super) fn notes(&self, me: &Auralis, media: &Media, what: Noted) {
        if let Noted::Speed(speed) = what {
            let _ = self.with(me, |list, _| {
                let speeds = list.items.iter_mut().filter_map(|item| item.whole.as_mut()?.speed.as_mut());
                let mut changed = false;
                for kept in speeds.filter(|kept| kept.of == speed.of) {
                    changed |= std::mem::replace(kept, speed.clone()) != *speed;
                }
                if changed {
                    self.save(list);
                }
            });
            return;
        }
        let is_moved = matches!(what, Noted::Moved(_) | Noted::Picked);
        self.change_where(me, |item| item.media == *media, |item| match what {
            Noted::Whole(whole) => item.renew(whole.clone()),
            Noted::Skips(skips) => std::mem::replace(&mut item.skips, skips.to_vec()) != skips,
            Noted::Place(at) => {
                let length = item.whole.as_ref().map_or(f64::MAX, Whole::length);
                let is_over = at >= length - OVER;
                let at = if is_over { 0.0 } else { at };
                let place = Position { ms: (at * 1000.0).round() as u64, taken_at: shell::now() };
                if is_over {
                    item.finished_at = Some(place.taken_at);
                }
                if let Some(apart) = &mut item.apart {
                    apart.here = place;
                }
                if place.ms == 0 {
                    // Finished, there is no other place to go to.
                    item.also = None;
                }
                item.is_at(place)
            }
            Noted::Apart => {
                let is_new = item.apart.is_none();
                let was = item.place.unwrap_or(Position { ms: 0, taken_at: 0 });
                item.apart.get_or_insert(Apart { was, here: was, missed: false });
                is_new
            }
            // Only the place that is left can be offered from here on.
            Noted::Moved(theirs) => match item.apart.take() {
                Some(apart) => {
                    item.also = theirs.and_then(|theirs| apart.other(theirs)).or(item.also.take());
                    true
                }
                None => false,
            },
            Noted::Known(theirs) => item.is_at(theirs),
            Noted::Picked => item.also.take().is_some() | item.apart.take().is_some(),
            Noted::Speed(_) => false,
        });
        if is_moved {
            self.tell(me, true);
        }
    }

    /// Asks where the person got to elsewhere in what was heard here apart from the server, which then hears of that. The
    /// place that does not count is kept, to be offered.
    pub(super) async fn looks_elsewhere(&self, me: &Auralis) {
        let apart = self.with(me, |list, _| {
            let apart = list.items.iter().filter(|item| item.apart.is_some_and(|apart| apart.is_heard()));
            apart.map(|item| (item.folder.clone(), item.media.clone())).collect::<Vec<_>>()
        });
        for (folder, media) in apart.unwrap_or_default() {
            let theirs = match tokio::time::timeout(PLACE_TAKES, ask(me, &media)).await {
                Ok(Ok(answer)) => Position::deserialize(&answer["place"]).ok(),
                Ok(Err(Stop::Away)) | Err(_) => {
                    // What was heard waits no longer for this. It is asked again unless the server takes that now.
                    let _ = self.with(me, |list, _| {
                        let apart = list.items.iter_mut().filter_map(|item| item.apart.as_mut());
                        apart.filter(|apart| apart.is_heard()).for_each(|apart| apart.missed = true);
                    });
                    return;
                }
                Ok(Err(_)) => None,
            };
            self.change(me, &folder, |item| {
                let Some(apart) = item.apart.take() else { return false };
                item.also = theirs.and_then(|theirs| apart.other(theirs)).or(item.also.take());
                true
            });
            self.tell(me, true);
        }
    }

    /// The server took what was heard here. Where it did not say of another place before, it now has this device's own.
    pub(super) fn has_told(&self, me: &Auralis) {
        let _ = self.with(me, |list, _| {
            let mut changed = false;
            for item in list.items.iter_mut().filter(|item| item.apart.is_some_and(|apart| apart.missed)) {
                item.apart = None;
                changed = true;
            }
            if changed {
                self.save(list);
            }
        });
    }

    /// Whole books and episodes on this device, for a car.
    pub(super) fn whole_ones(&self, me: &Auralis) -> Vec<Shown> {
        self.shown(me).items.into_iter().filter(|item| item.state == "done").collect()
    }

    // ── What a person asks ──────────────────────────────────────────────────

    fn add(&self, me: &Auralis, wishes: Vec<Wish>) -> Result<(), String> {
        let added = self.with(me, |list, _| {
            for wish in wishes {
                list.spurned.retain(|media| *media != wish.media);
                if let Some(item) = list.items.iter_mut().find(|item| item.media == wish.media) {
                    item.auto = false;
                    list.rests.remove(&item.folder);
                    if item.step == Step::Failed {
                        (item.step, item.error) = (Step::Waiting, None);
                    }
                    item.song = wish.song.or(item.song.take());
                    continue;
                }
                list.items.push(Item::of(wish, false));
            }
            self.save(list);
        });
        added.ok_or("Sign in to Auralis to download this")?;
        self.wake.notify_one();
        self.tell(me, true);
        Ok(())
    }

    /// Takes `gone` off this device, as a person asks. A page that waits for a song of them waits no longer.
    fn remove(&self, me: &Auralis, gone: &[Media]) {
        // First, or the queue would have it back.
        let _ = self.with(me, |list, _| {
            let List { ahead, spurned, .. } = list;
            spurned.extend(ahead.iter().filter(|media| gone.contains(media)).cloned());
        });
        let songs = self.take_off(me, |item| gone.contains(&item.media));
        me.gives_up_songs(songs, "The download was removed");
    }

    /// Takes what `is_it` off the list and the disk. What is being fetched stops with its next bytes. Answers with the
    /// songs of it.
    fn take_off(&self, me: &Auralis, is_it: impl Fn(&Item) -> bool) -> Vec<i64> {
        let gone = self.with(me, |list, person| {
            let (gone, kept): (Vec<Item>, Vec<Item>) = std::mem::take(&mut list.items).into_iter().partition(|item| is_it(item));
            list.items = kept;
            self.save(list);
            let folders: Vec<PathBuf> = gone.iter().map(|item| self.folder(person, item)).collect();
            let copies: Vec<PathBuf> = gone.iter().filter_map(|item| Some(copy_of(item, item.song.as_ref()?))).collect();
            (folders, copies, songs_of(gone.iter()))
        });
        let (folders, copies, songs) = gone.unwrap_or_default();
        for folder in folders {
            // One in use on Windows goes the next time the list is read.
            let _ = std::fs::remove_dir_all(folder);
        }
        for copy in copies {
            // The app may have ended while it was made.
            let _ = std::fs::remove_file(copy);
        }
        self.tell(me, true);
        car::tell_changed(car::DOWNLOADS);
        songs
    }

    fn hold(&self, me: &Auralis, on: bool) {
        let _ = self.with(me, |list, _| {
            list.held = on;
            self.save(list);
        });
        self.wake.notify_one();
        self.tell(me, true);
    }

    fn use_any_network(&self, me: &Auralis, on: bool) {
        let _ = self.with(me, |list, _| {
            list.any_network = on;
            self.save(list);
        });
        self.wake.notify_one();
        self.tell(me, true);
    }

    /// Android has the app run for this again: what rests is tried now, unless the server said when, and it is told anew
    /// what there is. Once the person `opened` the app, no failure from before counts.
    fn goes_on_now(&self, me: &Auralis, opened: bool) {
        let _ = self.with(me, |list, _| {
            let List { rests, asked, .. } = list;
            for (folder, (failed, until)) in rests {
                *failed = if opened { 0 } else { *failed };
                let left = asked.get(folder).and_then(|until| until.duration_since(SystemTime::now()).ok());
                *until = Instant::now() + left.unwrap_or_default().min(LONGEST_ASKED);
            }
        });
        self.wake.notify_one();
        *self.said.lock().unwrap() = Value::Null;
        self.tell(me, true);
    }

    /// The network is there again.
    pub(super) fn is_online(&self) {
        self.list.lock().unwrap().rests.clear();
        self.wake.notify_one();
        self.online.notify_one();
        self.turns.notify_one();
    }

    /// Someone signed in or out.
    pub(super) fn looks_again(&self, me: &Auralis) {
        self.wake.notify_one();
        self.turns.notify_one();
        self.tell(me, true);
    }

    // ── Fetching ────────────────────────────────────────────────────────────

    /// What to fetch now, or how long until something is.
    fn next(&self, me: &Auralis) -> Result<Item, Option<Duration>> {
        let next = self.with(me, |list, _| {
            if !list.may_fetch() {
                return Err(None);
            }
            let now = Instant::now();
            let until = |item: &Item| list.rests.get(&item.folder).map(|(_, until)| *until).filter(|until| *until > now);
            let waiting = || list.items.iter().filter(|item| item.step == Step::Waiting);
            // What somebody asked for comes first.
            match waiting().filter(|item| until(item).is_none()).min_by_key(|item| item.auto) {
                Some(item) => Ok(item.clone()),
                None => Err(waiting().filter_map(until).min().map(|until| until - now)),
            }
        });
        next.unwrap_or(Err(None))
    }

    /// Whether `item` is still to be fetched, with `bytes` of its current file here.
    fn goes_on(&self, me: &Auralis, item: &Item, bytes: u64) -> bool {
        let goes_on = self.with(me, |list, _| {
            let is_wanted = list.may_fetch() && list.items.iter().any(|one| one.folder == item.folder);
            list.loading = is_wanted.then(|| (item.media.clone(), bytes));
            is_wanted
        });
        self.tell(me, false);
        goes_on == Some(true)
    }

    async fn fetch(&self, me: &Auralis, item: Item) -> Result<(), Stop> {
        if !self.goes_on(me, &item, 0) {
            return Err(Stop::Dropped);
        }
        let folder = self.with(me, |_, person| self.folder(person, &item)).ok_or(Stop::Dropped)?;
        std::fs::create_dir_all(&folder).map_err(on_disk)?;
        let item = if item.song.is_some() { item } else { self.describe(me, item, &folder).await? };
        for n in 0..item.files.len() {
            if item.files[n].name.is_none() {
                self.fetch_file(me, &item, n, &folder).await?;
            }
        }
        if let Some(song) = &item.song {
            return self.finish_song(me, &item, song, &folder.join(part_name(0))).await;
        }
        self.change(me, &item.folder, |item| {
            (item.step, item.error) = (Step::Done, None);
            true
        });
        self.find_adverts(me, &item).await;
        car::tell_changed(car::DOWNLOADS);
        Ok(())
    }

    /// Has the server say where the adverts are in the file of an episode that was just fetched. It may have begun to look
    /// only as that was asked for, and is asked again when it does not know yet.
    async fn find_adverts(&self, me: &Auralis, item: &Item) {
        if !item.is_podcast() {
            return;
        }
        let size = self.with(me, |list, _| list.items.iter().find(|one| one.folder == item.folder).map(Item::size)).flatten();
        for wait in ADVERTS_WAITS {
            tokio::time::sleep(wait).await;
            if let Some(skips) = skips_of(me, &item.media, size).await {
                self.change(me, &item.folder, |item| std::mem::replace(&mut item.skips, skips.clone()) != skips);
                return;
            }
        }
    }

    /// Has the server say what there is of a book or an episode.
    async fn describe(&self, me: &Auralis, item: Item, folder: &Path) -> Result<Item, Stop> {
        let answer = ask(me, &item.media).await?;
        let Some((named, whole)) = read(&answer) else { return Err(Stop::Later("Auralis sent an odd answer".into())) };
        let skips = if whole.youtube == Some(true) { skips_of(me, &named, None).await } else { None }.unwrap_or_default();
        let has_cover = item.has_cover || match whole.art.as_deref() {
            Some(art) => save_cover(me, art, &folder.join("cover")).await,
            None => false,
        };
        let mut described = None;
        self.change(me, &item.folder, |item| {
            // Begun with other files, it begins anew.
            let is_same = item.whole.as_ref().is_some_and(|old| {
                old.tracks.len() == whole.tracks.len()
                    && old.tracks.iter().zip(&whole.tracks).all(|(one, other)| is_same_file(one, other))
            });
            if !is_same {
                item.files = vec![Part::default(); whole.tracks.len()];
                for n in 0..whole.tracks.len() {
                    let _ = std::fs::remove_file(folder.join(part_name(n)));
                }
            }
            (item.title, item.sub, item.art) = (whole.title.clone(), whole.by.clone(), whole.art.clone());
            (item.media, item.whole, item.has_cover) = (named, Some(whole), has_cover);
            if !skips.is_empty() {
                item.skips = skips;
            }
            item.is_told(&answer);
            described = Some(item.clone());
            true
        });
        self.tell(me, true);
        described.ok_or(Stop::Dropped)
    }

    async fn fetch_file(&self, me: &Auralis, item: &Item, n: usize, folder: &Path) -> Result<(), Stop> {
        let part = folder.join(part_name(n));
        let mut known = item.files[n].clone();
        let mut has = std::fs::metadata(&part).map_or(0, |file| file.len());
        if known.size.is_none() || known.size.is_some_and(|size| has > size) {
            // Nothing says of which file that is a part.
            has = 0;
        }
        if Some(has) != known.size {
            // Of YouTube's nothing ever says which version it is.
            let is_youtube = item.whole.as_ref().is_some_and(|whole| whole.youtube == Some(true));
            if known.version.is_none() && !is_youtube {
                has = 0;
            }
        }
        if has == 0 || Some(has) != known.size {
            known = match self.stream(me, item, n, &part, known, has).await {
                Err(Stop::Full) => {
                    // Half a file is of no use there, and takes up what room there was.
                    let _ = std::fs::remove_file(&part);
                    return Err(Stop::Full);
                }
                streamed => streamed?,
            };
        }
        if item.song.is_some() {
            return Ok(());
        }
        let planned = item.whole.as_ref().and_then(|whole| whole.tracks.get(n)).map(|track| track.mime.clone());
        let end = [known.kind.as_deref(), planned.as_deref()].into_iter().flatten().map(ending).find(|end| !end.is_empty());
        let name = end.map_or_else(|| n.to_string(), |end| format!("{n}.{end}"));
        std::fs::rename(&part, folder.join(&name)).map_err(on_disk)?;
        let is_there = self.change(me, &item.folder, |item| {
            if let Some(part) = item.files.get_mut(n) {
                *part = Part { name: Some(name), ..known };
            }
            true
        });
        if is_there { Ok(()) } else { Err(Stop::Dropped) }
    }

    /// Fetches what is missing of a file, of which `has` bytes are in `part`. Answers with what is known of it then.
    async fn stream(&self, me: &Auralis, item: &Item, n: usize, part: &Path, known: Part, has: u64) -> Result<Part, Stop> {
        let saved = me.saved();
        let token = saved.token.ok_or(Stop::Dropped)?;
        let mut request = me
            .media
            .get(format!("{}{}", saved.server, track_url(&item.media, n)))
            .bearer_auth(token)
            .header("accept-encoding", "identity");
        if has > 0 {
            request = request.header(header::RANGE, format!("bytes={has}-"));
        }
        let response = request.send().await.map_err(on_the_way)?;
        let text = |name| response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_string);
        let (kind, status) = (text(header::CONTENT_TYPE), response.status());
        if is_page(kind.as_deref()) {
            return Err(Stop::Away);
        }
        let version = text(header::ETAG).or_else(|| text(header::LAST_MODIFIED));
        let (from, size) = match status {
            StatusCode::OK => (0, response.content_length()),
            StatusCode::PARTIAL_CONTENT => {
                let range = text(header::CONTENT_RANGE).and_then(|range| read_range(&range));
                let (from, size) = range.ok_or_else(|| Stop::Later("the server sent an odd part".into()))?;
                if from != has || size != known.size || version != known.version {
                    // It is another file by now.
                    let _ = std::fs::remove_file(part);
                    return Err(Stop::Later("the file changed on the server".into()));
                }
                (from, size)
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                let _ = std::fs::remove_file(part);
                return Err(Stop::Later("the file changed on the server".into()));
            }
            StatusCode::NOT_FOUND | StatusCode::FORBIDDEN => return Err(Stop::Never("The server no longer has it".into())),
            StatusCode::UNPROCESSABLE_ENTITY => return Err(Stop::Never("This cannot be downloaded".into())),
            status => {
                let rest = text(header::RETRY_AFTER).and_then(|rest| rest.trim().parse::<u64>().ok());
                return Err(match rest {
                    Some(rest) => Stop::Rests(Duration::from_secs(rest.max(1)).min(LONGEST_ASKED)),
                    None => Stop::Later(format!("the server answered {}", status.as_u16())),
                });
            }
        };
        if from == 0 {
            // First, or what is left of another file would pass for the start of this one if the app ended now.
            match std::fs::remove_file(part) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(on_disk(e)),
                _ => {}
            }
        }
        let begun = Part { name: None, size, version, kind: kind.or(known.kind) };
        self.change(me, &item.folder, |item| {
            if let Some(part) = item.files.get_mut(n) {
                *part = begun.clone();
            }
            true
        });
        let mut options = tokio::fs::OpenOptions::new();
        options.create(true).write(true).append(from > 0).truncate(from == 0);
        let mut file = options.open(part).await.map_err(on_disk)?;
        let (mut bytes, mut body) = (from, response.bytes_stream());
        let broke = loop {
            let chunk = match body.next().await {
                Some(Ok(chunk)) => chunk,
                Some(Err(e)) => {
                    let _ = on_the_way(e);
                    break Some(Stop::Broke { gained: false });
                }
                None => break None,
            };
            file.write_all(&chunk).await.map_err(on_disk)?;
            bytes += chunk.len() as u64;
            if !self.goes_on(me, item, bytes) {
                break Some(Stop::Dropped);
            }
        };
        file.flush().await.map_err(on_disk)?;
        file.sync_all().await.map_err(on_disk)?;
        match broke {
            Some(Stop::Broke { .. }) => Err(Stop::Broke { gained: self.gains(me, item, n, from, bytes) }),
            Some(why) => Err(why),
            None if size.is_some_and(|size| size != bytes) || bytes == 0 => {
                Err(Stop::Broke { gained: self.gains(me, item, n, from, bytes) })
            }
            None => Ok(Part { size: Some(bytes), ..begun }),
        }
    }

    /// Whether a try that went from `from` to `bytes` got on: it went on from an earlier one, or got further than any. One
    /// that starts over each time does not, or a file whose version nothing says would be fetched for ever.
    fn gains(&self, me: &Auralis, item: &Item, n: usize, from: u64, bytes: u64) -> bool {
        let gains = self.with(me, |list, _| {
            let best = list.best.entry((item.folder.clone(), n)).or_default();
            let gains = bytes > *best || from > 0 && bytes > from;
            *best = bytes.max(*best);
            gains
        });
        gains == Some(true)
    }

    /// The song's file goes to its folder, with its tags, and the library has it from there.
    async fn finish_song(&self, me: &Auralis, item: &Item, song: &Tagged, part: &Path) -> Result<(), Stop> {
        let path = PathBuf::from(&song.path);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(on_disk)?;
        }
        // That folder may be on another disk. Under its own name it is there whole or not at all, as a look through the
        // folder would take half of it for the song.
        let copy = copy_of(item, song);
        let copied = match tokio::fs::copy(part, &copy).await {
            Ok(_) => tokio::fs::rename(&copy, &path).await,
            Err(e) => Err(e),
        };
        if let Err(e) = copied {
            let _ = std::fs::remove_file(&copy);
            return Err(on_disk(e));
        }
        let on_server = |path: String| format!("{}{path}", media_base(&me.saved()));
        let cover = song.cover.as_ref().map(|cover| outside::cover_path(cover).map_or_else(|| cover.clone(), on_server));
        let input = DownloadAudioInput {
            url: String::new(),
            path: song.path.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            track_number: song.number,
            disc_number: song.disc,
            duration: None,
            cover_url: cover,
            headers: None,
        };
        let path = tag_audio(None, &input, &me.db).await.map_err(Stop::Never)?;
        {
            let conn = me.db.conn.lock().map_err(|e| Stop::Later(e.to_string()))?;
            crate::db::queries::update_track_after_download(&conn, song.track, &path)
                .map_err(|e| Stop::Later(e.to_string()))?;
        }
        self.take_off(me, |one| one.folder == item.folder);
        me.emit("auralis-song-downloaded", SongDone { track: song.track, path: Some(path), error: None });
        Ok(())
    }

    /// `item` was left. Answers with how long to wait before anything else is tried.
    fn is_left(&self, me: &Auralis, item: &Item, why: Stop, tries: u32) -> Option<Duration> {
        let _ = self.with(me, |list, _| list.loading = None);
        let rest = |tries: u32| (FIRST_REST * 2u32.pow(tries.min(8))).min(LONGEST_REST);
        let rests_for = |time: Duration| {
            let _ = self.with(me, |list, _| {
                list.rests.entry(item.folder.clone()).or_insert((0, Instant::now())).1 = Instant::now() + time;
            });
        };
        let is_full = matches!(why, Stop::Full);
        let (error, gained) = match why {
            Stop::Dropped => return None,
            Stop::Away => {
                rests_for(rest(tries) + TURN);
                return Some(rest(tries));
            }
            Stop::Rests(time) => {
                rests_for(time);
                let _ = self.with(me, |list, _| list.asked.insert(item.folder.clone(), SystemTime::now() + time));
                return None;
            }
            Stop::Broke { gained } => ("The connection breaks off each time".to_string(), Some(gained)),
            Stop::Later(error) => (error, Some(false)),
            Stop::Full => ("There is no room left on this device".to_string(), None),
            Stop::Never(error) => (error, None),
        };
        if let Some(gained) = gained {
            tracing::warn!("[AURALIS] a download waits: {error}");
            let failed = self.with(me, |list, _| {
                let (failed, until) = list.rests.entry(item.folder.clone()).or_insert((0, Instant::now()));
                // One that gets on is no failure, however often it is cut.
                *failed = if gained { 0 } else { *failed };
                *until = Instant::now() + rest(*failed);
                *failed += 1;
                *failed
            });
            if failed.is_none_or(|failed| failed < MOST_TRIES) {
                return None;
            }
        }
        tracing::warn!("[AURALIS] a download failed: {error}");
        if let Some(song) = &item.song {
            // The page says so once, and the song can be asked for again. One that only lacks room stays listed, with what
            // there is of it.
            if !is_full && self.take_off(me, |one| one.folder == item.folder).is_empty() {
                return None;
            }
            me.gives_up_songs(vec![song.track], &error);
        }
        if item.song.is_none() || is_full {
            let folder = &item.folder;
            let _ = self.with(me, |list, _| {
                for item in list.items.iter_mut().filter(|item| item.folder == *folder) {
                    (item.step, item.error) = (Step::Failed, Some(error.clone()));
                }
                self.save(list);
            });
        }
        None
    }
}

/// Fetches what is asked for, for as long as the app runs.
pub(super) async fn run(me: &'static Auralis) {
    let mut tries = 0;
    // What is left from before.
    me.shelf.tell(me, true);
    loop {
        let rest = match me.shelf.next(me) {
            Ok(item) => match me.shelf.fetch(me, item.clone()).await {
                Ok(()) => {
                    tries = 0;
                    let _ = me.shelf.with(me, |list, _| list.loading = None);
                    None
                }
                Err(why) => {
                    let rest = me.shelf.is_left(me, &item, why, tries);
                    tries = if rest.is_some() { tries + 1 } else { 0 };
                    rest
                }
            },
            Err(until) => {
                match until {
                    Some(until) => _ = tokio::time::timeout(until, me.shelf.wake.notified()).await,
                    None => me.shelf.wake.notified().await,
                }
                continue;
            }
        };
        me.shelf.tell(me, true);
        if let Some(rest) = rest {
            let _ = tokio::time::timeout(rest, me.shelf.wake.notified()).await;
        }
    }
}

/// Compares what is kept with what the server has: another device may have gone on in it, or it has better chapters.
/// The files stay as they are.
pub(super) async fn refresh(me: &'static Auralis) {
    loop {
        // The app starts with things of its own to ask.
        tokio::time::sleep(Duration::from_secs(30)).await;
        let kept = me.shelf.with(me, |list, _| {
            let done = list.items.iter().filter(|item| item.is_done());
            done.map(|item| (item.folder.clone(), item.media.clone(), item.is_podcast(), item.size())).collect::<Vec<_>>()
        });
        for (folder, media, is_episode, size) in kept.unwrap_or_default() {
            let answer = match ask(me, &media).await {
                Ok(answer) => answer,
                // Gone from the server, it plays from here still.
                Err(Stop::Never(_)) => continue,
                Err(_) => break,
            };
            let Some((named, whole)) = read(&answer) else { continue };
            let skips = if whole.youtube == Some(true) || is_episode { skips_of(me, &named, Some(size)).await } else { None }.unwrap_or_default();
            me.shelf.change(me, &folder, |item| {
                let mut changed = item.media != named;
                if changed {
                    item.rename(named);
                }
                changed |= item.renew(whole);
                changed |= item.is_told(&answer);
                if !skips.is_empty() && item.skips != skips {
                    item.skips = skips;
                    changed = true;
                }
                changed
            });
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let _ = tokio::time::timeout(REFRESH_EVERY, me.shelf.online.notified()).await;
    }
}

async fn ask(me: &Auralis, media: &Media) -> Result<Value, Stop> {
    match me.call(Method::GET, &format!("/api/downloads/{}", media.key()), None).await {
        Ok((200, answer)) => Ok(answer),
        Ok((404, answer)) if answer["error"] == "not_found" => Err(Stop::Never("The server does not have it".into())),
        Ok((404, _)) => Err(Stop::Never("Auralis needs an update before this can be downloaded".into())),
        Ok((422, _)) => Err(Stop::Never("This cannot be downloaded".into())),
        Ok((status, answer)) if answer["error"].is_string() => Err(Stop::Later(format!("the server answered {status}"))),
        Ok(_) | Err(_) => Err(Stop::Away),
    }
}

/// What the item is called now, and all of it but its files.
fn read(answer: &Value) -> Option<(Media, Whole)> {
    let media = Media::deserialize(&answer["ref"]).ok()?;
    Some((media.clone(), Whole::read(media, answer)?))
}

/// What to pass over in an episode of which `size` bytes are here. None while the server cannot say: it plays whole.
/// The adverts of a podcast are those of one file, and in a file of another size they are elsewhere.
async fn skips_of(me: &Auralis, media: &Media, size: Option<u64>) -> Option<Vec<Skip>> {
    match me.call(Method::GET, &format!("/api/skips/{}", media.key()), None).await {
        Ok((200, answer)) => {
            let is_of_this = answer["size"].as_u64().is_none_or(|theirs| Some(theirs) == size);
            Some(if is_of_this { Skip::read(&answer) } else { vec![] })
        }
        _ => None,
    }
}

/// Keeps the cover at `art`, which it does without if it must.
async fn save_cover(me: &Auralis, art: &str, to: &Path) -> bool {
    let saved = me.saved();
    let Some(token) = saved.token.filter(|_| art.starts_with("/api/")) else { return false };
    let Ok(response) = me.media.get(format!("{}{art}", saved.server)).bearer_auth(token).send().await else { return false };
    let kind = response.headers().get(header::CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
    if response.status() != StatusCode::OK || is_page(kind) {
        return false;
    }
    match response.bytes().await {
        Ok(picture) => std::fs::write(to, picture).is_ok(),
        Err(_) => false,
    }
}

/// Where a part begins, and how long the whole file is: `bytes 10-99/100`.
fn read_range(range: &str) -> Option<(u64, Option<u64>)> {
    let (part, size) = range.trim().strip_prefix("bytes ")?.split_once('/')?;
    Some((part.split_once('-')?.0.trim().parse().ok()?, size.trim().parse().ok()))
}

fn on_disk(e: std::io::Error) -> Stop {
    if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) {
        return Stop::Full;
    }
    Stop::Never(match e.kind() {
        ErrorKind::PermissionDenied => "Permission denied. Allow access to files in the app's settings".into(),
        _ => e.to_string(),
    })
}

fn on_the_way(e: reqwest::Error) -> Stop {
    tracing::warn!("[AURALIS] a download broke off: {}", e.without_url());
    Stop::Away
}

/// Android's word on the network that is used from now on.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(super) fn is_metered(metered: bool) {
    if METERED.swap(metered, Relaxed) == metered {
        return;
    }
    let Some(me) = AURALIS.get() else { return };
    me.shelf.wake.notify_one();
    me.shelf.tell(me, true);
}

/// Android runs the app to fetch what is left. False when nothing here can.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(super) fn resume(opened: bool) -> bool {
    let Some(me) = AURALIS.get() else { return false };
    me.shelf.goes_on_now(me, opened);
    true
}

#[tauri::command]
pub fn auralis_download(items: Vec<Wish>) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.add(me, items)
}

#[tauri::command]
pub fn auralis_downloads() -> Result<Listed, String> {
    let me = auralis()?;
    Ok(me.shelf.shown(me))
}

#[tauri::command]
pub fn auralis_download_remove(items: Vec<Media>) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.remove(me, &items);
    Ok(())
}

/// What is kept of a book or an episode, for its page to show while the server can't be asked. None when it is not all here.
#[tauri::command]
pub fn auralis_downloaded(item: Media) -> Result<Option<Value>, String> {
    let me = auralis()?;
    let kept = me.shelf.downloaded(me, &item);
    Ok(kept.map(|Downloaded { whole, .. }| {
        json!({ "youtube": whole.youtube, "chapters": whole.chapters, "duration": whole.length() })
    }))
}

/// The person has seen that they were at another place in it too.
#[tauri::command]
pub fn auralis_download_also_seen(item: Media) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.change_where(me, |one| one.media == item, |one| one.also.take().is_some());
    me.shelf.tell(me, true);
    Ok(())
}

/// Has nothing be fetched for now, or goes on.
#[tauri::command]
pub fn auralis_downloads_hold(on: bool) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.hold(me, on);
    Ok(())
}

/// Has things be fetched over a metered network too, or not.
#[tauri::command]
pub fn auralis_downloads_any_network(on: bool) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.use_any_network(me, on);
    Ok(())
}

/// Has what the queue plays next be fetched by itself, or not.
#[tauri::command]
pub fn auralis_downloads_ahead(on: bool) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.keeps_ahead(me, on);
    Ok(())
}

/// Has what was heard go a day later, or stay.
#[tauri::command]
pub fn auralis_downloads_let_go(on: bool) -> Result<(), String> {
    let me = auralis()?;
    me.shelf.drops_heard(me, on);
    Ok(())
}
