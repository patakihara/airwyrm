//! The session this device has on Auralis: what plays, what follows it, and what a player tells of it, as the server
//! answers and reads them. What one of the player's own commands makes of a session is in `rules`.
//!
//! What each of these means stands in Auralis's `schema/src/sessions.ts` and `schema/src/commands.ts`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// With no more than this many entries still to come, the player asks the server for what follows them.
const FEW: usize = 20;
/// As many of Autoplay's picks the server keeps for a queue.
const PICKS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueType {
    Music,
    /// Books and podcasts.
    Spoken,
}

pub const QUEUES: [QueueType; 2] = [QueueType::Music, QueueType::Spoken];

impl QueueType {
    pub fn other(self) -> QueueType {
        match self {
            QueueType::Music => QueueType::Spoken,
            QueueType::Spoken => QueueType::Music,
        }
    }
}

/// Where what is added lands, as the person has it for all their devices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// One list. An older server says nothing of a style, and has this.
    #[default]
    Youtube,
    /// What was added, then what the queue plays from.
    Spotify,
    /// Those two, then what is lined up.
    Auralis,
}

/// Music's. A single song that repeats is the player's own to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    Off,
    Queue,
    One,
}

/// Something to play: which server it is on behind Auralis, and its id there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Media {
    pub source: String,
    pub id: String,
}

impl Media {
    pub fn key(&self) -> String {
        format!("{}:{}", self.source, self.id)
    }

    /// Whether it is an episode of a show that is not followed, which plays from that show's feed.
    pub fn is_from_feed(&self) -> bool {
        self.source == "abs" && self.id.starts_with("feed-")
    }
}

/// An entry of a queue, as a command names it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub item_id: String,
    #[serde(rename = "ref")]
    pub media: Media,
    /// Which chapter of a book it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<u32>,
    /// How many times it has come round. None on an entry that is there on its own account, not by Repeat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<u32>,
}

/// How an entry was added, while it waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Put {
    /// With Play next.
    Next,
    /// With Play last.
    Last,
}

/// The show an episode is of, or the album a song is on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parent {
    #[serde(rename = "ref")]
    pub media: Media,
}

/// An entry with what a list shows of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    #[serde(flatten)]
    pub named: Named,
    pub title: String,
    pub sub: Option<String>,
    /// In seconds.
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube: Option<bool>,
    /// None too where it is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
    /// The whole thing it came with, one of its queue's `groups`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<Put>,
    /// It was put last while the other queue played, and comes to the front once that has nothing left.
    #[serde(default, skip_serializing_if = "is_false")]
    pub called: bool,
    /// Its queue was paused on it, and it waits behind what was put next there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
    /// Back went past it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub back: bool,
    #[serde(default, skip_serializing_if = "Known::is_nothing")]
    pub known: Known,
}

/// What only the player knows of an entry. No answer says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// Its turn on the way forward after a Back, the lowest first. The item that the first Back left has 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<i64>,
    /// It played before, and Back brought it back.
    #[serde(default, skip_serializing_if = "is_false")]
    pub replay: bool,
    /// Where it stood before a shuffle made here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<usize>,
    /// Where it was left, when it waits part played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

impl Known {
    fn is_nothing(&self) -> bool {
        *self == Known::default()
    }
}

fn is_false(is: &bool) -> bool {
    !is
}

/// A whole thing that entries come from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    pub kind: OriginKind,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub media: Option<Media>,
    /// A playlist's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginKind {
    Album,
    Playlist,
    Show,
    Book,
    /// Songs like the one it is named by, or episodes of shows like it, without end.
    Radio,
    #[serde(other)]
    Unknown,
}

/// A whole thing that entries of a queue came with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    /// None for several songs or episodes that were added at once.
    pub from: Option<Origin>,
    pub shuffled: bool,
}

/// A file an entry plays from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// `/api/media/...`
    pub url: String,
    pub mime: String,
    pub duration: f64,
    /// Where in the whole item it starts, in seconds.
    pub offset: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
}

/// How fast the person plays a book or a show, on every device. A YouTube channel is a show.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    /// The book, or an episode's show.
    pub of: Media,
    pub rate: f64,
}

/// An entry with all it takes to play it. Its times are seconds from the start of the whole item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(flatten)]
    pub item: Item,
    pub queue: QueueType,
    pub art: Option<String>,
    /// Picked by Autoplay.
    pub autoplay: bool,
    pub start_at: f64,
    /// Where a chapter ends in its book's files. None plays to the end of the last track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_at: Option<f64>,
    /// None when the server could not say.
    pub tracks: Option<Vec<Track>>,
    /// None for music, and for what the server has not told of yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<Speed>,
}

/// One of a book's chapters, in seconds from the book's start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub start: f64,
    pub end: f64,
}

/// What kind of part of a YouTube episode it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkipKind {
    Sponsor,
    SelfPromo,
    /// To like, or to subscribe.
    Reminder,
    Intro,
    Outro,
    /// Of what comes, or came before.
    Preview,
    /// A greeting or a teaser.
    Hook,
    /// Tangents and jokes.
    Filler,
    /// What is no music in a music video.
    OffTopic,
}

/// A part of an episode that the player passes over, in seconds from the episode's start.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Skip {
    pub kind: SkipKind,
    pub start: f64,
    pub end: f64,
    /// Only once the person taps the button that it has the page show. Otherwise by itself.
    #[serde(default)]
    pub asks: bool,
}

impl Skip {
    /// The parts in the server's answer, without those of a kind this app has never heard of.
    pub fn read(answer: &Value) -> Vec<Skip> {
        let of = |list: &str, asks: bool| {
            let parts = answer[list].as_array().cloned().unwrap_or_default();
            parts.into_iter().filter_map(move |part| Some(Skip { asks, ..Skip::deserialize(part).ok()? }))
        };
        of("skips", false).chain(of("asks", true)).collect()
    }
}

/// How far a chapter's edge may miss that of the file it falls on, by rounding.
const ROUNDING: f64 = 0.05;

/// A whole book or episode, as the server plans it: all of its files and chapters. An entry has only its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Whole {
    #[serde(rename = "ref")]
    pub media: Media,
    pub title: String,
    /// A book's author, or an episode's podcast.
    pub by: Option<String>,
    pub art: Option<String>,
    pub youtube: Option<bool>,
    #[serde(default)]
    pub parent: Option<Parent>,
    pub tracks: Vec<Track>,
    pub chapters: Vec<Chapter>,
    #[serde(default)]
    pub speed: Option<Speed>,
}

impl Whole {
    /// What `POST /api/play` answered for `media`. None for what is no plan.
    pub fn read(media: Media, plan: &Value) -> Option<Whole> {
        let meta = &plan["meta"];
        let text = |name: &str| meta[name].as_str().map(str::to_string);
        Some(Whole {
            media,
            title: text("title")?,
            by: text("sub"),
            art: text("art"),
            youtube: meta["youtube"].as_bool(),
            parent: Parent::deserialize(&meta["parent"]).ok(),
            tracks: Vec::deserialize(&plan["tracks"]).ok().filter(|tracks: &Vec<Track>| !tracks.is_empty())?,
            chapters: Vec::deserialize(&plan["chapters"]).unwrap_or_default(),
            speed: Speed::deserialize(&plan["speed"]).ok(),
        })
    }

    pub fn length(&self) -> f64 {
        self.tracks.last().map_or(0.0, |track| track.offset + track.duration)
    }

    /// The chapter that `at` falls in. One begins with the millisecond its start falls in.
    pub fn chapter_at(&self, at: f64) -> usize {
        self.chapters.iter().rposition(|chapter| (chapter.start * 1000.0).floor() <= at * 1000.0).unwrap_or(0)
    }

    /// Its chapter `n` as an entry of the queue, from its start.
    pub fn entry(&self, n: usize, item_id: String) -> Option<Entry> {
        let Chapter { title, start, end } = self.chapters.get(n)?.clone();
        let named = Named { item_id, media: self.media.clone(), chapter: Some(n as u32), again: None };
        let is_its = |track: &&Track| {
            track.offset < end - ROUNDING && track.offset + track.duration > start + ROUNDING
        };
        let tracks: Vec<Track> = self.tracks.iter().filter(is_its).cloned().collect();
        Some(Entry {
            art: self.art.clone(),
            start_at: start,
            end_at: Some(end),
            tracks: Some(tracks).filter(|tracks| !tracks.is_empty()),
            speed: self.speed.clone(),
            ..Entry::bare(Item::new(named, title, Some(self.title.clone()), Some(end - start), self.youtube), QueueType::Spoken)
        })
    }
}

/// Where the current item is, in milliseconds, and when it was there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub ms: u64,
    pub taken_at: i64,
}

/// What a queue plays from, an album say, and what is left of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub group: String,
    /// None as in its group.
    pub from: Option<Origin>,
    pub items: Vec<Item>,
}

/// How many entries each list of a queue has besides those shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct More {
    pub user: usize,
    pub context: usize,
    pub line: usize,
}

impl More {
    pub fn all(self) -> usize {
        self.user + self.context + self.line
    }
}

/// One play from the session's history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Played {
    pub seq: i64,
    pub queue: QueueType,
    #[serde(rename = "ref")]
    pub media: Media,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<u32>,
    pub played_at: i64,
    /// Passed over, and never heard.
    #[serde(default)]
    pub skipped: bool,
    pub title: String,
    pub sub: Option<String>,
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube: Option<bool>,
}

/// After its current item a queue plays `user`, `context` and `line`, in this order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub current: Option<Item>,
    pub position: Option<Position>,
    /// What plays right after.
    pub user: Vec<Item>,
    /// What it plays from.
    pub context: Option<Context>,
    /// What is lined up after that.
    #[serde(default)]
    pub line: Vec<Item>,
    /// The show, the mix or the radio that keeps it going once all of that is played.
    #[serde(default)]
    pub going: Option<Origin>,
    /// Clear left it its current item, which nothing follows by itself until something is played or added there. An
    /// older server never says so.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cleared: bool,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub more: More,
    /// The newest of the session's plays, newest last. Both queues have the same.
    pub played: Vec<Played>,
}

/// Something of each queue.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Both<T> {
    pub music: T,
    pub spoken: T,
}

impl<T> Both<T> {
    pub fn of(&self, queue: QueueType) -> &T {
        match queue {
            QueueType::Music => &self.music,
            QueueType::Spoken => &self.spoken,
        }
    }

    pub fn of_mut(&mut self, queue: QueueType) -> &mut T {
        match queue {
            QueueType::Music => &mut self.music,
            QueueType::Spoken => &mut self.spoken,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// Whose it is, by their Auralis id.
    pub person: String,
    pub rev: i64,
    #[serde(default)]
    pub style: Style,
    /// The queue the controls drive. The other is paused.
    pub active: QueueType,
    /// The queue to go over to once the current item ends.
    pub switch_after_current: Option<QueueType>,
    /// The queue to go over to once this one has nothing left but Autoplay's picks.
    #[serde(default)]
    pub switch_at_end: Option<QueueType>,
    /// Whether music is shuffled: the album or list it plays from, or `own_shuffle` without one.
    pub shuffle: bool,
    /// What only the player keeps, as answers name it no more than `shuffle` does.
    #[serde(default)]
    pub own_shuffle: bool,
    pub repeat: Repeat,
    pub queues: Both<Queue>,
    /// What is current in each queue, ready to play. An older server leaves it out.
    #[serde(default)]
    pub currents: Both<Option<Entry>>,
    /// What plays next, in order. In an answer the first of what is queued, and once held here (`rules::received`) as
    /// much of it as is known. Then Autoplay's picks, once all of that is listed.
    pub upcoming: Vec<Entry>,
}

/// The whole thing an `add` is of. For a song tapped on its page, `refs` holds that song.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Of {
    pub kind: OfKind,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub media: Option<Media>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// Where the song was, as the page showed the thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<usize>,
    /// How the page of a show is sorted: `newest` or `oldest` first, or `random`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// What the random order of that page is made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OfKind {
    Album,
    Book,
    Show,
    List,
    Radio,
}

/// One item to add, with the id its entry gets when it is a single one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    #[serde(rename = "ref")]
    pub media: Media,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
}

/// A listen of a book or a show, by its id, or `new` for one that begins. `media` is the book, or the episode it is on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listen {
    pub id: String,
    #[serde(rename = "ref")]
    pub media: Media,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Now,
    Next,
    End,
    /// As the item's own button does.
    Default,
}

/// What a command does. Auralis's `schema/src/commands.ts` says what each means.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Told {
    Add {
        refs: Vec<Added>,
        how: How,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<Of>,
        /// Whether an album or a list goes in shuffled, and is kept so. None leaves it as it was kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shuffle: Option<bool>,
        /// Which listen of the one book or show in `refs` plays, when it is not the latest: one of its page's, or `new`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        listen: Option<String>,
    },
    Next,
    Back,
    Jump {
        item_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        again: Option<u32>,
    },
    Started(Named),
    Position {
        item_id: String,
        ms: u64,
        /// Seconds.
        listened: f64,
        paused: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back_to: Option<String>,
    },
    Remove {
        item_ids: Vec<String>,
    },
    Move {
        item_id: String,
        before: Option<String>,
    },
    Clear {
        queue: QueueType,
    },
    Switch {
        queue: QueueType,
    },
    Shuffle {
        on: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        order: Option<Vec<String>>,
    },
    Repeat {
        mode: Repeat,
    },
    /// How fast a book or a show plays from now on.
    Speed(Speed),
}

/// One change to the session, with an id of its own, so that one sent twice applies once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    /// When it happened, in milliseconds since 1970.
    pub at: i64,
    #[serde(flatten)]
    pub told: Told,
    /// The server never sees this. The log reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<Late>,
}

/// What of a command counts only once music has played by it without the server, which else knows better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Late {
    /// All of it.
    All,
    /// Whether the album or list that an `add` is of went in shuffled.
    Shuffled(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Applied,
    /// Applied by an earlier send.
    Repeated,
    /// For good, however often it is sent.
    Dropped,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Gone,
    NotFound,
    MixedKinds,
    /// A position older than one the server has, from here or from another device.
    Superseded,
    #[serde(other)]
    Unknown,
}

/// What became of a command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Became {
    pub id: String,
    pub outcome: Outcome,
    #[serde(default)]
    pub reason: Option<Reason>,
    /// What an `add` put in the queue, with the ids the server gave.
    #[serde(default)]
    pub entries: Vec<Named>,
}

/// What the server says to commands.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// None when it cannot be read here. The commands are settled all the same.
    pub session: Option<Session>,
    pub results: Vec<Became>,
}

impl Answer {
    /// None for what is no answer to commands.
    pub fn read(body: &Value) -> Option<Answer> {
        let session = Session::deserialize(&body["session"]).ok();
        Some(Answer { session, results: Vec::deserialize(&body["results"]).ok()? })
    }
}

impl Item {
    pub fn new(named: Named, title: String, sub: Option<String>, duration: Option<f64>, youtube: Option<bool>) -> Item {
        let (parent, group, asked, known) = (None, None, None, Known::default());
        Item { named, title, sub, duration, youtube, parent, group, asked, called: false, paused: false, back: false, known }
    }

    pub fn id(&self) -> &str {
        &self.named.item_id
    }

    pub fn is_same(&self, other: &Item) -> bool {
        self.named.media == other.named.media && self.named.chapter == other.named.chapter
    }

    /// Whether it came with the same thing as `other`: its group, or without one the book both are chapters of.
    pub fn is_with(&self, other: &Item) -> bool {
        let is_chapter = |item: &Item| item.group.is_none() && item.named.chapter.is_some();
        match &other.group {
            Some(_) => self.group == other.group,
            None => is_chapter(self) && is_chapter(other) && self.named.media == other.named.media,
        }
    }

    /// Whether it is the chapter right after `other`, of the same book.
    pub fn follows(&self, other: &Item) -> bool {
        let after = other.named.chapter.map(|chapter| chapter + 1);
        after.is_some() && self.named.chapter == after && self.named.media == other.named.media
    }
}

impl Entry {
    pub fn id(&self) -> &str {
        self.item.id()
    }

    /// Where it begins, and a chapter in its book.
    pub fn begins(&self) -> f64 {
        match (self.end_at, self.item.duration) {
            (Some(end), Some(length)) => (end - length).max(0.0),
            _ => 0.0,
        }
    }

    /// Where it ends, as far as it says. A length alone tells nothing of where in its book a chapter is.
    pub fn ends(&self) -> Option<f64> {
        let last = self.tracks.as_ref().and_then(|tracks| tracks.last());
        let length = self.item.duration.filter(|_| self.item.named.chapter.is_none());
        self.end_at.or(last.map(|track| track.offset + track.duration)).or(length)
    }

    /// `at`, or its start when that is outside the chapter it is.
    pub fn place(&self, at: f64) -> f64 {
        let is_in_it = self.end_at.is_none_or(|end| at >= self.begins() - ROUNDING && at < end);
        if is_in_it { at } else { self.begins() }
    }

    /// An entry that only the queue lists, which says nothing of how it plays.
    pub fn bare(item: Item, queue: QueueType) -> Entry {
        Entry { item, queue, art: None, autoplay: false, start_at: 0.0, end_at: None, tracks: None, speed: None }
    }
}

impl Queue {
    /// What it holds after its current item, in order, as far as it is shown.
    pub fn rest(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.user.iter().chain(self.context.iter().flat_map(|c| &c.items)).chain(&self.line)
    }

    pub fn plays_radio(&self) -> bool {
        self.going.as_ref().is_some_and(|going| going.kind == OriginKind::Radio)
    }

    /// Whether it has nothing after its current item.
    pub fn is_over(&self) -> bool {
        self.more.all() == 0 && self.rest().next().is_none()
    }

    pub fn holds(&self, id: &str) -> bool {
        self.rest().any(|item| item.id() == id)
    }

    pub fn is_current(&self, id: &str) -> bool {
        self.current.as_ref().is_some_and(|item| item.id() == id)
    }

    /// Its current item, or the one it was paused on, which may wait behind what was put next there.
    pub fn on(&self) -> Option<&Item> {
        self.current.as_ref().or_else(|| self.rest().find(|item| item.paused))
    }
}

impl Session {
    /// The current item of the queue the controls drive.
    pub fn current(&self) -> Option<&Item> {
        self.queues.of(self.active).current.as_ref()
    }

    /// Whether the end of what is known to follow is near, and nothing of Autoplay's is listed after it.
    pub fn lacks_more(&self) -> bool {
        let last = self.upcoming.last().map_or(self.active, |entry| entry.queue);
        if self.queues.of(last).cleared {
            return false;
        }
        let goes_round =
            self.repeat == Repeat::Queue && last == QueueType::Music && self.queues.music.more.all() == 0;
        let near = self.upcoming.len() <= FEW && !self.upcoming.iter().any(|entry| entry.autoplay);
        self.current().is_some() && near && !goes_round
    }

    /// Whether a radio keeps going the books and podcasts that play.
    pub fn plays_spoken_radio(&self) -> bool {
        self.active == QueueType::Spoken && self.queues.spoken.plays_radio()
    }

    /// Whether that has some of its picks, and is still to get the others.
    pub fn lacks_picks(&self) -> bool {
        let picks = self.upcoming.iter().filter(|entry| entry.autoplay).count();
        self.plays_spoken_radio() && picks > 0 && picks < PICKS
    }

    /// What `queue` is on as an entry, from where the person is in it.
    pub fn current_entry(&self, queue: QueueType) -> Option<Entry> {
        let of = self.queues.of(queue);
        let item = of.on()?.clone();
        let ready = self.currents.of(queue).clone().filter(|entry| entry.id() == item.id());
        let position = item.known.position.or(of.position.filter(|_| of.current.is_some()));
        let entry = match ready {
            Some(ready) => Entry { item, ..ready },
            None => Entry::bare(item, queue),
        };
        let start_at = position.map_or(entry.start_at, |p| entry.place(p.ms as f64 / 1000.0));
        Some(Entry { start_at, ..entry })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn text(file: &str) -> Value {
        serde_json::from_str(file).unwrap()
    }

    pub(crate) fn recorded_session() -> Value {
        text(include_str!("fixtures/session.json"))
    }

    pub(crate) fn recorded_answer() -> Value {
        text(include_str!("fixtures/answer.json"))
    }

    pub(crate) fn song(title: &str) -> Entry {
        let id = format!("song{title}");
        Entry {
            item: Item::new(
                Named {
                    item_id: title.into(),
                    media: Media { source: "jellyfin".into(), id: id.clone() },
                    chapter: None,
                    again: None,
                },
                title.into(),
                None,
                Some(60.0),
                None,
            ),
            queue: QueueType::Music,
            art: None,
            autoplay: false,
            start_at: 0.0,
            end_at: None,
            tracks: Some(vec![Track {
                url: format!("/api/media/jellyfin:{id}/tracks/0"),
                mime: "audio/mpeg".into(),
                duration: 60.0,
                offset: 0.0,
                title: None,
                sub: None,
            }]),
            speed: None,
        }
    }

    pub(crate) fn spoken(title: &str) -> Entry {
        Entry { queue: QueueType::Spoken, ..song(title) }
    }

    pub(crate) fn pick(title: &str) -> Entry {
        Entry { autoplay: true, ..song(title) }
    }

    fn queue_of(current: Option<Entry>, user: Vec<Entry>) -> Queue {
        Queue {
            current: current.map(|entry| entry.item),
            position: None,
            user: user.into_iter().map(|entry| entry.item).collect(),
            context: None,
            line: vec![],
            going: None,
            cleared: false,
            groups: vec![],
            more: More::default(),
            played: vec![],
        }
    }

    /// Music plays `current`, or nothing does.
    pub(crate) fn session_of(current: Option<Entry>, user: Vec<Entry>, upcoming: Vec<Entry>) -> Session {
        Session {
            person: "kara".into(),
            rev: 1,
            style: Style::Youtube,
            active: QueueType::Music,
            switch_after_current: None,
            switch_at_end: None,
            shuffle: false,
            own_shuffle: false,
            repeat: Repeat::Off,
            currents: Both { music: current.clone(), spoken: None },
            queues: Both { music: queue_of(current, user), spoken: queue_of(None, vec![]) },
            upcoming,
        }
    }

    pub(crate) fn with_spoken(mut s: Session, current: Option<Entry>, user: Vec<Entry>) -> Session {
        s.currents.spoken = current.clone();
        s.queues.spoken = queue_of(current, user);
        s
    }

    #[test]
    fn a_chapter_is_begun_from_its_start_when_the_place_is_in_another() {
        let ready = Entry { start_at: 100.0, end_at: Some(150.0), ..spoken("tale") };
        let ready = Entry { item: Item { duration: Some(50.0), ..ready.item.clone() }, ..ready };
        let mut s = with_spoken(session_of(None, vec![], vec![]), Some(ready), vec![]);
        for (ms, from) in [(20_000, 100.0), (99_980, 99.98), (120_000, 120.0), (150_000, 100.0)] {
            s.queues.spoken.position = Some(Position { ms, taken_at: 1 });
            assert_eq!(s.current_entry(QueueType::Spoken).unwrap().start_at, from);
        }
    }

    // ── What the server says ────────────────────────────────────────────────

    #[test]
    fn a_session_the_server_answered_is_read_whole() {
        let s: Session = serde_json::from_value(recorded_session()).unwrap();
        assert_eq!((s.active, s.queues.music.rest().count(), s.upcoming.len()), (QueueType::Music, 3, 13));
        assert!(s.upcoming[3].autoplay && !s.upcoming[2].autoplay);
        let music = s.currents.music.as_ref().unwrap();
        assert_eq!(Some(&music.item), s.current());
        assert!(music.tracks.as_ref().unwrap()[0].url.starts_with("/api/media/jellyfin:"));
        let book = s.currents.spoken.as_ref().unwrap();
        assert_eq!(book.item.named.chapter, Some(0));
        assert_eq!(book.end_at, Some(21.0105));
        assert_eq!(s.queues.spoken.position.unwrap().ms, 1000);
        assert!(s.queues.music.played.iter().any(|play| play.skipped));
        let music = &s.queues.music;
        let context = music.context.as_ref().unwrap();
        assert_eq!((s.style, music.user[0].asked, music.more), (Style::Auralis, Some(Put::Next), More::default()));
        assert_eq!((context.from.as_ref().unwrap().kind, context.items.len()), (OriginKind::Album, 2));
        assert!(context.items.iter().all(|item| item.group.as_ref() == Some(&context.group)));
        assert_eq!((&music.groups[0].id, &music.groups[0].from), (&context.group, &context.from));
        // Kept on disk, it reads back the same.
        let kept = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Session>(&kept).unwrap(), s);
    }

    #[test]
    fn an_answer_says_what_became_of_each_command() {
        let answer = Answer::read(&recorded_answer()).unwrap();
        assert_eq!(answer.session.unwrap().active, QueueType::Spoken);
        let became: Vec<_> = answer.results.iter().map(|r| (r.outcome, r.reason, r.entries.len())).collect();
        assert_eq!(
            became,
            [
                (Outcome::Repeated, None, 0),
                (Outcome::Repeated, None, 0),
                (Outcome::Repeated, None, 1),
                (Outcome::Dropped, Some(Reason::Gone), 0),
                (Outcome::Applied, Some(Reason::Superseded), 0),
                (Outcome::Applied, None, 1),
                (Outcome::Applied, None, 0),
            ]
        );
    }

    #[test]
    fn a_session_of_another_version_is_read_all_the_same() {
        let mut session = recorded_session();
        session.as_object_mut().unwrap().remove("currents");
        session["mood"] = json!("calm");
        session["upcoming"][0]["mood"] = json!("calm");
        let s: Session = serde_json::from_value(session.clone()).unwrap();
        assert_eq!(s.currents, Both::default());
        // A result with a word that is new here, and a session that cannot be read.
        session["active"] = json!("film");
        let body = json!({ "session": session, "results": [{ "id": "a", "outcome": "applied", "reason": "tired" }] });
        let answer = Answer::read(&body).unwrap();
        assert_eq!(answer.session, None);
        assert_eq!(answer.results[0].reason, Some(Reason::Unknown));
        assert_eq!(Answer::read(&json!({ "error": "other_person" })), None);
        assert_eq!(Answer::read(&Value::Null), None);
    }
}
