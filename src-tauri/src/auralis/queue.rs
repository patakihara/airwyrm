//! The player of Auralis's queue: it holds the session and what plays of it, and decides what comes next. `Player`
//! takes what happens, a tap, a word from the engine, an answer from the server, and gives back what to do. It
//! knows no thread, disk, network or clock: what it needs of them is asked of a `World`.
//!
//! It never waits for the server. It plays on by the rules in `rules`, and logs a command for each change. An answer
//! takes the session's place once it knows of everything done here, and never touches what plays.
//!
//! It follows Auralis's `web/src/player/store.ts`. What is the player's own of books and podcasts is in `spoken`, and
//! how it plays on without the server in `away`.

mod away;
mod downloaded;
mod spoken;

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::line::{Added, Both, Chapter, Command, Entry, Group, How, Item, Late, Listen, Media, More, Named, Of, OfKind};
use super::line::{Origin, OriginKind, Played, Position, QueueType, Repeat, Session, Skip, SkipKind, Speed, Style, Told, Track};
use super::line::Whole;
use super::plays::Play;
use super::remote::Sign;
use super::rules::{self, Block, Kind, List, Luck, Start};
use spoken::{Record, Skips};
pub use spoken::Part;

/// As many songs of a list as are held here, and as one `add` takes. Of an album or a playlist on Auralis the server
/// queues all.
const MOST_QUEUED: usize = 500;
/// How many of what was heard are remembered, for Back.
const MOST_HEARD: usize = 20;
/// Further into a song than this, in seconds, Back starts it again. A song left before it starts anew too.
const BACK_RESTARTS: f64 = 3.0;
/// Where a song counts as heard to its end, as a part of it, and how near its start it then is a second play.
const NEAR_END: f64 = 0.9;
const NEAR_START: f64 = 5.0;
/// How many seconds of listening are told at a time. On a phone each time wakes the radio, and the server waits for ten
/// minutes.
const TELL_EVERY: f64 = if cfg!(target_os = "android") { 120.0 } else { 15.0 };
/// A song heard for so many seconds since it last failed is tried as often again.
const TRIES_ANEW: f64 = 15.0;
/// The waits before a streamed song that failed is tried again. The server rests streaming for ten seconds when it
/// is refused too often.
const TRY_AGAIN: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(11)];
/// How the engine's word of its own end begins.
pub const CRASHED: &str = "Audio engine crashed";
/// So many songs in a row that fail stop the player: two are passed over, and at the third it stops.
const MOST_FAILED: usize = 3;
/// A broken file may open too. One that was heard for so many seconds is not, and the failures are counted anew.
const PLAYS_WELL: f64 = 5.0;
/// In the engine's error of such a file, which seemed to play until then.
const NO_SOUND: &str = "gave no sound";
/// The server works Autoplay's picks out after the change that called for them.
const LOOK_AGAIN: Duration = Duration::from_secs(4);
/// It has the first of an episode's radio within three seconds, and all of them within eight.
const LOOK_AGAIN_RADIO: Duration = Duration::from_secs(3);
const MOST_LOOKS: u32 = 4;
/// For how many milliseconds the server may still say what plays now. Nobody expects music to start after that.
const ANSWER_WITHIN: i64 = 30_000;

/// What the player asks of the world around it.
pub trait World: Luck {
    /// Milliseconds since 1970.
    fn now(&self) -> i64;
    /// What Auralis calls the album or playlist of `page`, when `songs` are all of it, in its order. None when it is not
    /// on Auralis, or the page has it sorted another way or only a part of it.
    fn whole(&mut self, page: &Page, songs: &[Song]) -> Option<Origin>;
    /// What plays the song `entry`. That needs no more than its `media`: only the first entries come with their tracks.
    /// None when it cannot play now.
    fn sound(&mut self, entry: &Entry) -> Option<Sound>;
    /// A song by chance of those on this device, for when nothing queued can play, and none of `but` if there is another.
    /// None too when the person has Autoplay off.
    fn any_song(&mut self, but: &[Media]) -> Option<Song>;
    /// Where the file `track` of the book or episode `media` is streamed from. None when the engine cannot play it.
    fn address(&mut self, media: &Media, track: &Track) -> Option<String>;
    /// The file `track` of the book or episode `media` on this device, if it was downloaded.
    fn file(&mut self, _media: &Media, _track: &Track) -> Option<String> {
        None
    }
    /// The book or episode `media` as it was downloaded, once all of it is on this device.
    fn downloaded(&mut self, _media: &Media) -> Option<Downloaded> {
        None
    }
    /// Has a download of `media` keep what became known of it.
    fn notes(&mut self, _media: &Media, _what: Noted) {}
}

/// What it takes to play a book or an episode without the server, but for its files.
#[derive(Clone, Debug, PartialEq)]
pub struct Downloaded {
    pub whole: Whole,
    /// Where the person was in it, as far as this device knows.
    pub place: Option<Position>,
    pub skips: Vec<Skip>,
    /// How many bytes its files have.
    pub size: u64,
}

pub enum Noted<'a> {
    Whole(&'a Whole),
    Skips(&'a [Skip]),
    /// Where the person is in it, in seconds.
    Place(f64),
    /// What is heard of it from here on counts, though nobody could say whether the person got on in it elsewhere.
    Apart,
    /// The server has the person somewhere newer, and it goes on there.
    Moved(Option<Position>),
    /// The server has the person there.
    Known(Position),
    /// Another listen of it plays from here on. The places of the one before are not to be offered in it.
    Picked,
    Speed(&'a Speed),
}

/// What the engine plays an entry from.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// A file, or an address.
    pub path: String,
    /// ReplayGain, in decibels.
    pub gain: Option<f32>,
    /// Whether it comes over the network, so that it may play when it is tried again.
    pub streamed: bool,
    /// Which part of a book or an episode it is. None for a song.
    pub part: Option<Part>,
}

impl Sound {
    /// Where in the whole item the file begins, in seconds.
    fn begins(&self) -> f64 {
        self.part.map_or(0.0, |part| part.from)
    }
}

/// A song of a list on the page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    #[serde(rename = "ref")]
    pub media: Media,
    pub title: String,
    /// Its artists.
    pub sub: Option<String>,
    /// In seconds.
    pub duration: Option<f64>,
    pub art: Option<String>,
}

/// The page that songs were tapped on, by its id in this app's own library.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum Page {
    Album(i64),
    Playlist(i64),
}

/// What a person does, on the page or a button elsewhere. As JSON: `{ "type": "jump", "id": "..." }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Tap {
    /// Plays the list `songs` from its song `from`. What a person added stays queued. With `shuffle`, all of it plays in
    /// an order by chance, and with false in its own. Without, that is as it was left for this list.
    PlayList {
        songs: Vec<Song>,
        from: usize,
        #[serde(default)]
        page: Option<Page>,
        #[serde(default)]
        shuffle: Option<bool>,
    },
    /// Plays one song, and then what is queued already. For a song heard before, say.
    PlayNow { song: Song },
    /// Plays a song, or goes on with it, and then songs like it without end.
    PlayRadio { song: Song },
    /// Plays an episode, or what comes next of a show, or goes on with it, and then episodes of shows like it without end.
    PlaySpokenRadio {
        #[serde(rename = "ref")]
        media: Media,
    },
    /// Play next.
    PlayNext {
        songs: Vec<Song>,
        #[serde(default)]
        page: Option<Page>,
    },
    /// Play last.
    AddToQueue {
        songs: Vec<Song>,
        #[serde(default)]
        page: Option<Page>,
    },
    /// Plays a book or an episode from where the person is in it, or from `from` seconds. `of` is the show whose page it
    /// was tapped on. For that show itself, the server picks the episode.
    PlayItem {
        #[serde(rename = "ref")]
        media: Media,
        #[serde(default)]
        from: Option<f64>,
        #[serde(default)]
        of: Option<Of>,
    },
    /// Plays the mix or the digest `list`, from its title or episode `start`, or from the one whose turn it is.
    PlayMix {
        list: String,
        #[serde(default)]
        start: Option<Media>,
    },
    /// Goes on with an earlier listen of a book or a show, or starts a book again.
    PlayListen {
        #[serde(rename = "ref")]
        media: Media,
        listen: Listen,
    },
    /// Queues a book, with its `chapters`, or an episode.
    QueueItem {
        item: Song,
        #[serde(default)]
        chapters: Vec<Chapter>,
        how: How,
    },
    Next,
    /// To what was heard before, or to the song's start when it is a while in.
    Back,
    /// Plays the entry `id` of a queue. `again` is the entry's own.
    Jump {
        id: String,
        #[serde(default)]
        again: Option<u32>,
    },
    Remove { ids: Vec<String> },
    /// Puts an entry right before another of its queue, or last with none. With `after`, right behind that one, at the
    /// end of the list it is in.
    Move {
        id: String,
        before: Option<String>,
        #[serde(default)]
        after: Option<String>,
    },
    /// Takes out all that follows in the queue that plays.
    Clear,
    Shuffle { on: bool },
    Repeat { mode: Repeat },
    /// Plays the other queue on, where it was paused.
    Switch { queue: QueueType },
    Play,
    Pause,
    /// Pauses, and has the engine let go of the song. It plays on from there.
    Stop,
    /// To a place in the current item, in seconds from its start. In a book that is anywhere in it.
    Seek { to: f64 },
    /// So many seconds on, or back.
    Skip { by: f64 },
    /// Whether the player pauses once the current item ends.
    StopAfterThis { on: bool },
    /// Holds `songs`, in the order they are to play in, in the place of the music queued: the first is current, paused
    /// at `at` seconds. For the queue that Audion kept from before.
    TakeList { songs: Vec<Song>, at: f64, shuffle: bool, repeat: Repeat },
    /// Audion's own queue ran out: plays what Autoplay has after the last song told of it.
    GoOn,
}

/// What happens to the player.
pub enum Event {
    /// Someone signed in, with what is kept of theirs. Without that, the server's first answer starts it.
    SignedIn { kept: Option<Box<Kept>> },
    SignedOut,
    Tap(Tap),
    /// The engine went on into what was loaded.
    Advanced { path: String },
    /// The engine came to the end of what it plays, with nothing loaded.
    Finished,
    /// The engine's error, in its own words.
    Failed { message: String },
    /// `path` broke off: its sound came to `at` seconds, though the engine's clock ran on at `speed` while the stream
    /// hung. Said just before the error.
    BrokeOff { path: String, at: f64, speed: f64 },
    /// Where the engine is in `path`, in seconds, and for how many seconds it was heard since the last of these.
    Position { path: String, at: f64, listened: f64 },
    /// The command that was to be taken back is, and the server never hears of it.
    TookBack,
    /// The server will not do these commands, by their ids. Said before the answer that this came with.
    Dropped(Vec<String>),
    /// The server's answer to commands, or to a question for the session.
    Answer {
        /// None when it could not be read.
        session: Option<Box<Session>>,
        /// The player's `changes` when the server was asked.
        asked: u64,
        /// Whether the log is empty, so that the server knows all that was done here.
        all_told: bool,
    },
    /// The server could not be asked.
    Unreached,
    /// What came of a `Plan`.
    Planned { media: Media, plan: Planned },
    /// What to pass over in this episode, as a `Plan` of it finds out too.
    /// `size` is that of the one file they are in, as another fetch of a podcast has other adverts. None when any will do.
    Skips { media: Media, skips: Vec<Skip>, size: Option<u64> },
    /// The time a `Wake` asked for has passed.
    Woken { turn: u64 },
    /// The person chose how fast a book or a show plays, whichever queue it plays in.
    PlayAt(Speed),
    /// Audion's queue does not come to play after all, and this one goes on.
    Kept,
    /// Audion's queue plays from here on. With `sounds`, what the engine plays goes on. With `clear`, none of the music
    /// that was still to come is kept.
    LetGo { sounds: bool, clear: bool },
    /// What Audion's queue has the engine play from `path`, as `Position` says it. `song` is None for what Auralis
    /// cannot name, and is not to hear of.
    Overheard { song: Option<Song>, path: String, at: f64, listened: f64, playing: bool },
    /// What was heard is not to be told any more, and none of the music queued is to stay.
    Unlearned,
}

/// The server's answer to a `Plan`.
#[derive(Clone, Debug, PartialEq)]
pub enum Planned {
    Whole(Box<Whole>),
    Unreached,
    /// It has none, and will not.
    Refused,
}

/// What to do, in this order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Play this from this second, in the place of all the engine holds. `speed` is that kept for a
    /// book or a show, once the server has said it.
    Play { sound: Sound, from: f64, speed: Option<f64> },
    /// Play the book or the episode that plays now this fast.
    Speed(f64),
    /// Have this ready to follow without a gap, in the place of what was.
    Load(Sound),
    /// Have nothing ready any more.
    Unload,
    Pause,
    Resume,
    Seek(f64),
    /// Play nothing, and hold nothing.
    Stop,
    /// Play what plays now over and over, or no longer.
    Loop(bool),
    /// Keep these for the server and send them, after all before them.
    Log(Vec<Command>),
    /// Someone hears this, as if it were left now, or it is `over`. The commands tell of the queue, this of what was
    /// heard of each song.
    Heard { play: Play, over: bool },
    /// Once the server knows all that was done here, have it open the listening record of this book or episode, and say
    /// `Planned`.
    Plan(Media),
    /// Read the session after this long, in the place of any such read still to come.
    ReadSession { after: Duration },
    /// Has this command not told after all, if it still waits here, and says `TookBack` then.
    TakeBack(String),
    /// Say `Woken` after this long.
    Wake { after: Duration, turn: u64 },
    /// Show this. None when there is no session, and so nothing of this queue to show.
    Show(Option<Box<Snapshot>>),
}

/// What the page shows of the player, whole each time. Its position is that of the moment: the page counts on from it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// The queue the controls drive. What plays is its item in `currents`.
    pub active: QueueType,
    pub style: Style,
    pub currents: Both<Option<Row>>,
    pub frames: Both<Frame>,
    /// How many items have been begun. As long as it stays, the same play goes on, though the server may have given
    /// its entry another id.
    pub begun: u64,
    /// What was heard in the active queue, newest last. `playNow` plays one again. No other tap knows their ids.
    pub heard: Vec<Row>,
    /// What plays after the current item, Autoplay's picks last. It may begin with, or lead into, the other queue.
    pub following: Vec<Row>,
    /// Music's.
    pub shuffle: bool,
    /// Music's.
    pub repeat: Repeat,
    pub stops_after_this: bool,
    pub playing: bool,
    /// It is to play, and is being opened or waits to be tried again.
    pub loading: bool,
    /// Where the current item is, in seconds from its start, and a chapter from that of its book.
    pub position: f64,
    /// The whole book or episode that plays, once the server has said it.
    pub whole: Option<Shown>,
    /// Where a chapter ends.
    pub ends: Option<f64>,
    /// How fast the current book or episode plays, whether or not it is the one that plays now.
    pub speed: Option<Speed>,
    /// The parts of the episode that plays which are passed over only once the person says so.
    pub asks: Vec<Skip>,
    /// Stays until the next tap, or until a song has ended well.
    pub notice: Option<Notice>,
}

/// What the page shows of a queue besides its entries.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Frame {
    /// What it plays from. None too when that has no name.
    pub from: Option<Origin>,
    /// The show, the mix or the radio that keeps it going.
    pub going: Option<Origin>,
    /// The whole things its entries came with, which they name by `group`.
    pub groups: Vec<Group>,
    /// How many entries each of its lists has besides those known here.
    pub more: More,
    /// How many wait in it after the item it is on.
    pub waits: usize,
    /// Of the queue that does not play: where that item is, in seconds, and in a book from the book's start.
    pub place: Option<f64>,
}

/// What the page shows of a whole book or episode.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    pub title: String,
    /// A book's author, or an episode's podcast.
    pub by: Option<String>,
    /// In seconds.
    pub length: f64,
    pub chapters: Vec<Chapter>,
}

/// What Audion's queue goes on from.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handed {
    #[serde(flatten)]
    pub shown: Snapshot,
    /// The ids of the music still to come, in the order it has when it is not shuffled.
    pub unshuffled: Vec<String>,
}

/// What the engine has of the current item as Audion's queue takes it over.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Adopted {
    /// Whether the engine has it, playing or paused.
    pub sounds: bool,
    /// Whether it ended just then.
    pub ended: bool,
    pub playing: bool,
    pub position: f64,
}

/// An item of the queue. Taps name it by its `itemId`, and a `jump` by its `again` too.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// `itemId`, `ref`, `chapter`, `again`, `title`, `sub`, `duration` and `youtube`.
    #[serde(flatten)]
    pub item: Item,
    pub queue: QueueType,
    /// `/api/media/...`. None too when only the queue names the entry.
    pub art: Option<String>,
    /// Picked by Autoplay.
    pub autoplay: bool,
    /// Which of its queue's lists it waits in. None for what does not wait, and for Autoplay's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<List>,
}

/// What the page says once.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Notice {
    /// This song could not play, the `in_a_row`th, and the next one does.
    Skipped { title: String, in_a_row: usize },
    /// So many songs in a row could not play, this one last, that the player stopped.
    Stopped { title: String, in_a_row: usize },
    /// Nothing follows this song.
    RanOut { title: String },
    /// The sound has nowhere to go, in the engine's words, and the player paused.
    NoOutput { message: String },
    /// The server could not be asked for what is to play.
    Unreached,
    /// The server is away and this song is not on this device. It stays queued while others play.
    Waits { title: String },
    /// The server is away, and of what follows this item nothing is on this device.
    Offline { title: String },
    /// The server has no such book or episode any more.
    Gone,
    /// The mix has nothing left to play, or is gone.
    MixDone,
    /// The server would not start a radio from this episode or show.
    NoRadio,
    /// This book or episode cannot play on, `for_good` when it never will here. Its place is kept.
    Halted { title: String, for_good: bool },
    /// So many seconds of this episode were passed over, up to the second `to`.
    Passed { what: SkipKind, seconds: f64, to: f64 },
}

/// What is kept of the player on the disk, for the app's next start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    session: Session,
    heard: Vec<Entry>,
    #[serde(default)]
    shuffles: HashMap<String, bool>,
    /// Of the current item, so that it goes on as the same play.
    #[serde(default)]
    hearing: Option<Hearing>,
    #[serde(default)]
    counted: bool,
    #[serde(default)]
    whole: Option<Whole>,
}

impl Kept {
    /// Without the play of its current song, which is not to be told.
    pub fn untold(self) -> Kept {
        Kept { hearing: None, counted: false, ..self }
    }

    /// Whether `id` is of a book or a podcast.
    pub fn has_spoken(&self, id: &str) -> bool {
        let spoken = &self.session.queues.spoken;
        spoken.is_current(id) || spoken.holds(id)
    }
}

/// One play of a song, from the first second heard to its end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Hearing {
    /// When it began, in milliseconds since 1970.
    at: i64,
    /// In seconds, by the clock.
    listened: f64,
    /// Whether the server counts it from the commands. It counts an entry once, however often that is heard.
    planned: bool,
}

/// The current item.
struct Now {
    entry: Entry,
    /// In seconds from the item's start.
    position: f64,
    stage: Stage,
    /// What the engine plays it from. None until it is told to.
    sound: Option<Sound>,
    /// Whether any of it was heard.
    heard: bool,
    /// None before its first second, and once it is over.
    hearing: Option<Hearing>,
    /// Whether it was heard before as this entry.
    counted: bool,
    /// Seconds listened that no command has told yet.
    untold: f64,
    /// Seconds heard since it last failed.
    well: f64,
    /// How often it was tried again.
    tries: usize,
    /// Of a book or an episode: whether its place changed since that was last told, where the engine was sent, until
    /// when it may say something else, and where a file last ended too early.
    unsaid: bool,
    aim: Option<(f64, i64)>,
    cut: Option<f64>,
    /// Whether nobody queued it: Autoplay picked it, here or on the server.
    picked: bool,
    /// Whether the engine has it still, paused, while the server is asked where it is.
    is_held: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The engine does not have it.
    Idle,
    /// The engine was told to play it.
    Opening,
    /// The engine has it, playing or paused.
    Open,
    /// It failed, and is tried again.
    Waiting,
    /// The server is to say where it is, or how it plays.
    Asking,
    /// It ended, and nothing followed.
    Ended,
}

struct Loaded {
    named: Named,
    sound: Sound,
}

/// What only the server can say, once it was asked.
struct Asked {
    what: Wanted,
    /// Whether that then plays.
    plays: bool,
    since: i64,
    looks: u32,
    /// What was chosen, until it plays.
    chosen: Option<Chosen>,
    /// Whether it is for the player's `picked`.
    picks: bool,
    /// Whether that is on already, as an episode may be whose radio was asked for. It plays on meanwhile.
    is_on: bool,
    /// Whether it came to its end since, or was to be passed over. What follows it plays then.
    is_passed: bool,
}

/// A listen, a mix or an episode's radio that the server was told to play, and has not answered for.
struct Picked {
    /// The command's.
    id: String,
    /// The book or episode it plays. None for a mix or a radio, of which only the server knows that.
    media: Option<Media>,
    /// What is said when the server will not.
    refused: Notice,
}

/// A book or episode that a person chose, from there or from where they are in it: a downloaded one, or a `listen`. Or
/// the mix or the radio that it is `of`.
#[derive(Clone, Debug, PartialEq)]
struct Chosen {
    /// None for a mix from the title whose turn it is.
    media: Option<Media>,
    from: Option<f64>,
    of: Option<Of>,
    listen: Option<Listen>,
    /// The command that told the server of it.
    told: Option<String>,
}

impl Chosen {
    fn is_mix(&self) -> bool {
        self.of.as_ref().is_some_and(|of| of.kind == OfKind::List)
    }

    fn is_radio(&self) -> bool {
        self.of.as_ref().is_some_and(|of| of.kind == OfKind::Radio)
    }

    /// Whether only the server can play it. Told late, it would take the person from where they went on since.
    fn is_the_servers(&self) -> bool {
        self.listen.is_some() || self.is_mix() || self.is_radio()
    }
}

/// A book or episode that began here where this device knew the person to be, while the server may know better.
struct Unsure {
    media: Media,
    /// Where it began, in seconds.
    from: f64,
    /// When the person was there.
    taken_at: i64,
    /// Seconds heard of it since.
    heard: f64,
}

#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    /// What follows the current item.
    Next,
    /// The item the server has gone to.
    Current,
    /// This book or episode, which a person chose. None for the one that the server picks of a show or a mix.
    Item(Option<Media>),
    /// It was given up. What the server went to meanwhile does not play.
    Nothing,
}

/// Whose a failure is.
enum Whose {
    Current,
    Loaded,
    Output,
    /// A song's that was left meanwhile.
    Other,
}

#[derive(Default)]
pub struct Player {
    session: Option<Session>,
    /// Whether Audion's own queue plays, or is about to: this one then starts nothing.
    lent: bool,
    /// Whether the server did not answer when it was last asked, or not as itself. Then only what is on this device
    /// plays, and the engine's.
    away: bool,
    /// Whether a stream failed, and the server is being asked if it is there at all.
    doubts: bool,
    /// Whether it was said that songs wait since the server went away.
    said_waits: bool,
    changes: u64,
    now: Option<Now>,
    begun: u64,
    /// Whether the current item is to play.
    playing: bool,
    loaded: Option<Loaded>,
    /// Newest last.
    heard: Vec<Entry>,
    /// Which albums and playlists are kept shuffled, of those that music has had, for when nobody can be asked.
    shuffles: HashMap<String, bool>,
    stops_after: bool,
    /// Whether the engine was told to play its song over and over.
    looping: bool,
    /// The `Speed` that the engine was last told of. None once it plays what has none.
    pace: Option<f64>,
    /// How many songs in a row failed.
    failed: usize,
    /// Whether the last tap was Back, so that a song that fails is stepped over that way.
    backwards: bool,
    /// Counts the waits, so that the end of one given up is known.
    turn: u64,
    asked: Option<Asked>,
    picked: Option<Picked>,
    /// Whether the server was not told of what is on, as it was to go to what was `picked`.
    held_back: bool,
    /// The page that the current episode was played on, while the server was not told.
    page: Option<(Media, Option<Of>)>,
    /// The player's `changes` that the server last answered with all of.
    settled: Option<u64>,
    /// The book or episode last planned, and its record.
    whole: Option<Whole>,
    record: Option<Record>,
    /// What to pass over in the episode last asked for.
    skips: Option<Skips>,
    unsure: Option<Unsure>,
    /// How often the session was read again for its picks since it changed.
    looks: u32,
    notice: Option<Notice>,
    /// Whether the position changed other than by playing.
    moved: bool,
    shown: Option<Box<Snapshot>>,
    effects: Vec<Effect>,
}

impl From<Song> for Entry {
    fn from(song: Song) -> Entry {
        let Song { media, title, sub, duration, art } = song;
        let named = Named { item_id: String::new(), media, chapter: None, again: None };
        Entry { art, ..Entry::bare(Item::new(named, title, sub, duration, None), QueueType::Music) }
    }
}

impl From<&Entry> for Song {
    fn from(entry: &Entry) -> Song {
        let Entry { item: Item { named, title, sub, duration, .. }, art, .. } = entry.clone();
        Song { media: named.media, title, sub, duration, art }
    }
}

impl From<&Entry> for Row {
    fn from(entry: &Entry) -> Row {
        let Entry { item, queue, art, autoplay, .. } = entry.clone();
        Row { item, queue, art, autoplay, list: None }
    }
}

impl From<&Played> for Entry {
    fn from(played: &Played) -> Entry {
        let Played { seq, queue, media, chapter, title, sub, duration, youtube, .. } = played.clone();
        let named = Named { item_id: format!("played-{seq}"), media, chapter, again: None };
        Entry::bare(Item::new(named, title, sub, duration, youtube), queue)
    }
}

/// Where `entry` starts. A song left within its first seconds starts anew, and so without a gap.
fn start_of(entry: &Entry) -> f64 {
    if entry.queue == QueueType::Music && entry.start_at <= BACK_RESTARTS { 0.0 } else { entry.start_at }
}

impl Now {
    fn of(entry: Entry) -> Now {
        let position = start_of(&entry);
        Now {
            entry,
            position,
            stage: Stage::Idle,
            sound: None,
            heard: false,
            hearing: None,
            counted: false,
            untold: 0.0,
            well: 0.0,
            tries: 0,
            unsaid: false,
            aim: None,
            cut: None,
            picked: false,
            is_held: false,
        }
    }

    fn named(&self) -> &Named {
        &self.entry.item.named
    }

    fn plays(&self, path: &str) -> bool {
        self.sound.as_ref().is_some_and(|sound| sound.path == path)
    }

    fn in_engine(&self) -> bool {
        matches!(self.stage, Stage::Opening | Stage::Open)
    }

    /// It was heard for `listened` seconds more, until `now`.
    fn hear(&mut self, listened: f64, now: i64) {
        (self.heard, self.unsaid) = (true, true);
        self.untold += listened;
        self.well += listened;
        if self.entry.queue == QueueType::Music {
            let hearing = self.hearing.get_or_insert_with(|| Hearing {
                at: now - (listened * 1000.0).round() as i64,
                listened: 0.0,
                planned: !std::mem::replace(&mut self.counted, true),
            });
            hearing.listened += listened;
        }
    }

    /// Of what was counted as heard, the last `seconds` were silent.
    fn unhear(&mut self, seconds: f64) {
        self.untold = (self.untold - seconds).max(0.0);
        self.well = (self.well - seconds).max(0.0);
        let Some(hearing) = &mut self.hearing else { return };
        hearing.listened -= seconds;
        if hearing.listened <= 0.0 {
            self.counted &= !hearing.planned;
            (self.hearing, self.heard) = (None, false);
        }
    }

    /// Its play, as if it were left now.
    fn play(&self) -> Option<Play> {
        let Hearing { at, listened, planned } = self.hearing?;
        Some(Play { item: self.named().media.key(), at, listened, position: self.position, planned })
    }

    /// Whether going to `position` begins it a second time, and not only winds it back.
    fn starts_over_at(&self, position: f64) -> bool {
        let near_end = self.entry.item.duration.is_some_and(|all| self.position >= all * NEAR_END);
        near_end && position < self.position && position < NEAR_START
    }
}

/// Whether the engine's error says that the song itself cannot play, however often it is tried. An error in opening
/// an address ends in the server's answer. Auralis says 404 or 422 of a song that is gone, blocked or too long, and
/// 503 while it cannot stream at all.
fn is_for_good(message: &str) -> bool {
    const SONGS_OWN: [&str; 7] = [
        "(404 Not Found)",
        "(410 Gone)",
        "(422 Unprocessable",
        "No audio track found",
        "No audio codec params",
        "Failed to create decoder",
        NO_SOUND,
    ];
    SONGS_OWN.iter().any(|own| message.contains(own))
}

/// Which of `count` songs are held here when the one at `from` is tapped, `most` of them. In order it is that one and
/// those after it. Shuffled it is that one, and of all the others some by chance.
fn held(count: usize, from: usize, most: usize, shuffle: bool, luck: &mut dyn Luck) -> Vec<usize> {
    if !shuffle {
        return (from..count).take(most).collect();
    }
    let mut others: Vec<usize> = (0..count).filter(|at| *at != from).collect();
    while others.len() >= most {
        others.swap_remove(luck.below(others.len()));
    }
    others.sort_unstable();
    others.insert(0, from);
    others
}

/// `songs` as entries of the command `id`.
fn entries_of(songs: Vec<Song>, id: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = songs.into_iter().map(Entry::from).collect();
    let ids = rules::entry_ids(id, entries.iter().map(|entry| &entry.item.named));
    entries.iter_mut().zip(ids).for_each(|(entry, id)| entry.item.named.item_id = id);
    entries
}

/// `song` as an entry of no command, which gives it an id of its own.
fn entry_of(song: Song, luck: &mut dyn Luck) -> Entry {
    let mut entry = Entry::from(song);
    entry.item.named.item_id = luck.new_id();
    entry
}

/// What music has after its current item, as far as it is known.
fn queued(session: &Session) -> Vec<String> {
    session.queues.music.rest().map(|item| item.id().to_string()).collect()
}

/// How an `add` names the whole thing `from`, of which the song at `at` was tapped.
fn of(from: &Origin, at: Option<usize>) -> Of {
    let kind = match from.kind {
        OriginKind::Playlist => OfKind::List,
        _ => OfKind::Album,
    };
    Of { kind, media: from.media.clone(), list: from.list.clone(), at, sort: None, seed: None }
}

/// What `Player::shuffles` knows an album or a playlist by.
fn key_of(from: &Origin) -> Option<String> {
    from.list.clone().or_else(|| from.media.as_ref().map(Media::key))
}

/// One command of a change, by its id.
type New = (String, Told, Option<Late>);

/// The commands of one change, and the session they make.
struct Change {
    to: Session,
    told: Vec<New>,
}

impl Change {
    fn of(session: &Session) -> Change {
        Change { to: session.clone(), told: Vec::new() }
    }

    fn tell(&mut self, told: Told, to: Session, world: &mut dyn World) {
        self.told.push((world.new_id(), told, None));
        self.to = to;
    }

    /// No music is to come, now or by Repeat.
    fn empty(&mut self, world: &mut dyn World) {
        // With nothing queued, a Clear would only keep Autoplay's picks from what plays last.
        if !self.to.queues.music.is_over() || self.to.queues.music.plays_radio() {
            let to = rules::cleared(&self.to, QueueType::Music);
            self.tell(Told::Clear { queue: QueueType::Music }, to, world);
        }
        if self.to.repeat != Repeat::Off {
            let to = rules::repeated(&self.to, Repeat::Off);
            self.tell(Told::Repeat { mode: Repeat::Off }, to, world);
        }
    }

    /// Puts in songs by themselves, as many as are held. Several are one thing, as an album is. When they play now, the
    /// first of them does.
    fn add(&mut self, mut songs: Vec<Song>, how: How, world: &mut dyn World) {
        songs.truncate(MOST_QUEUED);
        let id = world.new_id();
        let refs = songs.iter().map(|song| Added { media: song.media.clone(), item_id: None }).collect();
        // While music is shuffled, the server would start on any of them.
        let start = (how == How::Now || self.to.current().is_none()).then_some(0);
        let block = Block {
            start: start.map_or(Start::Any, Start::At),
            ..Block::loose(Kind::Song, entries_of(songs, &id))
        };
        self.to = rules::added(&self.to, how, &id, block, world.now(), world);
        self.told.push((id, Told::Add { refs, how, start, from: None, of: None, shuffle: None, listen: None }, None));
    }

    /// Plays `song`, unless music `is_on` it, and then its radio. Repeat of the whole queue would leave no room for that,
    /// and the server turns it off by itself.
    fn play_radio(&mut self, song: Song, is_on: bool, world: &mut dyn World) {
        let id = world.new_id();
        if self.to.repeat == Repeat::Queue {
            self.to = rules::repeated(&self.to, Repeat::Off);
        }
        if !is_on {
            let block = Block { start: Start::At(0), ..Block::loose(Kind::Song, entries_of(vec![song.clone()], &id)) };
            self.to = rules::added(&self.to, How::Now, &id, block, world.now(), world);
        }
        let media = Some(song.media);
        let radio = Origin { kind: OriginKind::Radio, media: media.clone(), list: None, title: Some(song.title) };
        self.to = rules::on_radio(&self.to, radio);
        let of = Some(Of { kind: OfKind::Radio, media, list: None, at: None, sort: None, seed: None });
        let told = Told::Add { refs: vec![], how: How::Now, start: None, from: None, of, shuffle: None, listen: None };
        self.told.push((id, told, None));
    }

    /// Plays the album or playlist `from`, whose songs are all `songs`, from the one at `at` on. `kept` is whether it is
    /// kept shuffled, as far as this device knows, and `shuffle` what a person says to that now. `how` is the button,
    /// any of which plays with nothing playing.
    fn play_whole(
        &mut self,
        from: Origin,
        songs: Vec<Song>,
        at: usize,
        how: How,
        shuffle: Option<bool>,
        kept: bool,
        world: &mut dyn World,
    ) {
        let id = world.new_id();
        let mixed = shuffle.unwrap_or(kept);
        let all = entries_of(songs, &id);
        let held = held(all.len(), at, MOST_QUEUED, mixed, world);
        let Named { item_id, media, .. } = all[at].item.named.clone();
        let of = Some(of(&from, Some(at)));
        let refs = vec![Added { media, item_id: Some(item_id) }];
        let told = Told::Add { refs, how, start: None, from: None, of, shuffle, listen: None };
        let entries = held.into_iter().map(|at| all[at].clone()).collect();
        let block = Block { start: Start::Tapped(0), ..Block::whole(Kind::Album, from, entries, mixed) };
        self.to = rules::added(&self.to, how, &id, block, world.now(), world);
        self.told.push((id, told, Some(Late::Shuffled(mixed))));
        if mixed {
            self.tell_order(world);
        }
    }

    /// Queues the album or playlist `from`, whose songs are all `songs`. They wait in their order here, as no command
    /// could say another. The server may keep it shuffled, and then answers so.
    fn add_whole(&mut self, from: Origin, songs: Vec<Song>, how: How, world: &mut dyn World) {
        let id = world.new_id();
        let told = Told::Add { refs: vec![], how, start: None, from: None, of: Some(of(&from, None)), shuffle: None, listen: None };
        let entries = entries_of(songs, &id).into_iter().take(MOST_QUEUED).collect();
        let block = Block::whole(Kind::Album, from, entries, false);
        self.to = rules::added(&self.to, how, &id, block, world.now(), world);
        self.told.push((id, told, Some(Late::Shuffled(false))));
    }

    /// Says in which order music plays, now that it is shuffled, unless the server gives it another at once.
    fn tell_order(&mut self, world: &mut dyn World) {
        let told = Told::Shuffle { on: true, order: Some(queued(&self.to)) };
        self.told.push((world.new_id(), told, Some(Late::All)));
    }
}

/// How fast `entry` plays. None for music, and where the server has not said.
fn pace_of(entry: &Entry) -> Option<f64> {
    entry.speed.as_ref().map(|speed| speed.rate)
}

impl Player {
    /// Takes in what happened, and says what to do about it.
    pub fn handle(&mut self, event: Event, world: &mut dyn World) -> Vec<Effect> {
        let changes = self.changes;
        let (mut answered, mut was_away) = (false, false);
        match event {
            Event::SignedIn { kept } => self.sign_in(kept, world),
            Event::SignedOut => self.sign_out(world),
            Event::Tap(tap) => self.tapped(tap, world),
            Event::Advanced { path } => self.advanced(&path, world),
            Event::Finished => self.finished(world),
            Event::Failed { message } => self.has_failed(&message, world),
            Event::Position { path, at, listened } => {
                // They come many times a second, and mostly change nothing that is shown.
                if !self.is_at(&path, at, listened, world) {
                    return std::mem::take(&mut self.effects);
                }
            }
            Event::Answer { session, asked, all_told } => {
                was_away = std::mem::take(&mut self.away);
                (self.doubts, self.said_waits) = (false, false);
                self.tells_of_chosen(world);
                if let Some(session) = session.filter(|_| all_told && asked == self.changes) {
                    self.take(*session, world);
                    answered = true;
                }
            }
            Event::TookBack => self.has_no_pick(world),
            Event::Dropped(ids) => self.is_dropped(&ids, world),
            Event::Woken { turn } => {
                if turn == self.turn && !self.lent {
                    self.has_waited(world);
                }
            }
            Event::Unreached if self.lent => self.away = true,
            Event::Unreached => self.is_unreached(world),
            Event::BrokeOff { path, at, speed } => {
                self.broke_off(&path, at, speed);
                // The error comes next, and has it shown.
                return vec![];
            }
            Event::Planned { media, plan } => self.is_planned(media, plan, world),
            Event::Skips { media, skips, size } => {
                // A file on this device that is another has its own.
                let is_of_another = size.is_some() && world.downloaded(&media).is_some_and(|kept| Some(kept.size) != size);
                if !is_of_another {
                    world.notes(&media, Noted::Skips(&skips));
                    self.has_skips(media, skips);
                }
            }
            Event::PlayAt(speed) => self.play_at(speed, world),
            Event::Kept => self.goes_on(world),
            Event::LetGo { sounds, clear } => self.let_go(sounds, clear, world),
            Event::Overheard { song, path, at, listened, playing } => {
                self.overhear(song, path, at, listened, playing, world)
            }
            Event::Unlearned => self.unlearn(world),
        }
        self.says_page(world);
        if was_away {
            self.tries_at_once(world);
        }
        if !self.lent {
            self.keep_pace();
            self.load_next(world);
        }
        if self.changes != changes {
            self.looks = 0;
        }
        if answered || self.changes != changes {
            self.look_for_picks();
        }
        self.show();
        std::mem::take(&mut self.effects)
    }

    /// Whether the server did not answer when it was last asked.
    pub fn is_away(&self) -> bool {
        self.away
    }

    /// How often the session was changed here. An answer comes with what this was when it was asked for.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// What to keep on the disk. None when there is no session.
    pub fn kept(&self, world: &dyn World) -> Option<Kept> {
        let mut session = self.session.clone()?;
        let now = self.now.as_ref().filter(|now| session.current().is_some_and(|c| c.id() == now.entry.id()));
        if let Some(now) = now {
            let ms = (now.position * 1000.0).round() as u64;
            let taken_at = self.unsure.as_ref().map_or_else(|| world.now(), |unsure| unsure.taken_at);
            // Where it only stood still, it may have been moved on elsewhere since.
            session.queues.of_mut(session.active).position.take_if(|position| position.ms != ms);
            session.queues.of_mut(session.active).position.get_or_insert(Position { ms, taken_at });
        }
        Some(Kept {
            session,
            heard: self.heard.clone(),
            shuffles: self.shuffles.clone(),
            hearing: now.and_then(|now| now.hearing),
            counted: now.is_some_and(|now| now.counted),
            whole: self.whole.clone(),
        })
    }

    /// What the page shows. None when there is no session.
    pub fn snapshot(&self) -> Option<Snapshot> {
        let session = self.session.as_ref()?;
        let row = |queue: QueueType| match &self.now {
            Some(now) if queue == session.active => Some(Row::from(&now.entry)),
            _ => session.current_entry(queue).as_ref().map(Row::from),
        };
        let heard = self.heard.iter().filter(|entry| entry.queue == session.active);
        let stage = self.now.as_ref().map(|now| now.stage);
        let lists = rules::lists_of(session);
        let following = self.line().iter().map(|entry| Row { list: lists.get(entry.id()).copied(), ..entry.into() }).collect();
        let frame = |queue: QueueType| {
            let q = session.queues.of(queue);
            Frame {
                from: q.context.as_ref().and_then(|context| context.from.clone()),
                going: q.going.clone(),
                groups: q.groups.clone(),
                more: q.more,
                waits: q.rest().filter(|item| q.current.is_some() || !item.paused).count() + q.more.all(),
                place: session.current_entry(queue).filter(|_| queue != session.active).map(|entry| entry.start_at),
            }
        };
        Some(Snapshot {
            active: session.active,
            style: session.style,
            frames: Both { music: frame(QueueType::Music), spoken: frame(QueueType::Spoken) },
            currents: Both { music: row(QueueType::Music), spoken: row(QueueType::Spoken) },
            begun: self.begun,
            heard: heard.map(Row::from).collect(),
            following,
            shuffle: session.shuffle,
            repeat: session.repeat,
            stops_after_this: self.stops_after,
            // What Audion's queue plays is not this one's to show.
            playing: self.playing && !self.lent,
            loading: !self.lent
                && (self.playing && matches!(stage, Some(Stage::Opening | Stage::Waiting | Stage::Asking))
                    || self.waits_for_item() && !(self.playing && self.asked.as_ref().is_some_and(|asked| asked.is_on))),
            position: self.now.as_ref().map_or(0.0, |now| now.position),
            whole: self.now.as_ref().and_then(|now| {
                let Whole { title, by, chapters, .. } = self.whole_of(&now.named().media)?.clone();
                Some(Shown { title, by, length: self.whole.as_ref()?.length(), chapters })
            }),
            ends: self.now.as_ref().and_then(|now| now.entry.end_at),
            speed: match self.now.as_ref().filter(|now| now.entry.queue == QueueType::Spoken) {
                Some(now) => now.entry.speed.clone(),
                None => session.current_entry(QueueType::Spoken).and_then(|entry| entry.speed),
            },
            asks: self.asks(),
            notice: self.notice.clone(),
        })
    }

    /// What is shown outside the page. None when there is nothing to play.
    pub fn sign(&self) -> Option<Sign> {
        let (session, now) = (self.session.as_ref()?, self.now.as_ref()?);
        let item = &now.entry.item;
        let whole = self.whole_of(&item.named.media);
        // A chapter is shown under its book, whose length and place are the whole book's.
        let (title, artist) = match (item.named.chapter, &item.sub) {
            (Some(_), Some(book)) => (book.clone(), Some(item.title.clone())),
            _ => (item.title.clone(), item.sub.clone()),
        };
        Some(Sign {
            media: item.named.media.clone(),
            title,
            artist,
            album: None,
            art: now.entry.art.clone(),
            duration: match item.named.chapter {
                Some(_) => whole.map(Whole::length),
                None => item.duration,
            },
            position: now.position,
            playing: self.is_to_play(),
            moves: now.stage == Stage::Open,
            shuffle: session.shuffle,
            repeat: session.repeat,
            skips_by_time: now.entry.queue == QueueType::Spoken,
            speed: 1.0,
        })
    }

    /// Whether it plays, or did as Audion's queue got the engine.
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Whether it plays, or will as soon as it can.
    pub fn is_to_play(&self) -> bool {
        self.playing || self.asked.as_ref().is_some_and(|asked| asked.plays)
    }

    fn show(&mut self) {
        let snapshot = self.snapshot().map(Box::new);
        let moved = std::mem::take(&mut self.moved);
        let same = match (&self.shown, &snapshot) {
            (Some(shown), Some(new)) => {
                !moved && **shown == Snapshot { position: shown.position, ..(**new).clone() }
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.shown = snapshot.clone();
            self.effects.push(Effect::Show(snapshot));
        }
    }

    // ── What a person does ──────────────────────────────────────────────────

    fn tapped(&mut self, tap: Tap, world: &mut dyn World) {
        let Some(session) = self.session.clone() else { return };
        self.notice = None;
        self.failed = 0;
        self.backwards = tap == Tap::Back;
        match tap {
            Tap::PlayList { songs, from, page, shuffle } => self.play_list(songs, from, page, shuffle, world),
            Tap::PlayNow { song } => self.start(world, |change, world| change.add(vec![song], How::Now, world)),
            Tap::PlayRadio { song } => self.play_radio(song, world),
            Tap::PlaySpokenRadio { media } => self.play_spoken_radio(media, world),
            Tap::PlayNext { songs, page } => self.add(songs, page, How::Next, world),
            Tap::AddToQueue { songs, page } => self.add(songs, page, How::End, world),
            Tap::PlayItem { media, from, of } => self.play_item(media, from, of, world),
            Tap::PlayMix { list, start } => self.play_mix(list, start, world),
            Tap::PlayListen { media, listen } => self.play_listen(media, listen, world),
            Tap::QueueItem { item, chapters, how } => self.queue_item(item, chapters, how, world),
            Tap::Next if self.waits_for_item() && self.asked.as_ref().is_some_and(|asked| asked.is_on) => {
                // On into the radio, once the server has it.
                self.asked.iter_mut().for_each(|asked| asked.is_passed = true);
            }
            Tap::Next => self.goes_next(world),
            Tap::Back => self.back(world),
            Tap::Jump { id, again } => {
                let playing = self.now.as_ref().map(|now| now.named().clone());
                let round = |named: &Named| named.again.unwrap_or(0);
                if playing.is_some_and(|now| now.item_id == id && again.unwrap_or(0) <= round(&now)) {
                    self.play(world);
                } else if self.go_to(&id, again, world) {
                    self.playing = true;
                    self.begin(world);
                }
            }
            Tap::Remove { mut ids } => {
                ids.retain(|id| session.queues.music.holds(id) || session.queues.spoken.holds(id));
                if let Some(to) = rules::removed(&session, &ids) {
                    self.edit(Told::Remove { item_ids: ids }, to, world);
                }
            }
            Tap::Move { id, after: Some(after), .. } => {
                if let Some((moves, to)) = rules::moved_behind(&session, &id, &after) {
                    let told = moves.map(|(id, before)| Told::Move { item_id: id, before: Some(before) });
                    self.log(told.into(), world);
                    self.hold(to);
                }
            }
            Tap::Move { id, before, after: None } => {
                if let Some(to) = rules::moved(&session, &id, before.as_deref()) {
                    self.edit(Told::Move { item_id: id, before }, to, world);
                }
            }
            Tap::Clear => {
                let queue = session.active;
                self.edit(Told::Clear { queue }, rules::cleared(&session, queue), world);
            }
            Tap::Shuffle { on } if on != session.shuffle => self.shuffle(on, world),
            Tap::Repeat { mode } if mode != session.repeat => {
                self.edit(Told::Repeat { mode }, rules::repeated(&session, mode), world);
                self.tell_loop();
            }
            Tap::Shuffle { .. } | Tap::Repeat { .. } => {}
            Tap::Switch { queue } => self.switch(queue, world),
            Tap::Play => self.play(world),
            Tap::Pause => self.pause(world),
            Tap::Stop => {
                self.pause(world);
                self.loaded = None;
                if let Some(now) = self.now.as_mut().filter(|now| now.stage != Stage::Ended) {
                    now.stage = Stage::Idle;
                }
                self.effects.push(Effect::Stop);
            }
            Tap::Seek { to } => self.seek(to, world),
            Tap::Skip { by } => {
                let at = self.now.as_ref().map_or(0.0, |now| now.position);
                self.seek(at + by, world);
            }
            Tap::StopAfterThis { on } => {
                self.stops_after = on;
                self.tell_loop();
            }
            Tap::TakeList { songs, at, shuffle, repeat } => {
                self.take_list(songs, at, shuffle, repeat, world)
            }
            Tap::GoOn => self.go_on_after_audion(world),
        }
    }

    fn goes_next(&mut self, world: &mut dyn World) {
        if self.goes_on_somehow(world) {
            self.playing = true;
            self.begin(world);
        } else if self.ends_here() {
            self.run_out(false, world);
        } else {
            self.ask(Wanted::Next, true, world);
        }
    }

    fn keeps_shuffled(&self, whole: &Origin) -> bool {
        key_of(whole).and_then(|key| self.shuffles.get(&key)).copied().unwrap_or(false)
    }

    /// Takes in which of the albums and playlists that music has are kept shuffled.
    fn note_shuffles(&mut self) {
        let groups = self.session.iter().flat_map(|session| &session.queues.music.groups);
        self.shuffles.extend(groups.filter_map(|group| Some((key_of(group.from.as_ref()?)?, group.shuffled))));
    }

    /// Plays what `change` puts in now.
    fn start(&mut self, world: &mut dyn World, change: impl FnOnce(&mut Change, &mut dyn World)) {
        self.say_position(true, world);
        let Some(session) = &self.session else { return };
        let mut made = Change::of(session);
        change(&mut made, world);
        self.log_as(made.told, world);
        self.go(made.to);
        self.playing = true;
        self.begin(world);
    }

    fn play_list(
        &mut self,
        songs: Vec<Song>,
        from: usize,
        page: Option<Page>,
        shuffle: Option<bool>,
        world: &mut dyn World,
    ) {
        if from >= songs.len() {
            return;
        }
        if let Some(whole) = page.and_then(|page| world.whole(&page, &songs)) {
            let kept = self.keeps_shuffled(&whole);
            return self.start(world, |change, world| change.play_whole(whole, songs, from, How::Now, shuffle, kept, world));
        }
        self.start(world, |change, world| {
            let mixed = shuffle.unwrap_or(change.to.own_shuffle);
            let held = held(songs.len(), from, MOST_QUEUED, mixed, world);
            let is_lone = held.len() == 1;
            change.add(held.into_iter().map(|at| songs[at].clone()).collect(), How::Now, world);
            match shuffle.filter(|on| *on != change.to.shuffle) {
                Some(true) => {
                    let to = rules::shuffled(&change.to, None, world);
                    change.tell(Told::Shuffle { on: true, order: Some(queued(&to)) }, to, world);
                }
                Some(false) => {
                    let to = rules::in_order(&change.to);
                    change.tell(Told::Shuffle { on: false, order: None }, to, world);
                }
                // The server mixes them too while music is shuffled.
                None if change.to.shuffle && !is_lone => change.tell_order(world),
                None => {}
            }
        });
    }

    /// Which songs its radio plays only the server knows.
    fn play_radio(&mut self, song: Song, world: &mut dyn World) {
        let Some(session) = &self.session else { return };
        let is_on = session.queues.music.current.as_ref().is_some_and(|item| item.named.media == song.media);
        if !is_on {
            return self.start(world, |change, world| change.play_radio(song, false, world));
        }
        self.switch(QueueType::Music, world);
        let Some(session) = &self.session else { return };
        let mut change = Change::of(session);
        change.play_radio(song, true, world);
        self.log_as(change.told, world);
        self.hold(change.to);
        if self.waits_for_item() {
            // The book or episode chosen before is not to play any more.
            self.asked = None;
        }
        if let Some(now) = self.now.as_mut().filter(|now| now.stage == Stage::Ended) {
            // Once more, and not on with what follows.
            self.asked = None;
            now.position = 0.0;
            self.begun += 1;
            self.playing = true;
            return self.begin(world);
        }
        self.play(world);
    }

    /// Queues `songs` right after what plays, or last. With nothing playing, they play.
    fn add(&mut self, songs: Vec<Song>, page: Option<Page>, how: How, world: &mut dyn World) {
        if songs.is_empty() {
            return;
        }
        let whole = page.and_then(|page| world.whole(&page, &songs));
        if self.now.is_none() {
            let kept = whole.as_ref().is_some_and(|whole| self.keeps_shuffled(whole));
            return self.start(world, |change, world| {
                let how = if change.to.current().is_some() { How::Now } else { how };
                match whole {
                    Some(whole) => change.play_whole(whole, songs, 0, how, None, kept, world),
                    None => change.add(songs, how, world),
                }
            });
        }
        let Some(session) = &self.session else { return };
        let mut change = Change::of(session);
        if let Some(whole) = whole {
            change.add_whole(whole, songs, how, world);
        } else {
            let mixes = how == How::End && songs.len() > 1 && change.to.own_shuffle && change.to.style != Style::Auralis;
            change.add(songs, how, world);
            if mixes {
                // The server mixes them among themselves.
                change.tell_order(world);
            }
        }
        self.log_as(change.told, world);
        self.hold(change.to);
    }

    fn shuffle(&mut self, on: bool, world: &mut dyn World) {
        let Some(session) = &self.session else { return };
        // The order it was in, the server knows.
        let to = if on { rules::shuffled(session, None, world) } else { rules::in_order(session) };
        let order = on.then(|| queued(&to));
        self.edit(Told::Shuffle { on, order }, to, world);
    }

    fn switch(&mut self, queue: QueueType, world: &mut dyn World) {
        if self.session.as_ref().is_none_or(|session| session.active == queue) {
            return;
        }
        self.say_position(true, world);
        let Some(to) = self.session.as_ref().map(|session| rules::switched(session, queue)) else { return };
        self.log(vec![Told::Switch { queue }], world);
        self.go(to);
        self.playing = true;
        let has_none = self.now.is_none();
        self.begin_where_it_was_left(world);
        if has_none {
            // Only the server can pick what an empty queue plays.
            self.ask(Wanted::Current, true, world);
        }
    }

    fn back(&mut self, world: &mut dyn World) {
        if self.goes_back_in_it(world) {
            self.play(world);
        } else if self.now.as_ref().is_some_and(|now| {
            now.entry.queue == QueueType::Music && now.position > BACK_RESTARTS
        }) {
            self.seek(0.0, world);
        } else if self.go_back(world) {
            self.playing = true;
            self.begin(world);
        } else if self.away {
            // Nobody can say what was before it.
            self.seek(0.0, world);
            self.play(world);
        } else {
            self.say_position(true, world);
            self.log(vec![Told::Back], world);
            self.changes += 1;
            self.ask(Wanted::Current, true, world);
        }
    }

    fn play(&mut self, world: &mut dyn World) {
        if let Some(asked) = &mut self.asked {
            asked.plays = true;
        }
        match self.now.as_ref().map(|now| now.stage) {
            None => {
                if self.go_on(world) {
                    self.playing = true;
                    self.begin(world);
                }
            }
            // On with what was queued since it ended, or once more.
            Some(Stage::Ended) => {
                self.asked = None;
                let goes_on = self.goes_on_somehow(world);
                if !goes_on && self.away && !self.ahead().is_empty() {
                    // It may be there again.
                    return self.ask(Wanted::Next, true, world);
                }
                if !goes_on {
                    self.begun += 1;
                    let ends_here = self.ends_here();
                    let spoken = self.now.as_ref().filter(|now| now.entry.queue == QueueType::Spoken);
                    // After a Clear the chapter that ended is all there is of the book.
                    let from = |now: &Now| if ends_here { spoken::left_at(&now.entry, now.position) } else { 0.0 };
                    if let Some(from) = spoken.map(from) {
                        self.seek_to(from, world);
                    }
                }
                self.playing = true;
                self.begin(world);
            }
            Some(Stage::Idle) => {
                self.playing = true;
                self.begin_where_it_was_left(world);
            }
            Some(_) if !self.playing && self.is_long_paused(world) => {
                self.playing = true;
                self.begin_where_it_was_left(world);
            }
            Some(_) if !self.playing => {
                self.playing = true;
                self.effects.push(Effect::Resume);
            }
            Some(_) => {}
        }
    }

    fn pause(&mut self, world: &mut dyn World) {
        if let Some(asked) = &mut self.asked {
            asked.plays = false;
        }
        if !std::mem::take(&mut self.playing) {
            return;
        }
        let Some(now) = &mut self.now else { return };
        if now.in_engine() {
            self.effects.push(Effect::Pause);
        } else if std::mem::take(&mut now.is_held) {
            now.stage = Stage::Open;
        } else {
            now.stage = Stage::Idle;
            now.tries = 0;
        }
        self.say_position(true, world);
    }

    fn seek(&mut self, to: f64, world: &mut dyn World) {
        let Some(now) = &self.now else { return };
        if now.entry.queue == QueueType::Spoken {
            return self.seek_to(to, world);
        }
        let to = to.clamp(0.0, now.entry.item.duration.unwrap_or(f64::MAX).max(0.0));
        if now.starts_over_at(to) {
            self.over();
        }
        let Some(now) = &mut self.now else { return };
        now.position = to;
        if now.in_engine() {
            self.effects.push(Effect::Seek(now.position));
        } else if now.stage == Stage::Ended {
            now.stage = Stage::Idle;
            self.asked = None;
        }
        self.moved = true;
        self.say_position(!self.playing, world);
    }

    // ── Audion's own queue ──────────────────────────────────────────────────

    /// Audion's queue is about to play, or plays, or no longer does. What the engine has goes on either way.
    pub fn lend(&mut self, on: bool) {
        self.lent = on;
        if on {
            // What was to play once the server answered is up to Audion's queue now.
            let goes_on = self.asked.take().is_some_and(|asked| asked.plays);
            self.playing |= goes_on;
        }
    }

    /// Whatever the engine plays is Audion's, and is to stop. What was heard last can be played on.
    pub fn take_back(&mut self) {
        (self.lent, self.playing, self.looping, self.loaded) = (false, false, false, None);
        if let Some(now) = &mut self.now {
            now.stage = Stage::Idle;
        }
    }

    /// What Audion's queue is to go on from. None when there is no session.
    pub fn handed(&self) -> Option<Handed> {
        let session = self.session.as_ref()?;
        let in_order = session.shuffle.then(|| rules::in_order(session));
        let shown = Snapshot { playing: self.playing, ..self.snapshot()? };
        Some(Handed { shown, unshuffled: queued(in_order.as_ref().unwrap_or(session)) })
    }

    pub fn adopted(&self) -> Adopted {
        let stage = self.now.as_ref().map(|now| now.stage);
        Adopted {
            sounds: stage == Some(Stage::Open),
            ended: stage == Some(Stage::Ended),
            playing: self.playing,
            position: self.now.as_ref().map_or(0.0, |now| now.position),
        }
    }

    fn goes_on(&mut self, world: &mut dyn World) {
        // What was ready to follow is not any more.
        (self.lent, self.loaded) = (false, None);
        match self.now.as_ref().map(|now| now.stage) {
            Some(Stage::Ended) if self.playing && !self.go_on(world) => self.run_out(true, world),
            Some(Stage::Ended | Stage::Idle | Stage::Waiting) if self.playing => self.begin(world),
            _ => {}
        }
    }

    fn let_go(&mut self, sounds: bool, clear: bool, world: &mut dyn World) {
        // Audion's queue goes on with music only.
        let sounds = sounds && self.now.as_ref().is_none_or(|now| now.entry.queue == QueueType::Music);
        self.say_position(!(sounds && self.playing), world);
        if let Some(session) = self.session.as_ref().filter(|_| clear) {
            let mut change = Change::of(session);
            change.empty(world);
            self.log_as(change.told, world);
            self.hold(change.to);
        }
        (self.loaded, self.notice) = (None, None);
        self.stops_after = false;
        let has = self.now.as_ref().map(|now| now.stage);
        if !sounds || has == Some(Stage::Opening) {
            self.effects.push(Effect::Stop);
        }
        if let Some(now) = self.now.as_mut().filter(|now| !sounds || !matches!(now.stage, Stage::Open | Stage::Ended)) {
            now.stage = Stage::Idle;
        }
        self.playing &= sounds;
    }

    /// Tells of a song that Audion's queue plays as of one of this queue. The one it held goes on as the same play.
    fn overhear(
        &mut self,
        song: Option<Song>,
        path: String,
        at: f64,
        listened: f64,
        playing: bool,
        world: &mut dyn World,
    ) {
        let is_told = |now: &Now| now.stage == Stage::Open;
        let same = |now: &Now| song.as_ref().is_some_and(|song| song.media == now.named().media);
        if !self.now.as_ref().is_some_and(|now| is_told(now) && same(now)) {
            if self.now.as_ref().is_some_and(is_told) {
                self.say_position(true, world);
                self.over();
                self.playing = false;
            }
            let goes_on = self.now.as_ref().is_some_and(same);
            if let Some(now) = &mut self.now {
                now.stage = Stage::Idle;
            }
            // Nothing is known of a song loaded but not yet played.
            let Some(song) = song.filter(|_| playing) else { return };
            if !goes_on {
                let entry = entry_of(song, world);
                self.tell_of(entry, world);
            }
        }
        if let Some(now) = &mut self.now {
            now.stage = Stage::Open;
            now.sound = Some(Sound { path: path.clone(), gain: None, streamed: false, part: None });
        }
        let pauses = self.playing && !playing;
        self.playing = playing;
        self.is_at(&path, at, listened, world);
        if pauses {
            self.say_position(true, world);
        }
    }

    /// Has the server go to `entry`, which plays.
    fn tell_of(&mut self, entry: Entry, world: &mut dyn World) {
        let Some(session) = &self.session else {
            // Without a session only the play is told, and no command counts it.
            self.put(Some(entry));
            if let Some(now) = &mut self.now {
                now.counted = true;
            }
            return;
        };
        let block = Block::loose(Kind::Song, vec![entry.clone()]);
        let to = rules::added(session, How::Now, "", block, world.now(), world);
        let told = if session.queues.music.cleared {
            // Only something played lets Autoplay's picks follow again. That a song started does not.
            let Named { item_id, media, .. } = entry.item.named;
            let refs = vec![Added { media, item_id: Some(item_id) }];
            Told::Add { refs, how: How::Now, start: Some(0), from: None, of: None, shuffle: None, listen: None }
        } else {
            Told::Started(entry.item.named)
        };
        self.log(vec![told], world);
        self.go(to);
    }

    fn go_on_after_audion(&mut self, world: &mut dyn World) {
        let Some(session) = &self.session else { return };
        let mut change = Change::of(session);
        if change.to.active != QueueType::Music {
            let to = rules::switched(&change.to, QueueType::Music);
            change.tell(Told::Switch { queue: QueueType::Music }, to, world);
        }
        if !change.to.queues.music.is_over() || change.to.repeat != Repeat::Off {
            change.empty(world);
        }
        let has_song = change.to.queues.music.current.is_some();
        if !change.told.is_empty() {
            self.log_as(change.told, world);
            self.hold(change.to);
        }
        if !has_song || self.ends_here() {
            self.notice = Some(Notice::RanOut { title: String::new() });
        } else if self.go_on(world) {
            self.playing = true;
            self.begin(world);
        } else {
            self.ask(Wanted::Next, true, world);
        }
    }

    fn take_list(&mut self, songs: Vec<Song>, at: f64, shuffle: bool, repeat: Repeat, world: &mut dyn World) {
        let Some(session) = self.session.as_ref().filter(|_| !songs.is_empty()) else { return };
        let mut change = Change::of(session);
        change.empty(world);
        change.add(songs, How::Now, world);
        // The server may have mixed them, whether that is known here or not.
        let to = rules::in_order(&change.to);
        change.tell(Told::Shuffle { on: false, order: None }, to, world);
        if shuffle {
            // They come in the order they are to play.
            let order = queued(&change.to);
            let to = rules::shuffled(&change.to, Some(&order), world);
            change.tell(Told::Shuffle { on: true, order: Some(order) }, to, world);
        }
        if repeat != Repeat::Off {
            let to = rules::repeated(&change.to, repeat);
            change.tell(Told::Repeat { mode: repeat }, to, world);
        }
        self.log_as(change.told, world);
        self.go(change.to);
        self.playing = false;
        if let Some(now) = &mut self.now {
            now.position = at;
        }
    }

    fn unlearn(&mut self, world: &mut dyn World) {
        if let Some(now) = &mut self.now {
            (now.hearing, now.counted, now.heard, now.untold) = (None, false, false, 0.0);
        }
        self.heard.clear();
        let Some(session) = &self.session else { return };
        let to = rules::cleared(session, QueueType::Music);
        self.edit(Told::Clear { queue: QueueType::Music }, to, world);
    }

    // ── What the engine says ────────────────────────────────────────────────

    /// The engine has the current item.
    fn opened(&mut self) {
        if let Some(now) = self.now.as_mut().filter(|now| now.stage == Stage::Opening) {
            now.stage = Stage::Open;
            // The engine keeps it to the song it was told it of.
            if self.loops() || self.looping {
                self.looping = self.loops();
                self.effects.push(Effect::Loop(self.looping));
            }
        }
    }

    /// Whether that shows anything new.
    fn is_at(&mut self, path: &str, at: f64, listened: f64, world: &mut dyn World) -> bool {
        let Some(now) = self.now.as_mut().filter(|now| now.in_engine() && now.plays(path)) else { return false };
        let at = at + now.sound.as_ref().map_or(0.0, Sound::begins);
        if now.is_before_seek(at, world.now()) {
            // Its file is open all the same, and may end right here when the seek was past its end.
            let opens = now.stage == Stage::Opening;
            self.opened();
            return opens;
        }
        // The engine begins a song that repeats again by itself.
        let repeats = now.starts_over_at(at);
        if repeats {
            self.over();
            self.moved = true;
        }
        let Some(now) = &mut self.now else { return false };
        let opens = now.stage == Stage::Opening;
        now.position = at;
        if listened > 0.0 {
            now.hear(listened, world.now());
        }
        let untold = now.untold;
        self.hears_unsure(listened, world);
        if untold >= TELL_EVERY {
            self.say_position(!self.playing, world);
        }
        self.opened();
        if listened > 0.0 {
            self.keeps_record(world);
        }
        let ends = !self.lent && self.now.as_ref().is_some_and(Now::is_past_chapter);
        if ends {
            self.chapter_ends(world);
        }
        let passes = listened > 0.0 && !self.lent && self.passes_over(world);
        opens || ends || repeats || passes
    }

    fn broke_off(&mut self, path: &str, at: f64, speed: f64) {
        let Some(now) = self.now.as_mut().filter(|now| now.in_engine() && now.plays(path)) else { return };
        let at = at + now.sound.as_ref().map_or(0.0, Sound::begins);
        now.unhear(((now.position - at) / speed).max(0.0));
        (now.position, now.aim, now.unsaid) = (at, None, true);
        self.moved = true;
        // The error is of this song, however soon it failed.
        now.stage = Stage::Open;
    }

    fn advanced(&mut self, path: &str, world: &mut dyn World) {
        // Told to play something else meanwhile, the engine does that next.
        if self.now.as_ref().is_none_or(|now| now.stage != Stage::Open) {
            return;
        }
        let Some(next) = self.loaded.take().filter(|next| next.sound.path == path) else {
            // What was loaded had changed at that very moment. The right one is started.
            return self.finished(world);
        };
        let Some(now) = &mut self.now else { return };
        if let Some(part) = now.sound.as_ref().and_then(|sound| sound.part) {
            (now.position, now.unsaid) = (part.to, true);
            // One chapter, or an episode, across two files.
            if *now.named() == next.named {
                now.sound = Some(next.sound);
                return;
            }
        }
        let Some(entry) = self.ahead().into_iter().find(|entry| entry.item.named == next.named) else {
            return self.finished(world);
        };
        self.ended_well();
        if !self.goes_to(&entry, world) {
            return self.finished(world);
        }
        if let Some(now) = &mut self.now {
            now.stage = Stage::Opening;
            now.sound = Some(next.sound);
        }
        self.opened();
    }

    fn finished(&mut self, world: &mut dyn World) {
        if self.now.as_ref().is_none_or(|now| now.stage != Stage::Open) {
            return;
        }
        if let Some(part) = self.now.as_ref().and_then(|now| now.sound.as_ref()?.part) {
            if !self.is_over_with(part, world) {
                return;
            }
        }
        self.ended_well();
        if self.waits_for_item() {
            // What a person chose is about to play.
            self.stops_after = false;
            self.say_position(true, world);
            self.over();
            (self.playing, self.loaded) = (false, None);
            if let Some(now) = &mut self.now {
                now.stage = Stage::Ended;
            }
            self.asked.iter_mut().for_each(|asked| asked.is_passed = asked.is_on);
            return self.effects.push(Effect::Stop);
        }
        if self.lent {
            // Audion's queue goes on from here.
            self.say_position(true, world);
            self.over();
            if let Some(now) = &mut self.now {
                (now.stage, now.position) = (Stage::Ended, 0.0);
            }
            return;
        }
        let stops = std::mem::take(&mut self.stops_after);
        if stops {
            self.playing = false;
        }
        if self.loops() {
            self.say_position(!self.playing, world);
            self.over();
            if let Some(now) = &mut self.now {
                now.position = 0.0;
            }
            self.moved = true;
            self.begin(world);
        } else if self.go_on(world) {
            self.begin(world);
        } else {
            self.run_out(!stops, world);
        }
    }

    fn ended_well(&mut self) {
        if self.now.as_ref().is_some_and(|now| now.well >= PLAYS_WELL) {
            self.failed = 0;
        }
        self.backwards = false;
        self.notice = None;
    }

    /// Whether a Clear left nothing to play after the current item.
    pub(super) fn ends_here(&self) -> bool {
        let is_cleared = self.session.as_ref().is_some_and(|session| session.queues.of(session.active).cleared);
        is_cleared && self.line().is_empty()
    }

    /// The current item is over and nothing follows it, unless the server still has something. After a Clear it was to
    /// stop here, and nobody is asked or told.
    fn run_out(&mut self, goes_on: bool, world: &mut dyn World) {
        if goes_on && self.away && self.plays_any(world) {
            self.playing = true;
            return self.begin(world);
        }
        self.say_position(true, world);
        self.over();
        self.playing = false;
        self.loaded = None;
        if let Some(now) = &mut self.now {
            now.stage = Stage::Ended;
            if now.entry.queue == QueueType::Music {
                now.position = 0.0;
            }
        }
        self.effects.push(Effect::Stop);
        if self.ends_here() {
            self.asked = None;
        } else if goes_on && self.away {
            self.asked = None;
            self.notice = Some(Notice::Offline { title: self.title() });
        } else {
            self.ask(Wanted::Next, goes_on, world);
        }
    }

    /// The error names the path when a sound could not be opened, and begins with "Stream" when one broke off. Any
    /// other is of what the sound goes to, or of the engine itself.
    fn whose(&self, message: &str) -> Whose {
        let Some(now) = &self.now else { return Whose::Other };
        // Whatever it had is gone, and its words may be of anything.
        if message.starts_with(CRASHED) {
            return if now.in_engine() { Whose::Output } else { Whose::Other };
        }
        let names = |sound: &Sound| message.contains(&sound.path);
        let names_a_path = message.contains(['/', '\\']);
        match now.stage {
            Stage::Opening if now.sound.as_ref().is_some_and(names) => Whose::Current,
            Stage::Opening | Stage::Open if !names_a_path && !message.starts_with("Stream ") => Whose::Output,
            Stage::Open if self.loaded.as_ref().is_some_and(|loaded| names(&loaded.sound)) => Whose::Loaded,
            Stage::Open if message.starts_with("Stream ") || now.sound.as_ref().is_some_and(names) => Whose::Current,
            _ => Whose::Other,
        }
    }

    fn has_failed(&mut self, message: &str, world: &mut dyn World) {
        match self.whose(message) {
            Whose::Other => {}
            Whose::Current | Whose::Output if self.lent => {
                // Audion's queue tries it in its own way.
                self.effects.push(Effect::Stop);
                if let Some(now) = &mut self.now {
                    now.stage = Stage::Idle;
                }
            }
            Whose::Loaded => {
                // The engine says so only once the song before it is over. It plays as if it had not been loaded.
                self.loaded = None;
                self.finished(world);
            }
            Whose::Output => {
                // The engine may have let go of the song. It is given it anew when it is to play.
                self.say_position(true, world);
                (self.playing, self.loaded) = (false, None);
                if let Some(now) = &mut self.now {
                    now.stage = Stage::Idle;
                }
                self.notice = Some(Notice::NoOutput { message: message.into() });
                self.effects.push(Effect::Stop);
            }
            Whose::Current => {
                self.loaded = None;
                self.effects.push(Effect::Stop);
                let waits = self.waits_to_try();
                let Some(now) = &mut self.now else { return };
                if now.well >= PLAYS_WELL && !message.contains(NO_SOUND) {
                    self.failed = 0;
                }
                if now.well >= TRIES_ANEW {
                    now.tries = 0;
                }
                let may_play = now.sound.as_ref().is_some_and(|sound| sound.streamed) && !is_for_good(message);
                let is_music = now.entry.queue == QueueType::Music;
                let gives_up = now.tries >= waits.len() && self.doubts;
                if may_play && is_music && self.playing && (self.away || gives_up) {
                    // With no word from the server in all that time, it is as good as away.
                    self.away = true;
                    return self.leaves_it_queued(world);
                }
                let Some(after) = waits.get(now.tries).filter(|_| may_play) else {
                    if now.entry.queue == QueueType::Spoken && may_play {
                        return self.halt(Notice::Halted { title: self.title(), for_good: false }, world);
                    }
                    return self.step_over(world);
                };
                if !self.playing {
                    // It is tried again when it is to play.
                    now.stage = Stage::Idle;
                    return;
                }
                now.stage = Stage::Waiting;
                now.tries += 1;
                now.well = 0.0;
                self.turn += 1;
                self.effects.push(Effect::Wake { after: *after, turn: self.turn });
                if !self.away && !self.doubts {
                    // Is it the song, or is nothing there?
                    self.doubts = true;
                    self.effects.push(Effect::ReadSession { after: Duration::ZERO });
                }
            }
        }
    }

    /// Goes on from the current item, which cannot play.
    fn step_over(&mut self, world: &mut dyn World) {
        if self.now.as_ref().is_some_and(|now| now.named().chapter.is_some()) {
            // The next chapter is no better, and the book's place would be lost.
            return self.halt(Notice::Halted { title: self.title(), for_good: true }, world);
        }
        self.failed += 1;
        let (title, in_a_row) = (self.title(), self.failed);
        if in_a_row >= MOST_FAILED {
            self.notice = Some(Notice::Stopped { title, in_a_row });
            self.playing = false;
            self.say_position(true, world);
            if let Some(now) = &mut self.now {
                now.stage = Stage::Idle;
                now.tries = 0;
            }
            return self.effects.push(Effect::Stop);
        }
        self.notice = Some(Notice::Skipped { title, in_a_row });
        if (self.backwards && self.go_back(world)) || self.go_on(world) {
            self.begin(world);
        } else {
            self.run_out(self.playing, world);
        }
    }

    fn title(&self) -> String {
        self.now.as_ref().map_or_else(String::new, |now| now.entry.item.title.clone())
    }

    // ── What the server says ────────────────────────────────────────────────

    /// Holds the session as the server has it. What plays goes on, whatever that says.
    fn take(&mut self, session: Session, world: &mut dyn World) {
        if self.session.is_none() {
            let played = session.queues.music.played.iter().filter(|played| !played.skipped);
            self.heard = played.map(Entry::from).collect();
        }
        let session = rules::received(session, self.session.as_ref());
        let current = session.current_entry(session.active).map(|entry| self.completed(entry));
        let place = |session: &Session| session.queues.spoken.position;
        let (theirs, ours) = (place(&session), self.session.as_ref().and_then(place));
        if let Some((theirs, spoken)) = theirs.zip(session.current_entry(QueueType::Spoken)) {
            world.notes(&spoken.item.named.media, Noted::Known(theirs));
        }
        self.session = Some(session);
        self.settled = Some(self.changes);
        self.note_shuffles();
        self.tries_record_again();
        let awaited = self.is_awaited(world);
        let is_wanted = |entry: &Entry| match self.asked.as_ref().map(|asked| &asked.what) {
            Some(Wanted::Item(Some(media))) => entry.item.named.media == *media,
            Some(Wanted::Item(None)) => entry.queue == QueueType::Spoken,
            _ => true,
        };
        let awaited = awaited && current.as_ref().is_some_and(is_wanted);
        if self.comes_to_pick(current.as_ref(), awaited, world) {
            return;
        }
        if !awaited && self.waits_for_item() {
            self.gives_up(Notice::Gone, world);
        }
        if self.finds_place(current.as_ref(), theirs, world) {
            return;
        }
        match (&mut self.now, current) {
            (Some(now), Some(current)) if now.entry.id() == current.id() => {
                now.entry = current;
                if self.waits_for_item() {
                    let is_passed = self.asked.take().is_some_and(|asked| asked.is_passed);
                    return if is_passed { self.goes_next(world) } else { self.play(world) };
                }
                self.takes_place(theirs, ours, world);
            }
            // Only the server knew what was to play.
            (_, Some(current)) if awaited => {
                self.over();
                let is_same_queue = self.now.as_ref().is_some_and(|now| now.entry.queue == current.queue);
                if is_same_queue && self.waits_for_item() {
                    self.remember_left();
                }
                self.put(Some(current));
                self.playing = self.asked.take().is_some_and(|asked| asked.plays);
                return self.begin(world);
            }
            // The engine has nothing that this could break off.
            (None | Some(Now { stage: Stage::Idle, .. }), current) => self.put(current),
            _ => {}
        }
        match self.asked.take() {
            Some(asked) if asked.what == Wanted::Next => self.next_answered(asked, world),
            // The server went back too late, and what plays goes on.
            Some(_) => self.set_right(world),
            None if self.held_back => self.set_right(world),
            None => {}
        }
    }

    /// Tells the server what plays, when it has something else.
    fn set_right(&mut self, world: &mut dyn World) {
        self.held_back = false;
        let has = self.session.as_ref().and_then(Session::current).map(Item::id);
        let now = self.now.as_ref().filter(|now| has != Some(now.entry.id())).map(|now| now.named().clone());
        if let Some(named) = now {
            self.log(vec![Told::Started(named)], world);
            self.changes += 1;
        }
    }

    /// Whether the server's current item is what a person waits for.
    fn is_awaited(&self, world: &dyn World) -> bool {
        let asked = self.asked.as_ref();
        let is_current = |asked: &Asked| matches!(asked.what, Wanted::Current | Wanted::Item(_));
        asked.is_some_and(|asked| is_current(asked) && world.now() - asked.since <= ANSWER_WITHIN)
    }

    fn next_answered(&mut self, asked: Asked, world: &mut dyn World) {
        if world.now() - asked.since > ANSWER_WITHIN || self.ends_here() {
            return;
        }
        if self.go_on(world) {
            self.playing = asked.plays;
            self.begin(world);
        } else if asked.looks < MOST_LOOKS {
            self.asked = Some(Asked { looks: asked.looks + 1, ..asked });
            self.effects.push(Effect::ReadSession { after: self.look_again() });
        } else if self.notice.is_none() {
            self.notice = Some(Notice::RanOut { title: self.title() });
        }
    }

    /// Has the server say what this device cannot know.
    fn ask(&mut self, what: Wanted, plays: bool, world: &dyn World) {
        let reads = what == Wanted::Next;
        self.asked = Some(Asked { what, plays, since: world.now(), looks: 0, chosen: None, picks: false, is_on: false, is_passed: false });
        if reads {
            self.effects.push(Effect::ReadSession { after: Duration::ZERO });
        }
    }

    /// Reads the session again when its picks are still to come.
    fn look_for_picks(&mut self) {
        let lacks = self.session.as_ref().is_some_and(|session| session.lacks_more() || session.lacks_picks());
        if lacks && self.asked.is_none() && self.looks < MOST_LOOKS {
            self.looks += 1;
            self.effects.push(Effect::ReadSession { after: self.look_again() });
        }
    }

    fn look_again(&self) -> Duration {
        let is_radio = self.session.as_ref().is_some_and(Session::plays_spoken_radio);
        if is_radio { LOOK_AGAIN_RADIO } else { LOOK_AGAIN }
    }

    fn sign_in(&mut self, kept: Option<Box<Kept>>, world: &mut dyn World) {
        self.sign_out(world);
        let Some(Kept { session, heard, shuffles, hearing, counted, whole }) = kept.map(|kept| *kept) else { return };
        self.put(session.current_entry(session.active));
        if let Some(now) = &mut self.now {
            (now.heard, now.hearing, now.counted) = (hearing.is_some(), hearing, counted);
        }
        (self.session, self.heard, self.shuffles, self.whole) = (Some(session), heard, shuffles, whole);
    }

    /// Lets go of everything. What was heard is logged first, for whom it was.
    fn sign_out(&mut self, world: &mut dyn World) {
        self.say_position(true, world);
        if self.now.is_some() {
            self.effects.push(Effect::Stop);
        }
        *self = Player {
            lent: self.lent,
            changes: self.changes + 1,
            begun: self.begun,
            turn: self.turn,
            looping: self.looping,
            shown: self.shown.take(),
            effects: std::mem::take(&mut self.effects),
            ..Player::default()
        };
    }

    // ── From one item to another ────────────────────────────────────────────

    /// What follows the current item.
    fn line(&self) -> Vec<Entry> {
        let Some(session) = &self.session else { return vec![] };
        let mut line = session.upcoming.clone();
        // The server may not know yet that the current item plays, and have it next.
        let now = self.now.as_ref().map(Now::named).filter(|now| session.current().is_none_or(|c| c.named != **now));
        if let Some(at) = now.and_then(|now| line.iter().position(|entry| entry.item.named == *now)) {
            line.drain(..=at);
        }
        line
    }

    /// The first of what follows that can play, and how many before it cannot.
    fn next(&self, world: &mut dyn World) -> Option<(usize, Entry, Option<Sound>)> {
        let mut ahead = self.ahead().into_iter().enumerate();
        ahead.find_map(|(at, entry)| {
            let sound = self.sound(&entry, start_of(&entry), world);
            let plays = match &sound {
                Some(sound) => self.is_there(&entry, sound),
                None => self.awaits(&entry) && !self.away,
            };
            plays.then_some((at, entry, sound))
        })
    }

    /// Goes on to what follows. False when nothing does that can play.
    fn go_on(&mut self, world: &mut dyn World) -> bool {
        let Some((passed, entry, _)) = self.next(world) else { return false };
        if passed > 0 && self.notice.is_none() && !self.away {
            let title = self.line().swap_remove(0).item.title;
            self.notice = Some(Notice::Skipped { title, in_a_row: passed });
        }
        self.goes_to(&entry, world)
    }

    /// Goes to `entry`, one of those `ahead`. While the server is away, what is passed over on the way stays queued.
    fn goes_to(&mut self, entry: &Entry, world: &mut dyn World) -> bool {
        let is_first = self.ahead().first().is_some_and(|first| first.item.named == entry.item.named);
        let went = if self.away && !is_first {
            self.goes_past(entry, world)
        } else {
            self.go_to(entry.id(), entry.item.named.again, world)
        };
        if let Some(now) = self.now.as_mut().filter(|_| went) {
            now.picked = entry.autoplay;
        }
        went
    }

    /// Goes to the entry `id`, wherever it is queued. False when it is nowhere. Past others to a later chapter of the
    /// book that plays, it is told as a jump, since that chapter only started would be a seek, which passes over nothing.
    fn go_to(&mut self, id: &str, again: Option<u32>, world: &mut dyn World) -> bool {
        let jumped = |player: &Player| player.session.as_ref().and_then(|s| rules::jumped(s, id, again));
        if jumped(self).is_none() {
            return false;
        }
        let is_first = self.line().first().is_some_and(|first| first.id() == id);
        let book = self.now.as_ref().map(Now::named).filter(|now| now.chapter.is_some()).map(|now| now.media.clone());
        // What it leaves may only be paused, and keeps its place.
        self.say_position(true, world);
        let to = jumped(self);
        let Some((to, named)) = to.and_then(|to| to.current().map(|c| c.named.clone()).map(|named| (to, named)))
        else {
            return false;
        };
        let is_jump = !is_first && book.as_ref() == Some(&named.media);
        let unsure = self.unsure.take_if(|unsure| is_jump || unsure.media == named.media);
        if unsure.is_some() && !is_jump {
            // On into the next chapter from where it began here. What is told of that waits as its place does.
            self.unsure = unsure;
        } else {
            // The server may be in another chapter, from which it knows no way to this one.
            let is_known = is_jump && unsure.is_none();
            let told = if is_known { Told::Jump { item_id: named.item_id, again } } else { Told::Started(named) };
            self.log(vec![told], world);
        }
        self.go(to);
        true
    }

    /// Goes back to what was heard before. False when nothing is remembered that can play.
    fn go_back(&mut self, world: &mut dyn World) -> bool {
        let is_away = self.away;
        let can_play = |entry: &&Entry| {
            entry.queue == QueueType::Spoken || world.sound(entry).is_some_and(|sound| !(is_away && sound.streamed))
        };
        let Some(before) = self.heard.last().filter(can_play).cloned() else { return false };
        self.say_position(true, world);
        let Some(session) = &self.session else { return false };
        let mut entry = before;
        entry.item.named = Named { item_id: world.new_id(), again: None, ..entry.item.named };
        let named = entry.item.named.clone();
        let to = rules::gone_back(session, entry);
        self.heard.pop();
        // The server's Back gives the entry an id of its own. `started` names it.
        self.log(vec![Told::Back, Told::Started(named)], world);
        // What it leaves plays next, and is not behind it.
        self.over();
        self.now = None;
        self.go(to);
        true
    }

    /// Holds `to`, and has its current item for `begin` to play. The one before is remembered if it is over.
    fn go(&mut self, to: Session) {
        self.over();
        let next = to.current_entry(to.active);
        // From chapter to chapter of a book, it is the same play.
        let chapter = |entry: &Entry| entry.item.named.chapter.map(|_| entry.item.named.media.clone());
        let book = self.now.as_ref().and_then(|now| chapter(&now.entry));
        let goes_on = book.is_some() && book == next.as_ref().and_then(chapter);
        if goes_on {
            self.begun -= 1;
            self.now = None;
        } else if self.now.as_ref().is_some_and(|left| {
            to.queues.of(left.entry.queue).current.as_ref().is_none_or(|current| current.named != *left.named())
        }) {
            self.remember_left();
        }
        self.put(next);
        self.asked = None;
        self.hold(to);
    }

    /// Lets go of the current item, which Back goes to if it was heard.
    fn remember_left(&mut self) {
        let Some(left) = self.now.take().filter(|left| left.heard) else { return };
        let start_at = if left.entry.queue == QueueType::Music { 0.0 } else { spoken::left_at(&left.entry, left.position) };
        self.heard.push(Entry { start_at, autoplay: false, ..left.entry });
        self.heard.drain(..self.heard.len().saturating_sub(MOST_HEARD));
    }

    /// Has `entry` for the current item, not yet played.
    fn put(&mut self, entry: Option<Entry>) {
        self.over();
        self.unsure.take_if(|unsure| entry.as_ref().is_none_or(|entry| entry.item.named.media != unsure.media));
        self.begun += u64::from(entry.is_some());
        self.now = entry.map(|entry| Now::of(self.completed(entry)));
    }

    /// Has the engine play the current item, from where it is. Paused, the engine gets it only once it is to play.
    fn begin(&mut self, world: &mut dyn World) {
        self.loaded = None;
        if let Some(now) = &mut self.now {
            now.is_held = false;
        }
        let playing = self.playing;
        let Some(now) = self.now.as_ref().filter(|_| playing) else {
            self.playing = false;
            if let Some(now) = &mut self.now {
                now.stage = Stage::Idle;
            }
            return self.effects.push(Effect::Stop);
        };
        if now.entry.queue == QueueType::Spoken {
            self.knows_download(world);
        }
        let Some((entry, at)) = self.now.as_ref().map(|now| (now.entry.clone(), now.position)) else { return };
        let sound = self.sound(&entry, at, world);
        let awaits = sound.is_none() && self.awaits(&entry);
        let Some(now) = &mut self.now else { return };
        if awaits {
            now.stage = Stage::Asking;
            return self.asks_for_it(Duration::from_millis(ANSWER_WITHIN as u64));
        }
        let Some(sound) = sound else { return self.step_over(world) };
        now.stage = Stage::Opening;
        now.sound = Some(sound.clone());
        let from = (at - sound.begins()).max(0.0);
        self.pace = pace_of(&entry);
        self.effects.push(Effect::Play { sound, from, speed: self.pace });
    }

    /// Has the engine load what follows, as long as the current item is to end in it.
    fn load_next(&mut self, world: &mut dyn World) {
        let Some(now) = self.now.as_ref().filter(|now| now.stage == Stage::Open) else { return };
        let next = if self.waits_for_item() {
            None
        } else if now.entry.queue == QueueType::Spoken {
            self.follows(world)
        } else if self.loops() || self.stops_after {
            None
        } else {
            // The engine goes on into the start of a sound only, and plays what is spoken in a way of its own.
            let next = self.next(world).filter(|(_, e, _)| e.queue == QueueType::Music && start_of(e) == 0.0);
            next.and_then(|(_, entry, sound)| Some((entry.item.named, sound?)))
        };
        match next {
            None => {
                if self.loaded.take().is_some() {
                    self.effects.push(Effect::Unload);
                }
            }
            Some((named, sound)) => {
                if self.loaded.as_ref().is_none_or(|loaded| loaded.sound != sound) {
                    self.effects.push(Effect::Load(sound.clone()));
                }
                self.loaded = Some(Loaded { named, sound });
            }
        }
    }

    /// Keeps the person's speed for a book or a show, whichever queue plays it.
    fn play_at(&mut self, speed: Speed, world: &mut dyn World) {
        world.notes(&speed.of, Noted::Speed(&speed));
        if let Some(whole) = &mut self.whole {
            rules::set_speed(&mut whole.speed, &speed);
        }
        let now = self.now.iter_mut().map(|now| &mut now.entry);
        now.chain(&mut self.heard).for_each(|entry| rules::set_speed(&mut entry.speed, &speed));
        if let Some(session) = &self.session {
            let to = rules::at_speed(session, &speed);
            self.hold(to);
        }
        self.log(vec![Told::Speed(speed)], world);
    }

    /// Has the engine play at the current item's speed. That may have been chosen on another device, or be another
    /// show's, as one episode goes on into the next.
    fn keep_pace(&mut self) {
        let Some(now) = self.now.as_ref().filter(|now| now.in_engine()) else { return };
        let pace = pace_of(&now.entry);
        if pace == self.pace {
            return;
        }
        self.pace = pace;
        self.effects.extend(pace.map(Effect::Speed));
    }

    /// Whether the current song plays over and over. The engine does that by itself.
    fn loops(&self) -> bool {
        let repeats = self.session.as_ref().is_some_and(|session| session.repeat == Repeat::One);
        repeats && !self.stops_after && self.now.as_ref().is_some_and(|now| now.entry.queue == QueueType::Music)
    }

    fn tell_loop(&mut self) {
        let is_open = self.now.as_ref().is_some_and(|now| now.stage == Stage::Open);
        if is_open && self.loops() != self.looping {
            self.looping = !self.looping;
            self.effects.push(Effect::Loop(self.looping));
        }
    }

    // ── What is held and told ───────────────────────────────────────────────

    /// Changes what is queued, and tells the server.
    fn edit(&mut self, told: Told, to: Session, world: &mut dyn World) {
        self.log(vec![told], world);
        self.hold(to);
    }

    fn hold(&mut self, to: Session) {
        // Repeat counts its rounds, or no longer does, and what an entry came with may be gone.
        if let (Some(now), Some(current)) = (&mut self.now, to.current()) {
            if now.entry.id() == current.id() {
                now.entry.item = current.clone();
            }
        }
        self.session = Some(to);
        self.note_shuffles();
        self.changes += 1;
    }

    /// The play of the current item is over. If the item is heard again, that is another.
    fn over(&mut self) {
        if let Some(play) = self.now.as_ref().and_then(Now::play) {
            self.effects.push(Effect::Heard { play, over: true });
        }
        if let Some(now) = &mut self.now {
            now.hearing = None;
        }
    }

    /// Says where the current item is, with what was listened to since that was last said. The server counts a song
    /// it is told of as played, so one that was never heard is left out.
    fn say_position(&mut self, paused: bool, world: &mut dyn World) {
        if let Some(play) = self.now.as_ref().and_then(Now::play) {
            self.effects.push(Effect::Heard { play, over: false });
        }
        if self.unsure.is_some() {
            // Told now, it would count as the newest place there is.
            return;
        }
        let (Some(now), Some(session)) = (&mut self.now, &mut self.session) else { return };
        let has_news = match now.entry.queue {
            QueueType::Music => now.heard,
            QueueType::Spoken => std::mem::take(&mut now.unsaid),
        };
        if !has_news || session.current().is_none_or(|current| current.id() != now.entry.id()) {
            return;
        }
        let (item_id, ms) = (now.entry.id().to_string(), (now.position * 1000.0).round() as u64);
        let listened = std::mem::take(&mut now.untold);
        if now.entry.queue == QueueType::Spoken {
            if self.away {
                world.notes(&now.named().media, Noted::Apart);
            }
            world.notes(&now.named().media, Noted::Place(now.position));
        }
        session.queues.of_mut(session.active).position = Some(Position { ms, taken_at: world.now() });
        self.log(vec![Told::Position { item_id, ms, listened, paused, back_to: None }], world);
        self.is_told(world.now());
    }

    fn log(&mut self, told: Vec<Told>, world: &mut dyn World) {
        let told = told.into_iter().map(|told| (world.new_id(), told, None)).collect();
        self.log_as(told, world);
    }

    /// All that one event has to log goes as one.
    fn log_as(&mut self, told: Vec<New>, world: &dyn World) {
        let at = world.now();
        // The server goes to what was picked, which would lose its place to one of the listen left.
        let is_left = |told: &Told| {
            let picked = self.picked.as_ref();
            matches!(told, Told::Started(named) if picked.is_some_and(|picked| picked.media.as_ref() == Some(&named.media)))
        };
        let all = told.len();
        let told: Vec<New> = told.into_iter().filter(|(_, told, _)| !is_left(told)).collect();
        self.held_back |= told.len() < all;
        if told.is_empty() {
            return;
        }
        let commands = told.into_iter().map(|(id, told, late)| Command { id, at, told, late });
        match self.effects.iter_mut().find_map(|e| if let Effect::Log(all) = e { Some(all) } else { None }) {
            Some(all) => all.extend(commands),
            None => self.effects.push(Effect::Log(commands.collect())),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::line::tests::{pick, session_of, song, spoken, with_spoken};
    use super::*;

    mod away;
    mod spoken;

    /// A world whose chance, ids and time are the test's.
    #[derive(Default)]
    struct Fake {
        now: i64,
        ids: usize,
        /// Of these songs the file is on the phone.
        on_phone: Vec<&'static str>,
        cannot_play: Vec<&'static str>,
        /// What there is by chance, the first of them first.
        by_chance: Vec<&'static str>,
    }

    impl Luck for Fake {
        fn new_id(&mut self) -> String {
            self.ids += 1;
            format!("new{}", self.ids)
        }
        /// The first of them all, so that a list by chance is a list that moved on by one.
        fn below(&mut self, _n: usize) -> usize {
            0
        }
    }

    impl World for Fake {
        fn now(&self) -> i64 {
            self.now
        }
        /// Of the phone's albums and playlists only the first are on Auralis.
        fn whole(&mut self, page: &Page, _: &[Song]) -> Option<Origin> {
            let media = Media { source: "jellyfin".into(), id: "album1".into() };
            let (kind, media, list) = match page {
                Page::Album(1) => (OriginKind::Album, Some(media), None),
                Page::Playlist(1) => (OriginKind::Playlist, None, Some("list1".to_string())),
                _ => return None,
            };
            Some(Origin { kind, media, list, title: Some("One".into()) })
        }
        fn sound(&mut self, entry: &Entry) -> Option<Sound> {
            let title = entry.item.title.as_str();
            let streamed = !self.on_phone.contains(&title);
            let path = if streamed { address(title) } else { format!("/phone/{title}") };
            (!self.cannot_play.contains(&title)).then_some(Sound { path, gain: None, streamed, part: None })
        }
        fn any_song(&mut self, but: &[Media]) -> Option<Song> {
            self.by_chance.iter().map(|title| listed(title)).find(|song| !but.contains(&song.media))
        }
        fn address(&mut self, media: &Media, track: &Track) -> Option<String> {
            let title = media.id.trim_start_matches("song");
            let at = if track.offset > 0.0 { format!("@{}", track.offset) } else { String::new() };
            (!self.cannot_play.contains(&title)).then(|| address(&format!("{title}{at}")))
        }
    }

    fn address(title: &str) -> String {
        format!("http://127.0.0.1/{title}")
    }

    #[derive(Default)]
    struct Bench {
        player: Player,
        world: Fake,
        /// What the last event had logged, and what the page last got.
        told: Vec<Told>,
        late: Vec<Option<Late>>,
        shown: Option<Snapshot>,
        /// The plays that are over.
        plays: Vec<Play>,
        /// The song that plays, as if it were left now.
        hearing: Option<Play>,
        /// Leaves out the reads for Autoplay's picks.
        is_brief: bool,
    }

    impl Bench {
        /// `session` as the server's first answer, paused.
        fn with(session: Session) -> Bench {
            let mut bench = Bench::default();
            bench.does(Event::SignedIn { kept: None });
            bench.answers(session);
            bench
        }

        /// A plays from the start, with b, c and d queued and a pick after them.
        fn playing() -> Bench {
            Bench::plays(queue_with(&["b", "c", "d"], &["p"]))
        }

        fn plays(session: Session) -> Bench {
            let mut bench = Bench::with(session);
            bench.taps(Tap::Play);
            bench.hears("a", 1.0);
            bench
        }

        /// What the engine is told of it, and what else is asked for.
        fn does(&mut self, event: Event) -> Vec<String> {
            self.told.clear();
            self.late.clear();
            let mut done = Vec::new();
            for effect in self.player.handle(event, &mut self.world) {
                let name = |sound: &Sound| sound.path.rsplit('/').next().unwrap().to_string();
                done.push(match effect {
                    Effect::Play { sound, from, speed } => {
                        let speed = speed.filter(|speed| *speed != 1.0).map(|speed| format!(" at {speed}x"));
                        format!("play {} from {from}{}", name(&sound), speed.unwrap_or_default())
                    }
                    Effect::Speed(speed) => format!("at {speed}x"),
                    Effect::Load(sound) => format!("load {}", name(&sound)),
                    Effect::Unload => "unload".into(),
                    Effect::Pause => "pause".into(),
                    Effect::Resume => "resume".into(),
                    Effect::Seek(to) => format!("seek {to}"),
                    Effect::Stop => "stop".into(),
                    Effect::Loop(on) => format!("loop {on}"),
                    Effect::Plan(media) => format!("plan {}", media.key()),
                    Effect::ReadSession { after } => format!("read in {}", after.as_secs()),
                    Effect::Wake { after, .. } => format!("wake in {}", after.as_secs()),
                    Effect::TakeBack(_) => continue,
                    Effect::Log(commands) => {
                        self.late.extend(commands.iter().map(|command| command.late));
                        self.told.extend(commands.into_iter().map(|command| command.told));
                        continue;
                    }
                    Effect::Heard { play, over } => {
                        self.hearing = (!over).then(|| play.clone());
                        self.plays.extend(over.then_some(play));
                        continue;
                    }
                    Effect::Show(snapshot) => {
                        self.shown = snapshot.map(|snapshot| *snapshot);
                        continue;
                    }
                });
            }
            done.retain(|what| !self.is_brief || what != "read in 4");
            done
        }

        fn taps(&mut self, tap: Tap) -> Vec<String> {
            self.does(Event::Tap(tap))
        }

        /// The engine is at `at` seconds of `title`, and played a second of it.
        fn hears(&mut self, title: &str, at: f64) -> Vec<String> {
            let path = self.path(title);
            self.does(Event::Position { path, at, listened: 1.0 })
        }

        /// It plays from `from` to `to`, a second at a time.
        fn hears_on(&mut self, title: &str, from: u32, to: u32) {
            for at in from + 1..=to {
                self.world.now += 1000;
                self.hears(title, at.into());
            }
        }

        /// The plays that are over, each as its song, when it began, how long it was heard and where it was left.
        fn over(&mut self) -> Vec<String> {
            let plays = std::mem::take(&mut self.plays).into_iter().map(|play| {
                let Play { item, at, listened, position, planned } = play;
                let title = item.trim_start_matches("jellyfin:song");
                format!("{title} from {at}, {listened} to {position}{}", if planned { "" } else { ", again" })
            });
            plays.collect()
        }

        fn advances(&mut self, title: &str) -> Vec<String> {
            let path = self.path(title);
            self.does(Event::Advanced { path })
        }

        fn path(&self, title: &str) -> String {
            if self.world.on_phone.contains(&title) { format!("/phone/{title}") } else { address(title) }
        }

        /// `title` could not be opened.
        fn fails(&mut self, title: &str, why: &str) -> Vec<String> {
            let message = format!("Failed to open HTTP stream '{}': {why}", self.path(title));
            self.does(Event::Failed { message })
        }

        /// The stream of `title` broke off, and its sound came to `at`.
        fn breaks_off(&mut self, title: &str, at: f64, speed: f64) {
            let path = self.path(title);
            assert_eq!(self.does(Event::BrokeOff { path, at, speed }), [""; 0]);
        }

        fn wakes(&mut self) -> Vec<String> {
            self.does(Event::Woken { turn: self.player.turn })
        }

        fn answers(&mut self, session: Session) -> Vec<String> {
            let asked = self.player.changes();
            self.answers_as_of(asked, session)
        }

        fn answers_as_of(&mut self, asked: u64, session: Session) -> Vec<String> {
            self.does(Event::Answer { session: Some(Box::new(session)), asked, all_told: true })
        }

        fn now(&self) -> &str {
            let row = self.shown.as_ref().and_then(|s| s.currents.of(s.active).as_ref());
            row.map_or("nothing", |row| &row.item.title)
        }

        fn next(&self) -> Vec<&str> {
            titles(&self.shown.as_ref().unwrap().following)
        }

        fn heard(&self) -> Vec<&str> {
            titles(&self.shown.as_ref().unwrap().heard)
        }

        fn notice(&self) -> Option<Notice> {
            self.shown.as_ref().unwrap().notice.clone()
        }

        /// Whether it plays, and whether it is loading.
        fn state(&self) -> (bool, bool) {
            let shown = self.shown.as_ref().unwrap();
            (shown.playing, shown.loading)
        }

        /// Each command by its name, with the entry it names.
        fn told(&self) -> Vec<String> {
            let told = self.told.iter().map(|told| match told {
                Told::Started(named) => format!("started {}", named.media.id.trim_start_matches("song")),
                Told::Position { item_id, ms, listened, paused, .. } => {
                    format!("{item_id} at {ms}, {listened} heard{}", if *paused { ", paused" } else { "" })
                }
                Told::Add { of: Some(of), how, shuffle, .. } => {
                    let from = of.at.map(|at| format!(" from {at}")).unwrap_or_default();
                    let shuffled = shuffle.map(|on| if on { ", shuffled" } else { ", in order" });
                    format!("add the {:?}{from} {how:?}{}", of.kind, shuffled.unwrap_or_default()).to_lowercase()
                }
                Told::Add { refs, how, .. } => format!("add {} {how:?}", refs.len()).to_lowercase(),
                other => format!("{other:?}").split([' ', '{']).next().unwrap().to_lowercase(),
            });
            told.collect()
        }
    }

    fn titles(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.item.title.as_str()).collect()
    }

    fn queue_with(queued: &[&str], picks: &[&str]) -> Session {
        let queued: Vec<Entry> = queued.iter().map(|title| song(title)).collect();
        let picks: Vec<Entry> = picks.iter().map(|title| pick(title)).collect();
        session_of(Some(song("a")), queued.clone(), [queued, picks].concat())
    }

    fn listed(title: &str) -> Song {
        let Entry { item: Item { named, title, sub, duration, .. }, art, .. } = song(title);
        Song { media: named.media, title, sub, duration, art }
    }

    fn list(titles: &[&str]) -> Vec<Song> {
        titles.iter().map(|title| listed(title)).collect()
    }

    fn numbered(n: usize) -> Vec<Song> {
        (0..n).map(|at| listed(&at.to_string())).collect()
    }

    fn play_list(songs: Vec<Song>, from: usize) -> Tap {
        Tap::PlayList { songs, from, page: None, shuffle: None }
    }

    /// A tap on a song of the album, or of the playlist, that Auralis has too.
    fn play_whole(titles: &[&str], from: usize, page: Page) -> Tap {
        Tap::PlayList { songs: list(titles), from, page: Some(page), shuffle: None }
    }

    fn put_next(songs: Vec<Song>) -> Tap {
        Tap::PlayNext { songs, page: None }
    }

    fn put_last(songs: Vec<Song>) -> Tap {
        Tap::AddToQueue { songs, page: None }
    }

    fn jump(id: &str) -> Tap {
        Tap::Jump { id: id.into(), again: None }
    }

    fn put_before(id: &str, before: &str) -> Tap {
        Tap::Move { id: id.into(), before: Some(before.into()), after: None }
    }

    fn put_behind(id: &str, after: &str) -> Tap {
        Tap::Move { id: id.into(), before: None, after: Some(after.into()) }
    }

    fn one(mode: Repeat) -> Tap {
        Tap::Repeat { mode }
    }

    const AWAY: &str = "HTTP status server error (503 Service Unavailable) for url (http://127.0.0.1/x)";
    const GONE: &str = "HTTP status client error (404 Not Found) for url (http://127.0.0.1/x)";

    /// The file is not what it says it is.
    fn broken() -> Event {
        Event::Failed { message: "Stream gave no sound: read as mp3, 9 packets refused".into() }
    }

    fn broken_off() -> Event {
        Event::Failed { message: "Stream I/O error at 40.00s (9 packets): reset [stream: q=503]".into() }
    }

    // ── Playing on ──────────────────────────────────────────────────────────

    #[test]
    fn the_first_answer_is_shown_paused_and_plays_when_it_is_told_to() {
        let mut session = queue_with(&["b"], &["p"]);
        session.queues.music.position = Some(Position { ms: 20_000, taken_at: 1 });
        let mut bench = Bench::with(session);
        assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
        assert_eq!(bench.taps(Tap::Play), ["play a from 20"]);
        assert_eq!(bench.state(), (true, true));
        // What follows is loaded once the engine has it.
        assert_eq!(bench.hears("a", 20.0), ["load b"]);
        assert_eq!(bench.state(), (true, false));
    }

    #[test]
    fn at_its_end_it_is_already_in_what_was_loaded() {
        let mut bench = Bench::playing();
        bench.hears("a", 59.0);
        assert_eq!(bench.advances("b"), ["load c"]);
        assert_eq!((bench.now(), bench.next(), bench.heard()), ("b", vec!["c", "d", "p"], vec!["a"]));
        assert_eq!(bench.told(), ["a at 59000, 2 heard, paused", "started b"]);
        assert_eq!(bench.state(), (true, false));
    }

    #[test]
    fn with_nothing_loaded_it_starts_what_follows() {
        let mut bench = Bench::playing();
        assert_eq!(bench.does(Event::Finished), ["play b from 0"]);
        assert_eq!((bench.now(), bench.state()), ("b", (true, true)));
        assert_eq!(bench.told(), ["a at 1000, 1 heard, paused", "started b"]);
        assert_eq!(bench.hears("b", 0.1), ["load c"]);
    }

    #[test]
    fn next_plays_at_once_and_an_end_from_before_it_changes_nothing() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
        // The song before ended at that very moment, or the engine went on into b by itself. It plays b next anyway.
        assert_eq!(bench.does(Event::Finished), [""; 0]);
        assert_eq!(bench.advances("b"), [""; 0]);
        assert_eq!(bench.hears("a", 60.0), [""; 0]);
        assert_eq!((bench.now(), bench.told()), ("b", vec![]));
    }

    #[test]
    fn the_right_song_is_started_when_the_engine_went_into_another() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::Remove { ids: vec!["b".into()] }), ["load c"]);
        assert_eq!(bench.advances("b"), ["play c from 0"]);
        assert_eq!((bench.now(), bench.heard()), ("c", vec!["a"]));
        // With nothing to follow, it is silenced.
        let mut bench = Bench::plays(queue_with(&["b"], &[]));
        assert_eq!(bench.taps(Tap::Clear), ["unload"]);
        assert_eq!(bench.advances("b"), ["stop"]);
    }

    #[test]
    fn what_is_loaded_follows_the_queue() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::Remove { ids: vec!["c".into(), "gone".into()] }), [""; 0]);
        assert_eq!(bench.told, [Told::Remove { item_ids: vec!["c".into()] }]);
        assert_eq!(bench.taps(put_before("d", "b")), ["load d"]);
        assert_eq!(bench.taps(put_next(list(&["x", "y"]))), ["load x"]);
        assert_eq!(bench.next(), ["x", "y", "d", "b", "p"]);
        assert_eq!(bench.taps(Tap::Clear), ["unload"]);
        assert_eq!(bench.taps(jump("nowhere")), [""; 0]);
        assert_eq!(bench.told(), [""; 0]);
    }

    #[test]
    fn a_jump_plays_the_entry_and_goes_past_what_the_session_lists() {
        let mut session = queue_with(&["b", "c", "d"], &[]);
        session.upcoming.truncate(1);
        let mut bench = Bench::plays(session);
        assert_eq!(bench.next(), ["b", "c", "d"]);
        assert_eq!(bench.taps(jump("c"))[0], "play c from 0");
        assert_eq!(bench.next(), ["d"]);
        assert_eq!(bench.told(), ["a at 1000, 1 heard, paused", "started c"]);
        // To what plays already, it plays on.
        bench.hears("c", 1.0);
        bench.taps(Tap::Pause);
        assert_eq!(bench.taps(jump("c")), ["resume"]);
    }

    #[test]
    fn a_song_that_waited_part_played_is_not_loaded_ahead() {
        let mut session = queue_with(&["b"], &["p"]);
        session.upcoming[0].start_at = 30.0;
        let mut bench = Bench::plays(session);
        assert!(bench.player.loaded.is_none());
        assert_eq!(bench.does(Event::Finished), ["play b from 30"]);
    }

    // ── Repeat, and stopping ────────────────────────────────────────────────

    #[test]
    fn one_song_repeated_is_the_engine_s_to_do() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(one(Repeat::One)), ["loop true", "unload"]);
        // The end came before that word did.
        assert_eq!(bench.does(Event::Finished), ["play a from 0"]);
        assert_eq!(bench.hears("a", 0.1), ["loop true"]);
        // A tap goes on all the same, and the next one repeats.
        assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
        assert_eq!(bench.hears("b", 0.1), ["loop true"]);
        assert_eq!(bench.taps(one(Repeat::Off)), ["loop false", "load c"]);
        assert_eq!(bench.told, [Told::Repeat { mode: Repeat::Off }]);
    }

    #[test]
    fn a_queue_repeated_goes_round_and_so_does_a_lone_song() {
        let mut bench = Bench::plays(queue_with(&["b"], &["p"]));
        bench.taps(one(Repeat::Queue));
        assert_eq!(bench.next(), ["b", "a"]);
        assert_eq!(bench.advances("b"), ["load a"]);
        assert_eq!(bench.advances("a"), ["load b"]);
        let Told::Started(started) = &bench.told[0] else { panic!("{:?}", bench.told) };
        assert_eq!(started.again, Some(1));

        let mut bench = Bench::plays(queue_with(&[], &[]));
        assert_eq!(bench.taps(one(Repeat::Queue)), ["load a"]);
        assert_eq!(bench.advances("a"), ["load a"]);
        assert_eq!(bench.told(), ["a at 1000, 1 heard, paused", "started a"]);
        // Repeating no longer, it is there on its own account.
        assert_eq!(bench.taps(one(Repeat::Off)), ["unload", "read in 4"]);
        let shown = bench.shown.as_ref().unwrap();
        assert_eq!((shown.currents.music.as_ref().unwrap().item.named.again, shown.following.len()), (None, 0));
    }

    #[test]
    fn it_stops_after_this_one_on_the_next() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::StopAfterThis { on: true }), ["unload"]);
        assert!(bench.shown.as_ref().unwrap().stops_after_this);
        assert_eq!(bench.does(Event::Finished), ["stop"]);
        assert_eq!((bench.now(), bench.state()), ("b", (false, false)));
        assert!(!bench.shown.as_ref().unwrap().stops_after_this);
        assert_eq!(bench.taps(Tap::Play), ["play b from 0"]);
        assert_eq!(bench.hears("b", 1.0), ["load c"]);
    }

    #[test]
    fn it_stops_after_this_one_even_when_the_engine_went_on() {
        let mut bench = Bench::playing();
        bench.taps(Tap::StopAfterThis { on: true });
        assert_eq!(bench.advances("b"), ["stop"]);
        assert_eq!((bench.now(), bench.state()), ("b", (false, false)));
    }

    #[test]
    fn a_song_that_repeats_ends_too_when_it_stops_after_this_one() {
        let mut bench = Bench::playing();
        bench.taps(one(Repeat::One));
        assert_eq!(bench.taps(Tap::StopAfterThis { on: true }), ["loop false"]);
        assert_eq!(bench.does(Event::Finished), ["stop"]);
        // It would come again.
        assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
        assert_eq!(bench.taps(Tap::Play), ["play a from 0"]);
    }

    // ── Back ────────────────────────────────────────────────────────────────

    #[test]
    fn back_starts_a_song_again_once_it_is_a_while_in() {
        let mut bench = Bench::playing();
        bench.advances("b");
        bench.hears("b", 3.5);
        assert_eq!(bench.taps(Tap::Back), ["seek 0"]);
        assert_eq!((bench.now(), bench.shown.as_ref().unwrap().position), ("b", 0.0));
        assert_eq!(bench.told(), ["b at 0, 1 heard"]);
    }

    #[test]
    fn back_plays_what_was_really_heard_before() {
        let mut bench = Bench::playing();
        // B is passed by before any of it was heard.
        bench.taps(Tap::Next);
        bench.taps(Tap::Next);
        bench.hears("c", 2.0);
        assert_eq!(bench.heard(), ["a"]);
        assert_eq!(bench.taps(Tap::Back), ["play a from 0"]);
        assert_eq!((bench.now(), bench.next(), bench.heard()), ("a", vec!["c", "d", "p"], vec![]));
        assert_eq!(bench.told(), ["c at 2000, 1 heard, paused", "back", "started a"]);
        // The song it left had only begun, so it starts anew, without a gap.
        assert_eq!(bench.hears("a", 0.1), ["load c"]);
    }

    #[test]
    fn back_with_nothing_remembered_asks_the_server_and_plays_what_it_says() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::Back), [""; 0]);
        assert_eq!((bench.now(), bench.told()), ("a", vec!["a at 1000, 1 heard, paused".into(), "back".into()]));
        let went_back = session_of(Some(song("z")), vec![song("a")], vec![song("a")]);
        assert_eq!(bench.answers(went_back.clone())[0], "play z from 0");
        assert_eq!(bench.now(), "z");
        // It had nothing before that either.
        let mut bench = Bench::playing();
        bench.taps(Tap::Back);
        assert_eq!(bench.answers(queue_with(&["b", "c", "d"], &["p"])), [""; 0]);
        // The answer that comes much later changes nothing here, and the server is set right.
        let mut bench = Bench::playing();
        bench.taps(Tap::Back);
        bench.world.now = 40_000;
        bench.answers(went_back);
        assert_eq!((bench.now(), bench.told()), ("a", vec!["started a".into()]));
    }

    #[test]
    fn what_the_server_heard_before_is_there_to_go_back_to() {
        let mut session = queue_with(&["b"], &["p"]);
        let Entry { item: Item { named, title, sub, duration, youtube, .. }, queue, .. } = song("z");
        let (media, chapter) = (named.media, named.chapter);
        let played = Played { seq: 1, queue, media, chapter, played_at: 5, skipped: false, title, sub, duration, youtube };
        session.queues.music.played = vec![played];
        let mut bench = Bench::plays(session);
        assert_eq!(bench.heard(), ["z"]);
        assert_eq!(bench.taps(Tap::Back), ["play z from 0"]);
    }

    // ── A song that fails ───────────────────────────────────────────────────

    #[test]
    fn a_streamed_song_that_fails_is_tried_twice_more_and_then_passed_over() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        assert_eq!(bench.fails("b", AWAY), ["stop", "wake in 2", "read in 0"]);
        assert_eq!((bench.now(), bench.state(), bench.notice()), ("b", (true, true), None));
        // The server is there, so it is the song.
        bench.answers_as_of(0, queue_with(&[], &[]));
        assert_eq!(bench.wakes(), ["play b from 0"]);
        assert_eq!(bench.fails("b", AWAY), ["stop", "wake in 11", "read in 0"]);
        bench.answers_as_of(0, queue_with(&[], &[]));
        assert_eq!(bench.wakes(), ["play b from 0"]);
        assert_eq!(bench.fails("b", AWAY), ["stop", "play c from 0"]);
        assert_eq!(bench.notice(), Some(Notice::Skipped { title: "b".into(), in_a_row: 1 }));
        // It was never heard, so nothing is told of it as listening.
        assert_eq!(bench.told(), ["started c"]);
    }

    #[test]
    fn one_that_breaks_off_goes_on_from_the_place_it_had_reached() {
        let mut bench = Bench::playing();
        bench.hears("a", 40.0);
        assert_eq!(bench.does(broken_off()), ["stop", "wake in 2", "read in 0"]);
        assert_eq!((bench.now(), bench.state()), ("a", (true, true)));
        assert_eq!(bench.wakes(), ["play a from 40"]);
        assert_eq!(bench.hears("a", 40.1), ["load b"]);
        // Once it has played well for a while, the tries are counted anew.
        for at in 0..15 {
            bench.hears("a", 41.0 + f64::from(at));
        }
        assert_eq!(bench.does(broken_off()), ["stop", "wake in 2"]);
    }

    #[test]
    fn a_stream_that_hung_goes_on_from_where_its_sound_came_to_and_the_silence_was_not_heard() {
        let mut bench = Bench::playing();
        bench.hears_on("a", 1, 50);
        bench.breaks_off("a", 38.0, 1.0);
        assert_eq!(bench.does(broken_off()), ["stop", "wake in 2", "read in 0"]);
        assert_eq!(bench.shown.as_ref().unwrap().position, 38.0);
        assert_eq!(bench.wakes(), ["play a from 38"]);
        bench.hears("a", 39.0);
        bench.taps(Tap::Next);
        assert_eq!(bench.over(), ["a from -1000, 39 to 39"]);
    }

    #[test]
    fn at_twice_the_speed_half_as_much_time_was_silent() {
        let mut bench = Bench::playing();
        for at in 1..=20 {
            bench.hears("a", f64::from(at * 2));
        }
        bench.breaks_off("a", 30.0, 2.0);
        bench.taps(Tap::Next);
        assert_eq!(bench.over(), ["a from -1000, 16 to 30"]);
    }

    #[test]
    fn a_stream_that_never_gave_a_sound_was_not_heard() {
        let mut bench = Bench::playing();
        bench.advances("b");
        bench.over();
        bench.hears_on("b", 0, 9);
        bench.breaks_off("b", 0.0, 1.0);
        bench.does(broken_off());
        bench.taps(Tap::Next);
        assert_eq!((bench.over(), bench.told()), (vec![], vec!["started c".into()]));
    }

    #[test]
    fn a_stream_that_hangs_each_time_is_not_tried_for_ever() {
        let mut bench = Bench::playing();
        for then in ["wake in 2", "wake in 11"] {
            bench.hears_on("a", 1, 40);
            bench.breaks_off("a", 2.0, 1.0);
            assert_eq!(bench.does(broken_off())[..2], ["stop", then]);
            bench.answers_as_of(0, queue_with(&[], &[]));
            assert_eq!(bench.wakes(), ["play a from 2"]);
        }
        bench.hears_on("a", 1, 40);
        bench.breaks_off("a", 2.0, 1.0);
        assert_eq!(bench.does(broken_off()), ["stop", "play b from 0"]);
    }

    #[test]
    fn one_that_breaks_off_before_the_engine_said_where_it_is_is_tried_again() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        bench.breaks_off("b", 0.0, 1.0);
        assert_eq!(bench.does(broken_off())[..2], ["stop", "wake in 2"]);
        // One that was left meanwhile is none of its business.
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        bench.breaks_off("a", 0.0, 1.0);
        assert_eq!(bench.does(broken_off()), [""; 0]);
    }

    #[test]
    fn the_page_is_told_when_a_song_that_repeats_begins_again() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Repeat { mode: Repeat::One });
        bench.hears("a", 59.0);
        bench.shown = None;
        bench.hears("a", 0.5);
        assert_eq!(bench.shown.as_ref().map(|shown| shown.position), Some(0.5));
    }

    #[test]
    fn a_song_that_cannot_play_itself_is_passed_over_at_once() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        assert_eq!(bench.fails("b", GONE), ["stop", "play c from 0"]);
        assert_eq!(bench.fails("c", "No audio track found in it"), ["stop", "play d from 0"]);
        assert_eq!(bench.notice(), Some(Notice::Skipped { title: "c".into(), in_a_row: 2 }));
    }

    #[test]
    fn a_file_on_the_phone_that_fails_is_passed_over_at_once() {
        let mut bench = Bench::playing();
        bench.world.on_phone = vec!["b"];
        bench.taps(Tap::Next);
        assert_eq!(bench.fails("b", "Permission denied"), ["stop", "play c from 0"]);
    }

    #[test]
    fn paused_while_it_waits_it_stays_paused() {
        let mut bench = Bench::playing();
        bench.hears("a", 40.0);
        bench.does(broken_off());
        assert_eq!(bench.taps(Tap::Pause), [""; 0]);
        assert_eq!(bench.state(), (false, false));
        assert_eq!(bench.wakes(), [""; 0]);
        assert_eq!(bench.taps(Tap::Play), ["play a from 40"]);
    }

    #[test]
    fn next_while_it_waits_goes_on_at_once_and_the_wait_is_over() {
        let mut bench = Bench::playing();
        bench.does(broken_off());
        let turn = bench.player.turn;
        assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
        assert_eq!(bench.does(Event::Woken { turn }), [""; 0]);
        // Nor does it end the wait of the next one that fails.
        bench.fails("b", AWAY);
        assert_eq!(bench.does(Event::Woken { turn }), [""; 0]);
        assert_eq!(bench.wakes(), ["play b from 0"]);
    }

    #[test]
    fn a_change_to_the_queue_leaves_the_wait_as_it_is() {
        let mut bench = Bench::playing();
        bench.does(broken_off());
        assert_eq!(bench.taps(put_last(list(&["x"]))), [""; 0]);
        bench.taps(Tap::Seek { to: 10.0 });
        assert_eq!(bench.wakes(), ["play a from 10"]);
    }

    #[test]
    fn two_songs_that_fail_are_passed_over_and_the_third_stops_it() {
        let mut bench = Bench::plays(queue_with(&["b", "c", "d", "e", "f"], &["p"]));
        bench.taps(Tap::Next);
        // One that opens and gives no sound is no better.
        for (song, then) in [("b", "c"), ("c", "d")] {
            bench.hears_on(song, 0, 60);
            assert_eq!(bench.does(broken()), ["stop".to_string(), format!("play {then} from 0")]);
        }
        assert_eq!(bench.fails("d", GONE), ["stop", "stop"]);
        assert_eq!((bench.now(), bench.state()), ("d", (false, false)));
        assert_eq!(bench.notice(), Some(Notice::Stopped { title: "d".into(), in_a_row: 3 }));
        // It is tried again when asked for, and the count begins anew.
        assert_eq!(bench.taps(Tap::Play), ["play d from 0"]);
        assert_eq!(bench.fails("d", GONE), ["stop", "play e from 0"]);
        assert_eq!(bench.notice(), Some(Notice::Skipped { title: "d".into(), in_a_row: 1 }));
    }

    #[test]
    fn songs_that_end_as_they_begin_are_no_better_than_broken_ones() {
        let mut bench = Bench::plays(queue_with(&["b", "c", "d", "e"], &[]));
        bench.taps(Tap::Next);
        bench.fails("b", GONE);
        bench.hears("c", 1.0);
        bench.does(Event::Finished);
        bench.fails("d", GONE);
        assert_eq!(bench.notice(), Some(Notice::Skipped { title: "d".into(), in_a_row: 2 }));
    }

    #[test]
    fn a_song_that_ends_well_ends_the_run_of_failures() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        bench.fails("b", GONE);
        bench.hears_on("c", 0, 5);
        bench.does(Event::Finished);
        assert_eq!(bench.notice(), None);
        bench.fails("d", GONE);
        assert_eq!(bench.notice(), Some(Notice::Skipped { title: "d".into(), in_a_row: 1 }));
    }

    #[test]
    fn a_song_that_fails_on_the_way_back_is_passed_over_that_way() {
        let mut bench = Bench::playing();
        bench.advances("b");
        bench.hears("b", 1.0);
        bench.advances("c");
        assert_eq!(bench.taps(Tap::Back), ["play b from 0"]);
        assert_eq!(bench.fails("b", GONE), ["stop", "play a from 0"]);
        // With nothing before that, it goes on.
        assert_eq!(bench.fails("a", GONE), ["stop", "play b from 0"]);
    }

    #[test]
    fn a_song_that_could_not_be_loaded_ahead_plays_when_its_turn_comes() {
        // The engine keeps that to itself while the song before plays, and has nothing at its end.
        let mut bench = Bench::playing();
        assert_eq!(bench.does(Event::Finished), ["play b from 0"]);
        // Or that song had ended already, and it says so.
        let mut bench = Bench::playing();
        assert_eq!(bench.fails("b", AWAY), ["play b from 0"]);
        assert_eq!((bench.now(), bench.notice(), bench.state()), ("b", None, (true, true)));
        assert_eq!(bench.fails("b", AWAY), ["stop", "wake in 2", "read in 0"]);
    }

    #[test]
    fn an_error_of_another_song_is_not_this_song_s() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        assert_eq!(bench.fails("a", GONE), [""; 0]);
        assert_eq!(bench.does(broken_off()), [""; 0]);
    }

    #[test]
    fn an_output_that_fails_pauses_the_song_where_it_is() {
        let message = "output lost".to_string();
        let mut bench = Bench::playing();
        bench.hears("a", 30.0);
        assert_eq!(bench.does(Event::Failed { message: message.clone() }), ["stop"]);
        assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
        assert_eq!(bench.notice(), Some(Notice::NoOutput { message: message.clone() }));
        assert_eq!(bench.taps(Tap::Play), ["play a from 30"]);
        assert_eq!(bench.notice(), None);
        // Nor is a song passed by because no output opens for it.
        assert_eq!(bench.does(Event::Failed { message }), ["stop"]);
        assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
    }

    #[test]
    fn songs_that_cannot_play_are_passed_by() {
        let mut bench = Bench::playing();
        bench.world.cannot_play = vec!["c", "d"];
        assert_eq!(bench.advances("b"), ["load p"]);
        assert_eq!(bench.advances("p"), ["read in 4"]);
        // One that was tapped is stepped over, and says so.
        let mut bench = Bench::playing();
        bench.world.cannot_play = vec!["c"];
        assert_eq!(bench.taps(jump("c")), ["play d from 0"]);
        assert_eq!(bench.notice(), Some(Notice::Skipped { title: "c".into(), in_a_row: 1 }));
    }

    // ── Pausing ─────────────────────────────────────────────────────────────

    #[test]
    fn a_song_paused_while_it_opens_stays_paused() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        assert_eq!(bench.taps(Tap::Pause), ["pause"]);
        assert_eq!(bench.state(), (false, false));
        let path = address("b");
        assert_eq!(bench.does(Event::Position { path, at: 0.0, listened: 0.0 }), ["load c"]);
        assert_eq!(bench.state(), (false, false));
        assert_eq!(bench.taps(Tap::Play), ["resume"]);
        // One that fails meanwhile is tried when it is to play.
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        bench.taps(Tap::Pause);
        assert_eq!(bench.fails("b", AWAY), ["stop"]);
        assert_eq!(bench.taps(Tap::Play), ["play b from 0"]);
    }

    #[test]
    fn a_pause_tells_where_it_is_and_listening_is_told_as_it_goes() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::Pause), ["pause"]);
        assert_eq!(bench.told(), ["a at 1000, 1 heard, paused"]);
        assert_eq!(bench.taps(Tap::Pause), [""; 0]);
        assert_eq!(bench.told(), [""; 0]);
        bench.taps(Tap::Play);
        for at in 2..17 {
            bench.hears("a", f64::from(at));
        }
        assert_eq!(bench.told(), ["a at 16000, 15 heard"]);
        assert_eq!(bench.taps(Tap::Seek { to: 99.0 }), ["seek 60"]);
        assert_eq!(bench.told(), ["a at 60000, 0 heard"]);
    }

    #[test]
    fn next_and_back_while_paused_play_what_they_go_to() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Pause);
        assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
        assert_eq!((bench.now(), bench.state()), ("b", (true, true)));
        bench.hears("b", 1.0);
        bench.taps(Tap::Pause);
        assert_eq!(bench.taps(Tap::Back), ["play a from 0"]);
        assert_eq!(bench.state(), (true, true));
        // To the start of the same song it stays paused.
        bench.hears("a", 9.0);
        bench.taps(Tap::Pause);
        assert_eq!(bench.taps(Tap::Back), ["seek 0"]);
        assert_eq!(bench.state(), (false, false));
    }

    #[test]
    fn while_paused_they_play_what_the_server_says_too() {
        let mut bench = Bench::plays(queue_with(&[], &[]));
        bench.taps(Tap::Pause);
        bench.taps(Tap::Next);
        assert_eq!(bench.answers(queue_with(&[], &["p"]))[0], "play p from 0");
        let mut bench = Bench::playing();
        bench.taps(Tap::Pause);
        bench.taps(Tap::Back);
        let went_back = session_of(Some(song("z")), vec![song("a")], vec![song("a")]);
        assert_eq!(bench.answers(went_back)[0], "play z from 0");
    }

    #[test]
    fn each_play_is_counted_once() {
        let mut bench = Bench::playing();
        let begun = |bench: &Bench| bench.shown.as_ref().unwrap().begun;
        let first = begun(&bench);
        bench.taps(Tap::Pause);
        bench.taps(Tap::Play);
        bench.taps(Tap::Remove { ids: vec!["c".into()] });
        bench.answers(queue_with(&["b", "d"], &["p"]));
        assert_eq!(begun(&bench), first);
        bench.advances("b");
        assert_eq!(begun(&bench), first + 1);
        // Played once more after its end, it is another play.
        let mut bench = Bench::plays(queue_with(&[], &[]));
        let first = begun(&bench);
        bench.does(Event::Finished);
        assert_eq!(begun(&bench), first);
        bench.taps(Tap::Play);
        assert_eq!((bench.now(), begun(&bench)), ("a", first + 1));
    }

    // ── Playing a list ──────────────────────────────────────────────────────

    fn styled(style: Style, session: Session) -> Session {
        Session { style, ..session }
    }

    /// Of music, what waits where: what plays right after, what it plays from, and what is lined up.
    fn lists(bench: &Bench) -> [Vec<&str>; 3] {
        let music = &bench.player.session.as_ref().unwrap().queues.music;
        let context = music.context.as_ref().map_or(&[][..], |context| &context.items);
        [&music.user, context, &music.line].map(|items| items.iter().map(|item| item.title.as_str()).collect())
    }

    #[test]
    fn a_song_tapped_on_an_album_is_one_command_and_what_was_added_stays() {
        let titles = ["v", "w", "x", "y"];
        for (style, next) in [
            (Style::Youtube, vec!["y", "b", "c", "d"]),
            (Style::Spotify, vec!["b", "c", "d", "y"]),
            (Style::Auralis, vec!["b", "c", "d", "y"]),
        ] {
            let mut bench = Bench::plays(styled(style, queue_with(&["b", "c", "d"], &["p"])));
            assert_eq!(bench.taps(play_whole(&titles, 2, Page::Album(1)))[0], "play x from 0");
            assert_eq!((bench.now(), bench.next(), bench.heard()), ("x", next, vec!["a"]), "{style:?}");
            assert_eq!(bench.told(), ["a at 1000, 1 heard, paused", "add the album from 2 now"]);
            // The song tapped has the id here that the server will know it by.
            let playing = bench.shown.as_ref().unwrap().currents.music.clone().unwrap().item.named;
            let of = Of {
                kind: OfKind::Album,
                media: Some(Media { source: "jellyfin".into(), id: "album1".into() }),
                list: None,
                at: Some(2),
                sort: None,
                seed: None,
            };
            let refs = vec![Added { media: playing.media, item_id: Some(playing.item_id) }];
            let shuffle = None;
            assert_eq!(bench.told[1], Told::Add { refs, how: How::Now, start: None, from: None, of: Some(of), shuffle, listen: None });
        }
    }

    #[test]
    fn another_album_takes_the_place_of_the_one_before_it() {
        for (style, next) in [
            (Style::Youtube, vec!["3", "b"]),
            (Style::Spotify, vec!["b", "3", "x"]),
            (Style::Auralis, vec!["b", "3"]),
        ] {
            let mut bench = Bench::plays(styled(style, queue_with(&["b"], &["p"])));
            bench.taps(play_whole(&["w", "x"], 0, Page::Album(1)));
            bench.taps(play_whole(&["1", "2", "3"], 1, Page::Playlist(1)));
            assert_eq!((bench.now(), bench.next()), ("2", next), "{style:?}");
            assert_eq!(bench.told(), ["add the list from 1 now"]);
            assert!(matches!(&bench.told[0], Told::Add { of: Some(Of { list: Some(id), media: None, .. }), .. } if id == "list1"));
        }
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(play_list(vec![], 0)), [""; 0]);
    }

    #[test]
    fn a_shuffled_album_plays_whole_after_the_song_tapped_and_says_its_order_for_when_it_is_offline() {
        let mut bench = Bench::playing();
        let tap = |shuffle| Tap::PlayList { songs: list(&["w", "x", "y", "z"]), from: 1, page: Some(Page::Album(1)), shuffle };
        bench.taps(Tap::Clear);
        bench.taps(tap(Some(true)));
        assert_eq!((bench.now(), bench.next()), ("x", vec!["y", "z", "w"]));
        assert_eq!(bench.told()[1..], ["add the album from 1 now, shuffled", "shuffle"]);
        let following = bench.shown.as_ref().unwrap().following.iter();
        let order: Vec<String> = following.map(|row| row.item.named.item_id.clone()).collect();
        assert_eq!(bench.told[2], Told::Shuffle { on: true, order: Some(order) });
        assert_eq!(bench.late[1..], [Some(Late::Shuffled(true)), Some(Late::All)]);
        // It is kept so, as far as it is known here, also once nothing of it is left.
        bench.taps(play_list(list(&["1"]), 0));
        bench.taps(Tap::Clear);
        bench.taps(tap(None));
        assert_eq!((bench.told(), bench.next()), (vec!["add the album from 1 now".into(), "shuffle".into()], vec!["y", "z", "w"]));
        assert_eq!(bench.late, [Some(Late::Shuffled(true)), Some(Late::All)]);
        bench.taps(Tap::Clear);
        bench.taps(tap(Some(false)));
        assert_eq!((bench.told(), bench.next()), (vec!["add the album from 1 now, in order".into()], vec!["y", "z"]));
        // Put last it waits in its order, and the server hears so when it hears of it late.
        bench.taps(Tap::AddToQueue { songs: list(&["w", "x"]), page: Some(Page::Album(1)) });
        assert_eq!((bench.told(), &bench.late[..]), (vec!["add the album end".into()], &[Some(Late::Shuffled(false))][..]));
    }

    #[test]
    fn a_list_that_is_not_on_auralis_goes_in_by_its_songs() {
        let mut bench = Bench::playing();
        let songs = || list(&["w", "x", "y", "z"]);
        let tap = Tap::PlayList { songs: songs(), from: 1, page: Some(Page::Playlist(2)), shuffle: None };
        assert_eq!(bench.taps(tap)[0], "play x from 0");
        assert_eq!((bench.now(), bench.next(), bench.heard()), ("x", vec!["y", "z", "b", "c", "d"], vec!["a"]));
        assert_eq!(bench.told(), ["a at 1000, 1 heard, paused", "add 3 now"]);
        let Told::Add { refs, start, .. } = &bench.told[1] else { panic!() };
        assert!(refs.iter().all(|added| added.item_id.is_none()));
        assert_eq!(*start, Some(0));
        bench.taps(Tap::PlayList { songs: songs(), from: 1, page: None, shuffle: Some(true) });
        assert_eq!((bench.now(), bench.told()), ("x", vec!["add 4 now".into(), "shuffle".into()]));
        // It takes the place of the list before it, as an album does.
        assert_eq!(bench.next(), ["y", "z", "b", "c", "d", "w"]);
        assert!(bench.shown.as_ref().unwrap().shuffle);
        bench.taps(Tap::PlayList { songs: songs(), from: 0, page: None, shuffle: Some(false) });
        assert_eq!((bench.told(), &bench.next()[..3]), (vec!["add 4 now".into(), "shuffle".into()], &["x", "y", "z"][..]));
        assert_eq!(bench.told[1], Told::Shuffle { on: false, order: None });
    }

    #[test]
    fn a_long_list_goes_in_as_one_thing_and_as_far_as_five_hundred() {
        for (style, waits) in [(Style::Youtube, [499, 0, 0]), (Style::Spotify, [0, 499, 0]), (Style::Auralis, [0, 499, 0])] {
            let mut bench = Bench::plays(styled(style, queue_with(&[], &["p"])));
            bench.taps(play_list(numbered(700), 100));
            assert_eq!(bench.told()[1..], ["add 500 now"]);
            let next = bench.next();
            assert_eq!((bench.now(), next.len(), next[0], next[498]), ("100", 499, "101", "599"));
            assert_eq!(lists(&bench).map(|list| list.len()), waits, "{style:?}");
            // Another takes the place of all of it, but in Spotify style.
            bench.taps(play_list(list(&["x", "y"]), 0));
            let left = if style == Style::Spotify { 500 } else { 1 };
            assert_eq!((bench.now(), bench.next()[0], bench.next().len()), ("x", "y", left), "{style:?}");
        }
    }

    #[test]
    fn what_is_added_once_the_spoken_queue_is_over_plays_and_leaves_the_music_before_it() {
        let songs = || list(&["x", "y"]);
        for tap in [Tap::AddToQueue { songs: songs(), page: Some(Page::Album(1)) }, put_last(songs()), put_next(songs())] {
            let mut bench = Bench::with(session_of(None, vec![], vec![]));
            bench.taps(play_whole(&["a", "b"], 0, Page::Album(2)));
            let mut session = bench.player.session.clone().unwrap();
            session.active = QueueType::Spoken;
            let mut bench = Bench::with(rules::received(session, None));
            bench.taps(tap);
            assert_eq!((bench.now(), bench.next()), ("x", vec!["y", "b"]), "{:?}", bench.told());
            assert!(!bench.told().last().unwrap().ends_with("now"));
        }
    }

    #[test]
    fn a_shuffled_list_starts_with_the_song_tapped_in_an_order_chosen_here() {
        let mut bench = Bench::plays(queue_with(&[], &[]));
        bench.taps(Tap::Shuffle { on: true });
        bench.taps(play_list(list(&["w", "x", "y", "z"]), 1));
        assert_eq!((bench.now(), bench.next()), ("x", vec!["y", "z", "w"]));
        assert_eq!(bench.told()[1..], ["add 4 now", "shuffle"]);
        let following = bench.shown.as_ref().unwrap().following.iter();
        let order: Vec<String> = following.map(|row| row.item.named.item_id.clone()).collect();
        assert_eq!(bench.told[2], Told::Shuffle { on: true, order: Some(order) });
        // In order again, those before it play first.
        bench.taps(Tap::Shuffle { on: false });
        assert_eq!(bench.next(), ["w", "y", "z"]);
    }

    #[test]
    fn a_shuffled_list_that_is_too_long_gives_five_hundred_of_all_of_it() {
        let mut bench = Bench::plays(queue_with(&[], &[]));
        bench.taps(Tap::Shuffle { on: true });
        bench.taps(play_list(numbered(700), 600));
        assert_eq!(bench.told()[1..], ["add 500 now", "shuffle"]);
        let mut next = bench.next();
        next.sort_unstable();
        next.dedup();
        assert_eq!((bench.now(), next.len(), next.contains(&"600")), ("600", 499, false));
        // Those before it in the list are among them.
        assert!(next.contains(&"20"));
    }

    #[test]
    fn a_song_played_now_keeps_what_is_queued() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::PlayNow { song: listed("x") })[0], "play x from 0");
        assert_eq!((bench.now(), bench.next()), ("x", vec!["b", "c", "d"]));
    }

    #[test]
    fn songs_are_queued_next_or_last_and_play_when_nothing_does() {
        let mut bench = Bench::playing();
        bench.taps(put_last(list(&["x", "y"])));
        assert_eq!((bench.next(), bench.told()), (vec!["b", "c", "d", "x", "y", "p"], vec!["add 2 end".into()]));
        bench.taps(put_next(numbered(501)));
        assert_eq!(bench.told(), ["add 500 next"]);
        assert_eq!((bench.next()[0], bench.next()[499], bench.next()[500]), ("0", "499", "b"));
        let mut bench = Bench::with(session_of(None, vec![], vec![]));
        assert_eq!(bench.taps(put_last(list(&["x", "y"])))[0], "play x from 0");
        assert_eq!((bench.now(), bench.next()), ("x", vec!["y"]));
        assert_eq!(bench.taps(put_last(vec![])), [""; 0]);
    }

    #[test]
    fn what_is_put_next_twice_plays_as_the_style_has_it() {
        for (style, next) in [(Style::Youtube, ["y", "x", "b"]), (Style::Spotify, ["y", "x", "b"]), (Style::Auralis, ["x", "y", "b"])] {
            let mut bench = Bench::plays(styled(style, queue_with(&["b"], &[])));
            bench.taps(put_next(list(&["x"])));
            bench.taps(put_next(list(&["y"])));
            assert_eq!(bench.next(), next, "{style:?}");
        }
    }

    #[test]
    fn an_album_put_next_or_last_goes_in_whole() {
        let mut bench = Bench::plays(styled(Style::Auralis, queue_with(&["b"], &["p"])));
        let songs = || list(&["w", "x"]);
        bench.taps(Tap::AddToQueue { songs: songs(), page: Some(Page::Album(1)) });
        assert_eq!(bench.told(), ["add the album end"]);
        assert!(matches!(&bench.told[0], Told::Add { refs, .. } if refs.is_empty()));
        bench.taps(Tap::PlayNext { songs: list(&["1", "2"]), page: Some(Page::Playlist(1)) });
        assert_eq!(bench.told(), ["add the list next"]);
        assert_eq!(lists(&bench), [vec!["b"], vec![], vec!["1", "2", "w", "x"]]);
        // Reached, it is what music plays from.
        bench.taps(Tap::Next);
        bench.taps(Tap::Next);
        assert_eq!((bench.now(), lists(&bench)), ("1", [vec![], vec!["2"], vec!["w", "x"]]));
        // With nothing playing it plays from its first song.
        let mut bench = Bench::with(session_of(None, vec![], vec![]));
        assert_eq!(bench.taps(Tap::AddToQueue { songs: songs(), page: Some(Page::Album(1)) })[0], "play w from 0");
        assert_eq!((bench.told(), bench.next()), (vec!["add the album from 0 end".into()], vec!["x"]));
    }

    #[test]
    fn songs_added_last_to_a_shuffled_queue_are_mixed_here_but_in_auralis_style() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Shuffle { on: true });
        assert_eq!(bench.next(), ["c", "d", "b", "p"]);
        bench.taps(put_last(list(&["x", "y", "z"])));
        assert_eq!(bench.next(), ["c", "d", "b", "y", "z", "x", "p"]);
        assert_eq!(bench.told(), ["add 3 end", "shuffle"]);
        bench.taps(Tap::Shuffle { on: false });
        assert_eq!(bench.next(), ["b", "c", "d", "x", "y", "z", "p"]);
        let mut bench = Bench::plays(styled(Style::Auralis, queue_with(&["b"], &[])));
        bench.taps(Tap::Shuffle { on: true });
        bench.taps(put_last(list(&["x", "y", "z"])));
        assert_eq!((bench.next(), bench.told()), (vec!["b", "x", "y", "z"], vec!["add 3 end".into()]));
    }

    #[test]
    fn songs_go_in_as_they_are_beside_an_album_that_is_kept_shuffled() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Clear);
        let songs = list(&["w", "x", "y", "z"]);
        bench.taps(Tap::PlayList { songs, from: 1, page: Some(Page::Album(1)), shuffle: Some(true) });
        bench.told();
        bench.taps(put_last(list(&["1", "2", "3"])));
        assert_eq!((bench.next(), bench.told()), (vec!["y", "z", "w", "1", "2", "3"], vec!["add 3 end".into()]));
        bench.taps(play_list(list(&["4", "5", "6"]), 1));
        assert_eq!((bench.now(), bench.next()), ("5", vec!["6", "1", "2", "3"]));
        assert_eq!(bench.told(), ["add 2 now"]);
    }

    #[test]
    fn the_first_of_the_songs_added_plays_when_nothing_does_shuffled_or_not() {
        for tap in [put_last(list(&["x", "y", "z"])), put_next(list(&["x", "y", "z"]))] {
            let session = Session { shuffle: true, ..session_of(None, vec![], vec![]) };
            let mut bench = Bench::with(rules::received(session, None));
            bench.taps(tap);
            assert_eq!(bench.now(), "x");
            assert!(matches!(&bench.told[0], Told::Add { start: Some(0), .. }), "{:?}", bench.told);
        }
    }

    #[test]
    fn a_song_put_somewhere_by_hand_stays_there_when_shuffle_goes_off() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Shuffle { on: true });
        assert_eq!(bench.next(), ["c", "d", "b", "p"]);
        bench.taps(put_next(list(&["x"])));
        bench.taps(put_before("b", "c"));
        assert_eq!(bench.next(), ["x", "b", "c", "d", "p"]);
        bench.taps(put_before("d", "b"));
        assert_eq!(bench.next(), ["x", "d", "b", "c", "p"]);
        bench.taps(Tap::Shuffle { on: false });
        assert_eq!(bench.next(), ["x", "d", "b", "c", "p"]);
    }

    #[test]
    fn a_song_that_came_round_stays_at_the_end_when_shuffle_goes_off() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Shuffle { on: true });
        bench.taps(one(Repeat::Queue));
        assert_eq!(bench.next(), ["c", "d", "b", "a"]);
        bench.taps(Tap::Next);
        bench.taps(Tap::Next);
        assert_eq!(bench.next(), ["b", "a", "c", "d"]);
        bench.taps(Tap::Shuffle { on: false });
        assert_eq!(bench.next(), ["b", "a", "c", "d"]);
    }

    // ── What the server says ────────────────────────────────────────────────

    #[test]
    fn the_picks_are_read_for_and_loaded_once_they_come() {
        let mut bench = Bench::plays(queue_with(&["b"], &[]));
        assert_eq!(bench.taps(Tap::Next), ["play b from 0", "read in 4"]);
        assert_eq!(bench.hears("b", 1.0), [""; 0]);
        let mut session = bench.player.session.clone().unwrap();
        // Not yet.
        assert_eq!(bench.answers(session.clone()), ["read in 4"]);
        session.upcoming = vec![pick("p"), pick("q")];
        assert_eq!(bench.answers(session), ["load p"]);
        assert_eq!(bench.next(), ["p", "q"]);
        assert!(bench.shown.as_ref().unwrap().following[0].autoplay);
        assert_eq!(bench.advances("p"), ["load q"]);
    }

    #[test]
    fn picks_that_come_after_the_end_play_on() {
        let mut bench = Bench::plays(queue_with(&[], &[]));
        assert_eq!(bench.does(Event::Finished), ["stop", "read in 0"]);
        assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
        assert_eq!(bench.answers(queue_with(&[], &[])), ["read in 4"]);
        assert_eq!(bench.answers(queue_with(&[], &["p"]))[0], "play p from 0");
        // Much later, nobody waits for them.
        let mut bench = Bench::plays(queue_with(&[], &[]));
        bench.does(Event::Finished);
        bench.world.now = 40_000;
        assert_eq!(bench.answers(queue_with(&[], &["p"])), [""; 0]);
        assert_eq!((bench.next(), bench.state()), (vec!["p"], (false, false)));
        assert_eq!(bench.taps(Tap::Play)[0], "play p from 0");
    }

    #[test]
    fn a_queue_that_ran_out_says_so_and_plays_its_last_song_again() {
        let mut bench = Bench::plays(queue_with(&[], &[]));
        bench.does(Event::Finished);
        for _ in 0..MOST_LOOKS {
            assert_eq!(bench.answers(queue_with(&[], &[])), ["read in 4"]);
        }
        bench.answers(queue_with(&[], &[]));
        assert_eq!(bench.notice(), Some(Notice::RanOut { title: "a".into() }));
        assert_eq!(bench.taps(Tap::Play), ["play a from 0"]);
    }

    #[test]
    fn an_answer_never_breaks_off_what_plays() {
        let mut bench = Bench::playing();
        let other = session_of(Some(song("z")), vec![song("a"), song("y")], vec![song("a"), song("y")]);
        // The server has not gone on to a yet, so y is what follows it.
        assert_eq!(bench.answers(other), ["load y", "read in 4"]);
        assert_eq!((bench.now(), bench.next(), bench.state()), ("a", vec!["y"], (true, false)));
    }

    #[test]
    fn an_answer_from_before_a_tap_does_not_undo_it() {
        let mut bench = Bench::playing();
        let before = bench.player.changes();
        bench.taps(Tap::Remove { ids: vec!["b".into()] });
        assert_eq!(bench.answers_as_of(before, queue_with(&["b", "c", "d"], &["p"])), [""; 0]);
        assert_eq!(bench.next(), ["c", "d", "p"]);
        // Nor does one while the server has yet to be told of something.
        let event = Event::Answer {
            session: Some(Box::new(queue_with(&["b"], &[]))),
            asked: bench.player.changes(),
            all_told: false,
        };
        assert_eq!(bench.does(event), [""; 0]);
        assert_eq!(bench.next(), ["c", "d", "p"]);
    }

    // ── Two queues, and who is signed in ────────────────────────────────────

    #[test]
    fn a_switch_pauses_one_queue_and_plays_the_other_on() {
        let mut session = with_spoken(queue_with(&["b"], &["p"]), Some(spoken("talk")), vec![]);
        session.queues.spoken.position = Some(Position { ms: 90_000, taken_at: 1 });
        let mut bench = Bench::plays(session);
        bench.hears("a", 20.0);
        assert_eq!(bench.taps(Tap::Switch { queue: QueueType::Spoken })[0], "play talk from 90");
        assert_eq!(bench.told(), ["a at 20000, 2 heard, paused", "switch"]);
        // The song is paused and not over, so it is not behind.
        assert_eq!((bench.now(), bench.heard()), ("talk", vec![]));
        assert_eq!(bench.taps(Tap::Switch { queue: QueueType::Music })[0], "play a from 20");
    }

    #[test]
    fn a_switch_to_an_empty_queue_plays_what_the_server_picks() {
        let mut bench = Bench::playing();
        assert_eq!(bench.taps(Tap::Switch { queue: QueueType::Spoken }), ["stop"]);
        assert_eq!(bench.now(), "nothing");
        let mut session = with_spoken(queue_with(&["b"], &[]), Some(spoken("talk")), vec![]);
        session.active = QueueType::Spoken;
        assert_eq!(bench.answers(session)[0], "play talk from 0");
    }

    #[test]
    fn it_goes_on_after_a_restart_from_where_it_was() {
        let mut bench = Bench::playing();
        bench.advances("b");
        bench.hears("b", 30.0);
        let kept = serde_json::to_value(bench.player.kept(&bench.world).unwrap()).unwrap();
        let mut again = Bench::default();
        again.does(Event::SignedIn { kept: Some(Box::new(serde_json::from_value(kept).unwrap())) });
        assert_eq!((again.now(), again.heard(), again.state()), ("b", vec!["a"], (false, false)));
        assert_eq!(again.shown.as_ref().unwrap().position, 30.0);
        assert_eq!(again.taps(Tap::Play), ["play b from 30"]);
    }

    #[test]
    fn a_sign_out_tells_what_was_heard_and_lets_go_of_everything() {
        let mut bench = Bench::playing();
        let before = bench.player.changes();
        assert_eq!(bench.does(Event::SignedOut), ["stop"]);
        assert_eq!((bench.told(), bench.shown.is_none()), (vec!["a at 1000, 1 heard, paused".into()], true));
        assert_eq!(bench.player.kept(&bench.world), None);
        // An answer that was still on its way, and a tap, find nothing.
        assert_eq!(bench.answers_as_of(before, queue_with(&["b"], &[])), [""; 0]);
        assert_eq!(bench.taps(Tap::Play), [""; 0]);
        assert!(bench.shown.is_none());
    }

    // ── Each play once ──────────────────────────────────────────────────────

    fn started_at_0() -> Bench {
        let mut bench = Bench::with(queue_with(&["b", "c", "d"], &["p"]));
        bench.taps(Tap::Play);
        bench
    }

    #[test]
    fn a_song_heard_whole_is_one_play_and_one_skipped_another() {
        let mut bench = started_at_0();
        bench.hears_on("a", 0, 20);
        assert_eq!(bench.over(), [""; 0]);
        // Told as it goes, for when the app's end cuts it off.
        assert_eq!(bench.hearing.as_ref().map(|play| (play.at, play.listened)), Some((0, 15.0)));
        bench.hears_on("a", 20, 60);
        bench.advances("b");
        assert_eq!(bench.over(), ["a from 0, 60 to 60"]);
        bench.hears_on("b", 0, 5);
        bench.taps(Tap::Next);
        assert_eq!(bench.over(), ["b from 60000, 5 to 5"]);
        // One left before a second of it was heard is none.
        bench.taps(Tap::Next);
        assert_eq!(bench.over(), [""; 0]);
    }

    #[test]
    fn a_song_paused_or_wound_back_is_the_same_play() {
        let mut bench = started_at_0();
        bench.hears_on("a", 0, 30);
        bench.taps(Tap::Pause);
        bench.world.now += 60_000;
        bench.taps(Tap::Play);
        bench.taps(Tap::Seek { to: 0.0 });
        bench.hears_on("a", 0, 60);
        bench.does(Event::Finished);
        assert_eq!(bench.over(), ["a from 0, 90 to 60"]);
    }

    #[test]
    fn a_song_heard_to_its_end_and_from_its_start_again_is_two() {
        // The engine repeats it by itself, and says so only by where it is.
        let mut bench = started_at_0();
        bench.taps(one(Repeat::One));
        bench.hears_on("a", 0, 60);
        bench.hears_on("a", 0, 60);
        bench.hears_on("a", 0, 5);
        bench.taps(Tap::Next);
        // The server counts the entry once by its positions, so the others are told as its own.
        assert_eq!(
            bench.over(),
            ["a from 0, 60 to 60", "a from 60000, 60 to 60, again", "a from 120000, 5 to 5, again"]
        );
        // By hand, near its end.
        let mut bench = started_at_0();
        bench.hears_on("a", 0, 58);
        bench.taps(Tap::Back);
        bench.hears_on("a", 0, 10);
        bench.taps(Tap::Next);
        assert_eq!(bench.over(), ["a from 0, 58 to 58", "a from 58000, 10 to 10, again"]);
        // Once more after nothing followed.
        let mut bench = Bench::with(queue_with(&[], &[]));
        bench.taps(Tap::Play);
        bench.hears_on("a", 0, 60);
        bench.does(Event::Finished);
        assert_eq!(bench.over(), ["a from 0, 60 to 60"]);
        bench.taps(Tap::Play);
        bench.hears_on("a", 0, 60);
        bench.does(Event::Finished);
        assert_eq!(bench.over(), ["a from 60000, 60 to 60, again"]);
    }

    #[test]
    fn each_round_of_a_queue_that_repeats_is_a_play_the_server_counts() {
        let mut bench = Bench::with(queue_with(&["b"], &[]));
        bench.taps(one(Repeat::Queue));
        bench.taps(Tap::Play);
        for (title, next) in [("a", "b"), ("b", "a"), ("a", "b")] {
            bench.hears_on(title, 0, 60);
            bench.advances(next);
        }
        assert_eq!(bench.over(), ["a from 0, 60 to 60", "b from 60000, 60 to 60", "a from 120000, 60 to 60"]);
        // Back goes to a new entry of the same song.
        bench.taps(Tap::Back);
        bench.hears_on("a", 0, 5);
        bench.taps(Tap::Next);
        assert_eq!(bench.over(), ["a from 180000, 5 to 5"]);
    }

    #[test]
    fn a_restart_goes_on_with_the_same_play() {
        let mut bench = started_at_0();
        bench.hears_on("a", 0, 30);
        let kept = bench.player.kept(&bench.world).unwrap();
        let restarted = |kept: &Kept| {
            let kept = serde_json::from_value(serde_json::to_value(kept).unwrap()).unwrap();
            let mut again = Bench::default();
            again.world.now = 500_000;
            again.does(Event::SignedIn { kept: Some(Box::new(kept)) });
            again
        };
        let mut again = restarted(&kept);
        again.answers(queue_with(&["b"], &[]));
        again.taps(Tap::Play);
        again.hears_on("a", 30, 60);
        again.does(Event::Finished);
        assert_eq!(again.over(), ["a from 0, 60 to 60"]);
        // Left alone, it is over with the next song, and its place is told for the server to count it by.
        let mut again = restarted(&kept);
        again.taps(Tap::Next);
        assert_eq!(again.over(), ["a from 0, 30 to 30"]);
        assert_eq!(again.told(), ["a at 30000, 0 heard, paused", "started b"]);
        // What an installed version kept says nothing of it, nor does what is not to be told.
        let mut before = serde_json::to_value(&kept).unwrap();
        before.as_object_mut().unwrap().retain(|name, _| name != "hearing" && name != "counted");
        for kept in [serde_json::from_value(before).unwrap(), kept.untold()] {
            let mut again = restarted(&kept);
            again.taps(Tap::Play);
            again.hears_on("a", 30, 40);
            again.taps(Tap::Next);
            assert_eq!(again.over(), ["a from 500000, 10 to 40"]);
        }
    }

    #[test]
    fn a_sign_out_says_what_was_heard_and_not_that_it_is_over() {
        let mut bench = started_at_0();
        bench.hears_on("a", 0, 10);
        bench.does(Event::SignedOut);
        assert_eq!((bench.hearing.map(|play| play.listened), bench.plays.len()), (Some(10.0), 0));
    }

    // ── What the page reads and writes ──────────────────────────────────────

    #[test]
    fn the_page_gets_the_player_whole() {
        let mut bench = Bench::plays(queue_with(&["b"], &[]));
        bench.world.cannot_play = vec!["b"];
        bench.taps(one(Repeat::Queue));
        bench.taps(Tap::Next);
        let shown = serde_json::to_value(bench.shown.as_ref().unwrap()).unwrap();
        let row = |id: &str, again: serde_json::Value| {
            let mut row = json!({
                "itemId": id, "ref": { "source": "jellyfin", "id": format!("song{id}") }, "title": id, "sub": null,
                "duration": 60.0, "queue": "music", "art": null, "autoplay": false,
            });
            if !again.is_null() {
                row["again"] = again;
            }
            row
        };
        let listed_as = |list: &str, mut row: serde_json::Value| {
            row["list"] = json!(list);
            row
        };
        assert_eq!(
            shown,
            json!({
                "active": "music",
                "currents": { "music": row("a", json!(1)), "spoken": null },
                "asks": [],
                "begun": 2,
                "heard": [row("a", json!(null))],
                "following": [listed_as("user", row("b", json!(1))), row("a", json!(2))],
                "style": "youtube",
                "frames": {
                    "music": {
                        "from": null, "going": null, "groups": [], "waits": 1, "place": null,
                        "more": { "user": 0, "context": 0, "line": 0 },
                    },
                    "spoken": {
                        "from": null, "going": null, "groups": [], "waits": 0, "place": null,
                        "more": { "user": 0, "context": 0, "line": 0 },
                    },
                },
                "shuffle": false, "repeat": "queue", "stopsAfterThis": false,
                "playing": true, "loading": true, "position": 0.0, "whole": null, "ends": null, "speed": null,
                "notice": { "kind": "skipped", "title": "b", "inARow": 1 },
            })
        );
    }

    #[test]
    fn a_tap_is_read_as_the_page_writes_it() {
        let read = |tap| serde_json::from_value::<Tap>(tap).unwrap();
        assert_eq!(read(json!({ "type": "jump", "id": "b" })), jump("b"));
        assert_eq!(read(json!({ "type": "stopAfterThis", "on": true })), Tap::StopAfterThis { on: true });
        assert_eq!(read(json!({ "type": "repeat", "mode": "one" })), one(Repeat::One));
        let song = json!({
            "ref": { "source": "jellyfin", "id": "songx" }, "title": "x", "sub": null, "duration": 60, "art": null,
        });
        assert_eq!(
            read(json!({
                "type": "playList", "from": 0, "songs": [song], "page": { "kind": "playlist", "id": 7 }, "shuffle": false,
            })),
            Tap::PlayList { songs: list(&["x"]), from: 0, page: Some(Page::Playlist(7)), shuffle: Some(false) }
        );
        assert_eq!(
            read(json!({ "type": "addToQueue", "songs": [song], "page": { "kind": "album", "id": 5 } })),
            Tap::AddToQueue { songs: list(&["x"]), page: Some(Page::Album(5)) }
        );
        assert_eq!(
            read(json!({ "type": "playList", "from": 0, "songs": [song] })),
            play_list(list(&["x"]), 0)
        );
        let show = Media { source: "abs".into(), id: "show".into() };
        let sort = Some("newest".into());
        let of = Of { kind: OfKind::Show, media: Some(show), list: None, at: None, sort, seed: None };
        let media = Media { source: "abs".into(), id: "one".into() };
        assert_eq!(
            read(json!({
                "type": "playItem", "ref": { "source": "abs", "id": "one" }, "from": 12.5,
                "of": { "kind": "show", "ref": { "source": "abs", "id": "show" }, "sort": "newest" },
            })),
            Tap::PlayItem { media, from: Some(12.5), of: Some(of) }
        );
        let chapters = vec![Chapter { title: "one".into(), start: 0.0, end: 9.5 }];
        assert_eq!(
            read(json!({
                "type": "queueItem", "how": "end", "item": song,
                "chapters": [{ "title": "one", "start": 0, "end": 9.5 }],
            })),
            Tap::QueueItem { item: listed("x"), chapters, how: How::End }
        );
        assert_eq!(read(json!({ "type": "skip", "by": -15 })), Tap::Skip { by: -15.0 });
        assert_eq!(read(json!({ "type": "move", "id": "b", "before": "a" })), put_before("b", "a"));
        assert_eq!(read(json!({ "type": "move", "id": "b", "after": "a" })), put_behind("b", "a"));
    }

    /// Music in Auralis style: a song put next, an album played from, and one lined up.
    fn layered() -> Bench {
        let mut bench = Bench::plays(styled(Style::Auralis, queue_with(&[], &[])));
        bench.taps(play_whole(&["p", "q", "r"], 0, Page::Album(1)));
        bench.taps(put_next(list(&["n"])));
        bench.taps(Tap::AddToQueue { songs: list(&["x", "y"]), page: Some(Page::Playlist(1)) });
        bench
    }

    #[test]
    fn the_page_is_told_which_list_each_entry_waits_in_and_what_it_came_with() {
        let bench = layered();
        let shown = bench.shown.as_ref().unwrap();
        let told: Vec<_> = shown.following.iter().map(|row| (row.item.title.as_str(), row.list)).collect();
        let (user, context, line) = (Some(List::User), Some(List::Context), Some(List::Line));
        assert_eq!(told, [("n", user), ("q", context), ("r", context), ("x", line), ("y", line)]);
        let frame = &shown.frames.music;
        assert_eq!((frame.waits, frame.place, shown.style), (5, None, Style::Auralis));
        let came = |at: usize| frame.groups.iter().find(|group| Some(&group.id) == shown.following[at].item.group.as_ref());
        assert_eq!(came(1).unwrap().from, frame.from);
        assert!(came(0).is_none() && came(3).unwrap().from.is_some() && came(3).unwrap().from != frame.from);
    }

    #[test]
    fn an_entry_can_be_put_at_the_end_of_a_list_that_another_follows() {
        let mut bench = layered();
        let id = |bench: &Bench, at: usize| bench.shown.as_ref().unwrap().following[at].item.id().to_string();
        let (n, r, y) = (id(&bench, 0), id(&bench, 2), id(&bench, 4));
        bench.taps(put_behind(&y, &n));
        assert_eq!(lists(&bench), [vec!["n", "y"], vec!["q", "r"], vec!["x"]]);
        bench.taps(put_behind(&n, &r));
        assert_eq!(lists(&bench), [vec!["y"], vec!["q", "r", "n"], vec!["x"]]);
        let moved = |id: &String, before: &String| Told::Move { item_id: id.clone(), before: Some(before.clone()) };
        assert_eq!(bench.told, [moved(&n, &r), moved(&r, &n)]);
        assert_eq!(bench.taps(put_behind(&n, &n)), [""; 0]);
    }

    #[test]
    fn the_queue_that_is_paused_says_where_and_how_much_waits() {
        let mut s = with_spoken(queue_with(&["b"], &[]), Some(spoken("tale")), vec![spoken("two"), spoken("three")]);
        s.queues.spoken.position = Some(Position { ms: 12_500, taken_at: 1 });
        let mut bench = Bench::plays(s);
        let frame = |bench: &Bench| bench.shown.as_ref().unwrap().frames.spoken.clone();
        assert_eq!((frame(&bench).place, frame(&bench).waits), (Some(12.5), 2));
        // What is put next there waits before the one it was paused on, and that one is still the one it is on.
        let item = Song { media: spoken("new").item.named.media, ..listed("new") };
        bench.taps(Tap::QueueItem { item, chapters: vec![], how: How::Next });
        assert_eq!((frame(&bench).place, frame(&bench).waits), (Some(12.5), 3));
        assert_eq!(bench.shown.as_ref().unwrap().currents.spoken.as_ref().unwrap().item.title, "tale");
        bench.taps(Tap::Switch { queue: QueueType::Spoken });
        let shown = bench.shown.as_ref().unwrap();
        assert_eq!((shown.currents.spoken.as_ref().unwrap().item.title.as_str(), shown.position), ("tale", 12.5));
        assert_eq!(titles(&shown.following), ["new", "two", "three"]);
    }

    #[test]
    fn a_position_shows_nothing_new() {
        let mut bench = Bench::playing();
        let event = Event::Position { path: address("a"), at: 2.0, listened: 0.1 };
        assert_eq!(bench.player.handle(event, &mut bench.world), []);
        // Nor does a tap that changes nothing.
        assert_eq!(bench.player.handle(Event::Tap(Tap::Shuffle { on: false }), &mut bench.world), []);
    }

    // ── Audion's own queue ──────────────────────────────────────────────────

    impl Bench {
        /// Audion's queue plays `title` from its file, and was heard for `listened` seconds since the last of these.
        fn overhears(&mut self, title: &str, at: f64, listened: f64, playing: bool) -> Vec<String> {
            let song = Some(listed(title));
            self.does(Event::Overheard { song, path: format!("/audion/{title}"), at, listened, playing })
        }

        fn overhears_none(&mut self) -> Vec<String> {
            let path = "/audion/own.mp3".to_string();
            self.does(Event::Overheard { song: None, path, at: 1.0, listened: 1.0, playing: true })
        }

        /// The queue is Audion's, and a plays on.
        fn handed_over() -> Bench {
            let mut bench = Bench::playing();
            bench.player.lend(true);
            bench.does(Event::LetGo { sounds: true, clear: true });
            bench
        }
    }

    fn kinds(told: &[Told]) -> Vec<String> {
        let kind = |told| serde_json::to_value(told).unwrap()["type"].as_str().unwrap().to_string();
        told.iter().map(kind).collect()
    }

    #[test]
    fn a_song_handed_over_plays_on_and_nothing_is_left_queued() {
        let mut bench = Bench::playing();
        bench.player.lend(true);
        let handed = bench.player.handed().unwrap();
        assert_eq!(titles(&handed.shown.following), ["b", "c", "d", "p"]);
        assert_eq!(handed.unshuffled, ["b", "c", "d"]);
        let done = bench.does(Event::LetGo { sounds: true, clear: true });
        assert!(!done.iter().any(|what| ["stop", "pause"].contains(&what.as_str()) || what.starts_with("play")));
        assert_eq!(kinds(&bench.told), ["position", "clear"]);
        let adopted = bench.player.adopted();
        assert_eq!(adopted, Adopted { sounds: true, ended: false, playing: true, position: 1.0 });
        assert!(bench.next().is_empty());
    }

    #[test]
    fn a_shuffled_queue_is_handed_over_in_both_its_orders() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Shuffle { on: true });
        let handed = bench.player.handed().unwrap();
        assert_eq!(titles(&handed.shown.following), ["c", "d", "b", "p"]);
        assert_eq!(handed.unshuffled, ["b", "c", "d"]);
    }

    #[test]
    fn a_gapless_change_during_the_handover_is_followed_and_then_nothing_more_is_loaded() {
        let mut bench = Bench::playing();
        bench.player.lend(true);
        assert_eq!(bench.advances("b"), [""; 0]);
        assert_eq!(bench.now(), "b");
        assert!(bench.player.adopted().sounds);
        bench.hears("b", 2.0);
        assert_eq!(bench.does(Event::Finished), [""; 0]);
        assert_eq!(bench.player.adopted(), Adopted { sounds: false, ended: true, playing: true, position: 0.0 });
        assert_eq!(bench.over(), ["a from -1000, 1 to 1", "b from -1000, 1 to 2"]);
    }

    #[test]
    fn a_song_still_being_opened_or_tried_again_is_left_to_audion_s_queue_to_start() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Next);
        bench.player.lend(true);
        assert_eq!(bench.does(Event::LetGo { sounds: true, clear: true }), ["stop"]);
        assert_eq!(bench.player.adopted(), Adopted { sounds: false, ended: false, playing: true, position: 0.0 });

        let mut bench = Bench::playing();
        bench.hears("a", 30.0);
        assert_eq!(bench.does(Event::Failed { message: "Stream broke".into() }), ["stop", "wake in 2", "read in 0"]);
        bench.player.lend(true);
        // The time to try it again passes just then.
        assert_eq!(bench.wakes(), [""; 0]);
        bench.does(Event::LetGo { sounds: true, clear: true });
        assert_eq!(bench.player.adopted(), Adopted { sounds: false, ended: false, playing: true, position: 30.0 });
    }

    #[test]
    fn a_handover_that_comes_to_nothing_leaves_the_queue_as_it_was() {
        let mut bench = Bench::playing();
        bench.player.lend(true);
        assert_eq!(bench.does(Event::Kept), ["load b"]);
        assert_eq!(bench.next(), ["b", "c", "d", "p"]);
        // The song ended meanwhile.
        bench.player.lend(true);
        bench.does(Event::Finished);
        assert_eq!(bench.does(Event::Kept), ["play b from 0"]);
    }

    #[test]
    fn a_paused_song_is_handed_over_paused() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Pause);
        bench.player.lend(true);
        assert_eq!(bench.does(Event::LetGo { sounds: true, clear: true }), [""; 0]);
        assert_eq!(bench.player.adopted(), Adopted { sounds: true, ended: false, playing: false, position: 1.0 });
    }

    #[test]
    fn a_queue_that_repeats_leaves_nothing_to_come_round() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Repeat { mode: Repeat::Queue });
        bench.player.lend(true);
        bench.does(Event::LetGo { sounds: true, clear: true });
        assert_eq!(kinds(&bench.told), ["position", "clear", "repeat"]);
        assert!(bench.next().is_empty());
    }

    #[test]
    fn the_song_handed_over_is_told_as_one_play_with_what_follows_as_their_own() {
        let mut bench = Bench::handed_over();
        // The engine has it from where Auralis's queue had it play, and Audion's may give it another path.
        for at in 2..=20 {
            assert_eq!(bench.overhears("a", at.into(), 1.0, true), [""; 0]);
        }
        assert_eq!(bench.over(), [""; 0]);
        bench.overhears("x", 0.0, 0.0, true);
        assert_eq!(kinds(&bench.told), ["position", "add"]);
        assert!(matches!(&bench.told[1], Told::Add { refs, .. } if refs[0].media == listed("x").media));
        assert_eq!(bench.over(), ["a from -1000, 20 to 20"]);
        bench.overhears("x", 4.0, 4.0, true);
        bench.overhears("x", 5.0, 1.0, false);
        assert!(matches!(&bench.told[..], [Told::Position { paused: true, listened: 5.0, ms: 5000, .. }]));
        // Only the server has more of it than the song.
        assert!(bench.next().is_empty());
    }

    #[test]
    fn what_auralis_cannot_name_ends_the_song_before_it_and_is_not_told() {
        let mut bench = Bench::handed_over();
        bench.overhears_none();
        assert_eq!(kinds(&bench.told), ["position"]);
        assert_eq!(bench.over(), ["a from -1000, 1 to 1"]);
        bench.overhears_none();
        assert!(bench.told.is_empty() && bench.over().is_empty());
        // The same song once more is another play, which no command counts.
        bench.overhears("a", 1.0, 1.0, true);
        bench.overhears_none();
        assert_eq!(bench.over(), ["a from -1000, 1 to 1, again"]);
    }

    #[test]
    fn a_song_only_loaded_is_not_told() {
        let mut bench = Bench::handed_over();
        bench.overhears_none();
        bench.overhears("x", 40.0, 0.0, false);
        assert!(bench.told.is_empty());
    }

    #[test]
    fn a_song_heard_before_there_was_a_session_is_told_as_a_play_alone() {
        let mut bench = Bench::default();
        bench.player.lend(true);
        bench.overhears("x", 1.0, 1.0, true);
        assert!(bench.told.is_empty());
        bench.overhears_none();
        assert_eq!(bench.over(), ["x from -1000, 1 to 1, again"]);
    }

    #[test]
    fn once_audion_s_queue_ran_out_the_picks_after_the_last_song_told_play() {
        let mut bench = Bench::handed_over();
        bench.overhears("x", 1.0, 1.0, true);
        let id = bench.player.now.as_ref().unwrap().entry.id().to_string();
        let mut session = queue_with(&[], &["q"]);
        session.queues.music.current = Some(Item { named: Named { item_id: id, ..song("x").item.named }, ..song("x").item });
        session.currents.music = None;
        bench.answers(session);
        bench.overhears_none();
        bench.player.take_back();
        assert_eq!(bench.taps(Tap::GoOn)[0], "play q from 0");
        assert!(matches!(bench.told.last(), Some(Told::Started(named)) if named.item_id == "q"));
    }

    #[test]
    fn picks_still_to_come_are_waited_for_and_without_a_song_told_there_are_none() {
        let mut bench = Bench::handed_over();
        bench.overhears("x", 1.0, 1.0, true);
        bench.player.take_back();
        assert_eq!(bench.taps(Tap::GoOn), ["read in 0"]);
        let mut bench = Bench::with(session_of(None, vec![], vec![]));
        assert_eq!(bench.taps(Tap::GoOn), [""; 0]);
        assert!(matches!(bench.shown.unwrap().notice, Some(Notice::RanOut { .. })));
    }

    #[test]
    fn the_queue_audion_kept_is_taken_over_paused_where_it_was() {
        let mut bench = Bench::playing();
        bench.taps(Tap::Pause);
        let songs = ["x", "y", "z"].map(listed).to_vec();
        bench.taps(Tap::TakeList { songs, at: 42.0, shuffle: true, repeat: Repeat::Queue });
        assert_eq!(kinds(&bench.told), ["clear", "add", "shuffle", "shuffle", "repeat"]);
        assert_eq!((bench.now(), bench.next()), ("x", vec!["y", "z", "x"]));
        let shown = bench.shown.clone().unwrap();
        assert_eq!((shown.position, shown.playing, shown.shuffle, shown.repeat), (42.0, false, true, Repeat::Queue));
        assert_eq!(bench.taps(Tap::Play), ["play x from 42"]);
    }

    #[test]
    fn what_is_no_longer_to_be_told_is_forgotten_but_that_the_queue_is_emptied() {
        let mut bench = Bench::playing();
        bench.does(Event::Unlearned);
        assert_eq!(kinds(&bench.told), ["clear"]);
        bench.does(Event::SignedOut);
        assert!(bench.told.is_empty() && bench.over().is_empty());
    }

    // ── Outside the page ────────────────────────────────────────────────────

    fn signed(bench: &Bench) -> (String, f64, bool, bool) {
        let sign = bench.player.sign().unwrap();
        (sign.title, sign.position, sign.playing, sign.moves)
    }

    #[test]
    fn what_is_shown_outside_follows_what_plays() {
        let mut bench = Bench::with(queue_with(&["b"], &[]));
        assert_eq!(signed(&bench), ("a".into(), 0.0, false, false));
        bench.taps(Tap::Play);
        assert_eq!(signed(&bench), ("a".into(), 0.0, true, false));
        bench.hears("a", 4.0);
        assert_eq!(signed(&bench), ("a".into(), 4.0, true, true));
        bench.advances("b");
        assert_eq!(signed(&bench), ("b".into(), 0.0, true, true));
        // A wait to try it again is no pause, and the place stands still.
        bench.fails("b", "503");
        assert_eq!(signed(&bench), ("b".into(), 0.0, true, false));
        bench.taps(Tap::Shuffle { on: true });
        bench.taps(Tap::Repeat { mode: Repeat::Queue });
        let sign = bench.player.sign().unwrap();
        assert_eq!((sign.shuffle, sign.repeat, sign.skips_by_time), (true, Repeat::Queue, false));
        assert!(Player::default().sign().is_none());
    }

    #[test]
    fn it_is_about_to_play_until_the_server_has_nothing_more() {
        let mut bench = Bench::plays(queue_with(&[], &[]));
        bench.does(Event::Finished);
        assert_eq!((bench.state().0, signed(&bench).2), (false, true));
        for _ in 0..=MOST_LOOKS {
            bench.answers(queue_with(&[], &[]));
        }
        assert!(!signed(&bench).2);
    }

    #[test]
    fn a_book_is_shown_as_one_that_skips_by_time() {
        let mut bench = Bench::with(with_spoken(queue_with(&[], &[]), Some(spoken("tale")), vec![]));
        assert!(!bench.player.sign().unwrap().skips_by_time);
        bench.taps(Tap::Switch { queue: QueueType::Spoken });
        let sign = bench.player.sign().unwrap();
        assert_eq!((sign.title.as_str(), sign.skips_by_time), ("tale", true));
    }

    #[test]
    fn stopped_it_lets_go_of_the_song_and_plays_on_from_there() {
        let mut bench = Bench::playing();
        bench.hears("a", 30.0);
        assert_eq!(bench.taps(Tap::Stop), ["pause", "stop"]);
        assert_eq!(bench.state(), (false, false));
        assert_eq!(bench.told(), ["a at 30000, 2 heard, paused"]);
        assert_eq!(bench.taps(Tap::Play), ["play a from 30"]);
    }

    #[test]
    fn a_crash_of_the_engine_pauses_and_the_song_can_be_played_again() {
        for why in ["index out of bounds", "no such file: /tmp/x", "http://127.0.0.1/a"] {
            let mut bench = Bench::playing();
            bench.hears("a", 30.0);
            let message = format!("{CRASHED}, recovering: {why}");
            assert_eq!(bench.does(Event::Failed { message: message.clone() }), ["stop"]);
            assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
            assert_eq!(bench.notice(), Some(Notice::NoOutput { message }));
            assert_eq!(bench.taps(Tap::Play), ["play a from 30"]);
        }
    }
}
