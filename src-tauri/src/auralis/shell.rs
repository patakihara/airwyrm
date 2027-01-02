//! What runs the player of Auralis's queue: one thread that owns it and hears of everything in turn, a tap, a word
//! of the engine, an answer, and does what the player says to. One task beside it speaks with the server: it sends
//! the log and reads the session, a request at a time. Neither needs the page.
//!
//! The queue is Auralis's while someone is signed in whose songs may be told, to a server that has one. Audion's own
//! queue has it for a while when something plays that this one does not hold: the player is then `aside` until the
//! next tap, and only tells of the songs it hears that queue play. Which of the two has the engine is decided here
//! alone, and `plays_here` says it to all others.
//!
//! What plays goes over to Audion's queue without a stop, in two steps. At `HandOver` the engine gets nothing more to
//! follow, a change to the next song that is under way is waited for, and the page is told what it takes over. It
//! gets that ready while the player still hears all the engine says, and at `HandedOver` the engine is Audion's.
//!
//! While the engine is this queue's, so are the buttons outside the page and what is shown there (`remote.rs`).

use std::collections::HashMap;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam::channel::{self, Receiver, RecvTimeoutError, Sender};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{Notify, mpsc, oneshot};

use super::files::{file_of, read_kept, write_private};
use super::line::{Media, Of, OfKind, Outcome, Session, Skip, Speed, Whole};
use super::log::{self, Log, Next, SESSION};
use super::plays::{Listens, Play};
use super::queue::{Adopted, Effect, Event, Handed, Kept, Page, Planned, Player, Snapshot, Song, Tap, World};
use super::remote::{Board, Press, Sign};

/// How soon a change is on the disk, and how often where the song is, also while nobody sees the page.
const KEEP_CHANGE: Duration = Duration::from_secs(1);
const KEEP_PLACE: Duration = Duration::from_secs(5);
const KEEP_PLACE_UNSEEN: Duration = Duration::from_secs(60);
/// For how long a tap made before there is a session waits for it, unless the server turns out to be away sooner.
const TAP_WAITS: Duration = Duration::from_secs(10);
/// For how long what the server is still to say counts as about to play. The player gives it no longer either.
const HOPES: Duration = Duration::from_secs(30);
/// The wait before the session is asked for again. It doubles with each try.
const FIRST_REST: Duration = Duration::from_secs(10);
const LONGEST_REST: Duration = Duration::from_secs(60);

/// For how long a change to the next song is waited for as the queue is handed over. The song may still have to be
/// opened. After that, Audion's queue starts it.
const CHANGE_TAKES: Duration = Duration::from_secs(6);
/// How long the server may take for an answer before the player goes on as if it were away. The answer still counts.
const SLOW: Duration = Duration::from_secs(15);
/// How long the server may take to say what to pass over in an episode, how often it is asked, and the wait between. It
/// looks for the adverts in a podcast's file only once all of that is there.
const SKIPS_TAKE: Duration = Duration::from_secs(10);
const SKIPS_TRIES: u32 = 6;
const SKIPS_REST: Duration = Duration::from_secs(30);
/// How soon the page is to have its queue ready.
const PAGE_TAKES: Duration = Duration::from_secs(10);

/// Who is there to play for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    /// Whether Auralis has a queue for them that this app may play from.
    pub queue: bool,
    /// Whether it does: their songs are told too.
    pub owns: bool,
    /// Their Auralis id, once the server has said it.
    pub person: Option<String>,
}

/// What the player's thread reaches of the app.
pub trait Outside: World + Send + 'static {
    fn who(&self) -> Who;
    /// The server says that the sign-in is this person's.
    fn person_is(&self, person: String);
    /// Whether this queue plays now, and Audion's may not.
    fn plays_here(&self, here: bool);
    /// Has the engine do it. The effects that are not the engine's do not come here.
    fn engine(&mut self, effect: Effect);
    /// Has nothing follow what the engine plays. All it said until then is in the inbox once this returns. True when a
    /// change to the next song was under way already, of which it still speaks.
    fn settle(&mut self) -> bool;
    /// The song that is played from `path`, if Auralis has a name for it.
    fn song_at(&mut self, path: &str) -> Option<Song>;
    fn show(&self, shown: Option<Box<Snapshot>>);
    /// Shows this outside the page, or nothing any more. Asked only while this queue plays here, or as it ends.
    fn sign(&mut self, sign: Option<Sign>);
    /// The songs of the album that the library's song `track` is on, its place there, and the album. None when Auralis
    /// cannot name them all.
    fn album_with(&mut self, track: i64) -> Option<(Vec<Song>, usize, Option<Page>)>;
    /// Has Audion's queue play the library's song `track`, which this one cannot.
    fn play_as_own(&self, track: i64);
    /// The server is there again, for what else waits for it.
    fn reached(&self);
    /// Tells the page that this queue has the engine again, which it did not ask for.
    fn took_back(&self);
    /// Tells the page that this queue broke and let go of the engine, so that Audion's goes on with what plays.
    fn broke(&self);
    /// Has the page do this tap without this queue, which has no session and no server to get one from. Without a page,
    /// answers with the library's song that Audion's queue can play instead.
    fn give_up(&self, tap: Tap) -> Option<i64>;
    /// Whoever is signed in hears this song, or it is over.
    fn heard(&self, play: Play, over: bool);
}

/// What the player's thread hears.
pub enum Message {
    /// The sign-in, or what may be told, may have changed.
    Look,
    Tap(Tap),
    /// Of the buttons outside the page, and of the sound.
    Press(Press),
    Engine(Event),
    /// How fast the engine plays.
    Speed(f64),
    /// How fast a book or a show is to play, whichever queue it plays in.
    PlayAt(Speed),
    /// The network is there again.
    Online,
    /// The server answered something that was not asked for this queue.
    Reached,
    /// The server's session changed by something else asked of it.
    Changed,
    /// The person chose anew what to pass over.
    SkipsChosen,
    /// The server does not answer, also not to who is there.
    Unreached,
    /// Something else was shown outside the page.
    ShowAgain,
    /// Whether nobody sees the page.
    OutOfSight(bool),
    /// What Audion's queue has the engine play, or None once that is nothing.
    Overheard(Option<Overheard>),
    /// Audion's own queue is to play something else. Answered once this one is silent. With `clear`, no music that was
    /// still to come is kept.
    SetAside { clear: bool, done: oneshot::Sender<()> },
    /// Audion's own queue is to go on with what plays. Answered with None when this one does not have it.
    HandOver(oneshot::Sender<Option<Box<Handed>>>),
    /// It is ready to. Answered with None when that came too late. Unless it `tells`, songs are about to be told no more.
    HandedOver { tells: bool, reply: oneshot::Sender<Option<Adopted>> },
    Now(oneshot::Sender<Option<Snapshot>>),
    /// The server's answer, to who was there on that visit.
    Answered { visit: u64, event: Event },
    OtherPerson { visit: u64, person: String },
}

pub struct Overheard {
    pub path: String,
    pub at: f64,
    /// For how many seconds it was heard since the last of these.
    pub listened: f64,
    pub playing: bool,
}

/// How far a handover to Audion's queue is, and until when it may take.
enum Passing {
    /// The engine may be changing to the next song.
    Settling { reply: oneshot::Sender<Option<Box<Handed>>>, until: Instant },
    /// The page gets its queue ready.
    Handed { until: Instant },
}

/// What the task that speaks with the server hears.
enum Word {
    /// This is the log of who is there. The session is read only when their queue plays here.
    Open { visit: u64, log: Arc<Mutex<Log>>, reads: bool },
    Close,
    /// Find out whose the sign-in is.
    FindPerson,
    /// There is more in the log.
    Logged,
    /// Plan this book or episode, in the place of any other still to be planned.
    Plan(Media),
    /// Read the session after this long, in the place of a read still to come.
    Read { after: Duration },
    /// Ask again what to pass over in the episode that was planned last.
    SkipsChosen,
    /// The server may be reached again.
    Online,
    /// It was, by something else.
    Reached,
    /// Whether something plays. Without that, and with nothing to tell, a server that is away is not asked again.
    Plays(bool),
}

/// The player's thread, before it runs.
pub struct Shell<O> {
    outside: O,
    dir: PathBuf,
    player: Player,
    inbox: Receiver<Message>,
    talk: mpsc::UnboundedSender<Word>,
    /// The player's `changes`, for the task to say with its answers.
    changes: Arc<AtomicU64>,
    /// None until it was first looked.
    owns: Option<bool>,
    aside: bool,
    passing: Option<Passing>,
    /// What Audion's queue was last heard to play, by its path.
    overheard: Option<(String, Option<Song>)>,
    open: Option<Open>,
    /// Every log opened, as a request for one may still be under way when its person comes back.
    logs: HashMap<String, Arc<Mutex<Log>>>,
    visits: u64,
    /// Whether there is a session, and so whether taps do anything.
    has_session: bool,
    early: Vec<(Instant, Tap)>,
    /// Whether the server was not there when it was last asked for one.
    lacks_server: bool,
    wake: Option<(Instant, u64)>,
    keep: Option<Instant>,
    online: Arc<Notify>,
    board: Board,
    /// Whether the player itself put the song where it is, since that was last shown outside the page.
    placed: bool,
    /// Whether nobody has asked for this queue since the app started. Audion's may have been the one that played last,
    /// which only the page knows.
    is_new: bool,
    /// What was shown outside the page is put away, until something plays.
    is_away: bool,
    /// It was paused as another app needed the sound for a moment, and goes on after that.
    is_held: bool,
    /// Whether the page is out of sight.
    is_unseen: bool,
    speed: f64,
    /// Since when the server is to say what plays next.
    hopes: Option<Instant>,
    /// What the task was last told of whether something plays, and what the player last knew of whether the server is
    /// away.
    plays: bool,
    was_away: bool,
    /// The last thing done ended in a fault.
    faulted: bool,
}

/// Whose queue is open.
struct Open {
    person: String,
    /// Whether their songs are told.
    learns: bool,
    visit: u64,
    log: Arc<Mutex<Log>>,
}

/// An episode to ask for what to pass over in it.
struct Skipping {
    media: Media,
    /// None once it was asked for in vain too often. It is asked again when there is a network anew.
    at: Option<Instant>,
    tries: u32,
}

impl Skipping {
    fn new(media: Media) -> Self {
        Self { media, at: Some(Instant::now()), tries: 0 }
    }
}

/// The task that speaks with the server, before it runs.
pub struct Talk {
    words: mpsc::UnboundedReceiver<Word>,
    say: Sender<Message>,
    changes: Arc<AtomicU64>,
    to: Option<(u64, Arc<Mutex<Log>>)>,
    reads: bool,
    finds: bool,
    plan: Option<Media>,
    /// The episode last asked for that.
    spoken: Option<Media>,
    skips: Option<Skipping>,
    read: Option<Instant>,
    /// The server is left alone until then.
    rests: Option<Instant>,
    tries: u32,
    plays: bool,
    slow: Duration,
    online: Arc<Notify>,
}

/// The way to the player's thread, and what hears there.
pub fn way() -> (Sender<Message>, Receiver<Message>) {
    channel::unbounded()
}

/// The two that run the player: `Shell` on a thread of its own, and `Talk` as a task.
pub fn new<O: Outside>(
    outside: O,
    dir: PathBuf,
    (say, inbox): (Sender<Message>, Receiver<Message>),
) -> (Shell<O>, Talk) {
    let (talk, words) = mpsc::unbounded_channel();
    let changes = Arc::new(AtomicU64::new(0));
    let online = Arc::new(Notify::new());
    let shell = Shell {
        outside,
        dir,
        player: Player::default(),
        inbox,
        talk,
        changes: changes.clone(),
        owns: None,
        aside: false,
        passing: None,
        overheard: None,
        open: None,
        logs: HashMap::new(),
        visits: 0,
        has_session: false,
        early: Vec::new(),
        lacks_server: false,
        wake: None,
        keep: None,
        online: online.clone(),
        board: Board::default(),
        placed: false,
        is_new: true,
        is_away: false,
        is_held: false,
        is_unseen: false,
        speed: 1.0,
        hopes: None,
        plays: false,
        was_away: false,
        faulted: false,
    };
    let talk = Talk {
        words,
        say,
        changes,
        to: None,
        reads: false,
        finds: false,
        plan: None,
        spoken: None,
        skips: None,
        read: None,
        rests: None,
        tries: 0,
        plays: false,
        slow: SLOW,
        online,
    };
    (shell, talk)
}

impl<O: Outside> Shell<O> {
    pub fn run(mut self) {
        self.guarded(|shell| {
            shell.look();
            shell.sign();
        });
        loop {
            let message = match self.due() {
                Some(at) => self.inbox.recv_deadline(at),
                None => self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match message {
                Ok(message) => self.guarded(|shell| shell.hear(message)),
                Err(RecvTimeoutError::Timeout) => self.guarded(|shell| shell.pass(Instant::now())),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Does one thing. A fault in it is only that one's, but after two in a row what plays goes to Audion's queue.
    fn guarded(&mut self, does: impl FnOnce(&mut Self)) {
        // The panic itself is in the log already, by the app's hook.
        let faulted = catch_unwind(AssertUnwindSafe(|| does(self))).is_err();
        if faulted {
            tracing::error!("[AURALIS] the player broke at something it was told");
        }
        if std::mem::replace(&mut self.faulted, faulted) && faulted {
            self.faulted = false;
            self.breaks();
        }
    }

    /// Lets go of the engine and begins again from what was kept, aside until the next tap.
    fn breaks(&mut self) {
        tracing::error!("[AURALIS] the player broke again, so Audion's queue plays on");
        (self.player, self.open, self.has_session) = (Player::default(), None, false);
        (self.wake, self.keep, self.passing, self.hopes) = (None, None, None, None);
        self.early.clear();
        self.lies_aside();
        self.outside.engine(Effect::Stop);
        self.outside.engine(Effect::Loop(false));
        self.outside.plays_here(false);
        if catch_unwind(AssertUnwindSafe(|| self.look())).is_err() {
            tracing::error!("[AURALIS] nor does it begin again from what was kept");
        }
        self.outside.broke();
    }

    /// When there is something to do next without a word of anyone.
    fn due(&self) -> Option<Instant> {
        let hopes_end = self.hopes.map(|since| since + HOPES).filter(|at| *at > Instant::now());
        let wakes = self.wake.map(|(at, _)| at);
        wakes.into_iter().chain(self.keep).chain(self.passes_until()).chain(self.waits_until()).chain(hopes_end).min()
    }

    fn hear(&mut self, message: Message) {
        self.act_on(message);
        self.sign();
    }

    fn act_on(&mut self, message: Message) {
        match message {
            Message::Look => self.look(),
            Message::Tap(tap) => self.tapped(tap),
            Message::Press(press) => self.pressed(press),
            Message::Speed(speed) => self.speed = speed,
            Message::PlayAt(speed) => self.happens(Event::PlayAt(speed)),
            Message::Online => {
                self.lacks_server = false;
                self.tell(Word::Online);
                // What is being asked now went out over the network that is gone.
                self.online.notify_one();
            }
            Message::Reached => {
                self.lacks_server = false;
                self.tell(Word::Reached);
            }
            Message::Unreached => self.unreached(),
            Message::Changed => self.tell(Word::Read { after: Duration::ZERO }),
            Message::SkipsChosen => self.tell(Word::SkipsChosen),
            Message::ShowAgain => self.board.forget(),
            Message::OutOfSight(on) => self.is_unseen = on,
            Message::Engine(event) => {
                if !self.aside {
                    let plays = matches!(event, Event::Position { listened, .. } if listened > 0.0);
                    let turns = matches!(event, Event::Advanced { .. } | Event::Finished | Event::Failed { .. });
                    self.happens(event);
                    if plays {
                        self.keep_within(if self.is_unseen { KEEP_PLACE_UNSEEN } else { KEEP_PLACE });
                    }
                    if turns && matches!(self.passing, Some(Passing::Settling { .. })) {
                        self.settle();
                    }
                }
            }
            Message::Overheard(what) => self.overhear(what),
            Message::SetAside { clear, done } => {
                self.set_aside(clear);
                let _ = done.send(());
            }
            Message::HandOver(reply) => self.hand_over(reply),
            Message::HandedOver { tells, reply } => {
                let _ = reply.send(self.handed_over(tells));
            }
            Message::Now(reply) => {
                // A page that asks is one that has just started, and has no queue to go on with.
                self.keep_it();
                self.is_new = false;
                let _ = reply.send(self.player.snapshot());
            }
            Message::Answered { visit, event } if self.is_open(visit) => {
                if matches!(event, Event::Unreached) {
                    self.unreached();
                }
                if self.open.as_ref().is_some_and(|open| open.learns) {
                    self.happens(event);
                }
            }
            Message::OtherPerson { visit, person } if self.is_open(visit) => {
                self.outside.person_is(person);
                self.look();
            }
            Message::Answered { .. } | Message::OtherPerson { .. } => {}
        }
    }

    fn is_open(&self, visit: u64) -> bool {
        self.open.as_ref().is_some_and(|open| open.visit == visit)
    }

    /// What was to be done at a time that has come.
    fn pass(&mut self, now: Instant) {
        if let Some((_, turn)) = self.wake.take_if(|(at, _)| *at <= now) {
            self.happens(Event::Woken { turn });
        }
        if self.keep.is_some_and(|at| at <= now) {
            self.save();
        }
        if self.waits_until().is_some_and(|at| at <= now) {
            self.gives_up();
        }
        if self.passes_until().is_some_and(|at| at <= now) {
            match self.passing {
                Some(Passing::Settling { .. }) => {
                    self.happens(Event::LetGo { sounds: false, clear: false });
                    self.settled(true);
                }
                _ => self.keep_it(),
            }
        }
        self.sign();
    }

    // ── Whose queue it is ───────────────────────────────────────────────────

    fn look(&mut self) {
        let Who { queue, owns, person } = self.outside.who();
        if self.owns == Some(false) && owns {
            // Audion's queue has had it, and may be playing.
            self.lies_aside();
        }
        self.owns = Some(owns);
        let person = person.filter(|_| queue);
        let is_same = self.open.as_ref().map(|open| &open.person) == person.as_ref();
        if !is_same || self.open.as_ref().is_some_and(|open| open.learns != owns) {
            if is_same && !owns {
                self.unlearn();
            }
            self.leave();
            if let Some(person) = person {
                self.enter(person, owns);
            }
        }
        if self.open.is_none() {
            self.tell(if queue { Word::FindPerson } else { Word::Close });
        }
        if !owns {
            self.early.clear();
            self.is_held = false;
            if self.board.is_up() {
                self.outside.sign(None);
            }
        }
        self.outside.plays_here(owns && !self.aside);
    }

    fn enter(&mut self, person: String, learns: bool) {
        let log = self.logs.entry(person.clone()).or_insert_with(|| Arc::new(Mutex::new(Log::open(&self.dir, &person))));
        let log = log.clone();
        self.visits += 1;
        self.tell(Word::Open { visit: self.visits, log: log.clone(), reads: learns });
        let kept = Kept::deserialize(read_kept(&file_of(&self.dir, "queue", &person))).ok();
        self.open = Some(Open { person, learns, visit: self.visits, log });
        if learns {
            self.happens(Event::SignedIn { kept: kept.map(Box::new) });
            self.tell(Word::Read { after: Duration::ZERO });
        }
    }

    /// The player says a last time where it was, and falls silent. Only then is the log closed.
    fn leave(&mut self) {
        if self.open.is_none() {
            return;
        }
        self.passing = None;
        self.early.clear();
        self.save();
        self.happens(Event::SignedOut);
        self.open = None;
        (self.wake, self.keep) = (None, None);
        self.tell(Word::Close);
    }

    /// Nothing more is told of what was played, but that the queue is empty now.
    fn unlearn(&mut self) {
        if let (Some(open), Some(kept)) = (&self.open, self.player.kept(&self.outside)) {
            log::locked(&open.log).forget_music(|id| kept.has_spoken(id));
        }
        self.happens(Event::Unlearned);
    }

    // ── Audion's own queue ──────────────────────────────────────────────────

    fn lies_aside(&mut self) {
        self.aside = true;
        self.is_held = false;
        self.overheard = None;
        self.player.lend(true);
    }

    /// Lets go of the engine, for Audion's queue to play something else.
    fn set_aside(&mut self, clear: bool) {
        self.passing = None;
        if self.owns != Some(true) || self.aside {
            return;
        }
        self.wake = None;
        self.player.lend(true);
        self.happens(Event::LetGo { sounds: false, clear });
        self.outside.engine(Effect::Loop(false));
        // Once it has done that, what it plays is Audion's.
        self.outside.settle();
        self.lies_aside();
        self.save();
        self.outside.plays_here(false);
    }

    fn hand_over(&mut self, reply: oneshot::Sender<Option<Box<Handed>>>) {
        if self.owns != Some(true) || self.aside {
            let _ = reply.send(None);
            return;
        }
        self.wake = None;
        self.player.lend(true);
        self.passing = Some(Passing::Settling { reply, until: Instant::now() + CHANGE_TAKES });
        self.settle();
    }

    /// Goes on with the handover once the engine is done with the song before.
    fn settle(&mut self) {
        let changes = self.outside.settle();
        // What it says next may have come already, and then settles it.
        self.catch_up();
        self.settled(!changes);
    }

    fn settled(&mut self, is_settled: bool) {
        if let Some(Passing::Settling { reply, .. }) =
            self.passing.take_if(|passing| is_settled && matches!(passing, Passing::Settling { .. }))
        {
            self.passing = Some(Passing::Handed { until: Instant::now() + PAGE_TAKES });
            if reply.send(self.player.handed().map(Box::new)).is_err() {
                self.keep_it();
            }
        }
    }

    fn handed_over(&mut self, tells: bool) -> Option<Adopted> {
        self.passing.take_if(|passing| matches!(passing, Passing::Handed { .. }))?;
        self.outside.plays_here(false);
        // What the engine said while it was still this queue's is heard here, and nowhere else.
        self.outside.settle();
        self.catch_up();
        if !tells {
            self.unlearn();
        }
        self.happens(Event::LetGo { sounds: true, clear: tells });
        let adopted = self.player.adopted();
        self.lies_aside();
        self.save();
        Some(adopted)
    }

    /// The handover comes to nothing.
    fn keep_it(&mut self) {
        if self.passing.take().is_some() {
            self.happens(Event::Kept);
        }
    }

    fn passes_until(&self) -> Option<Instant> {
        match self.passing.as_ref()? {
            Passing::Settling { until, .. } | Passing::Handed { until } => Some(*until),
        }
    }

    fn catch_up(&mut self) {
        while let Ok(message) = self.inbox.try_recv() {
            self.act_on(message);
        }
    }

    fn overhear(&mut self, what: Option<Overheard>) {
        if !self.aside || self.owns != Some(true) {
            return;
        }
        let Some(Overheard { path, at, listened, playing }) = what else {
            self.overheard = None;
            let (path, at) = (String::new(), 0.0);
            return self.happens(Event::Overheard { song: None, path, at, listened: 0.0, playing: false });
        };
        if self.overheard.as_ref().is_none_or(|(known, _)| *known != path) {
            self.overheard = Some((path.clone(), self.outside.song_at(&path)));
        }
        let song = self.overheard.as_ref().and_then(|(_, song)| song.clone());
        self.happens(Event::Overheard { song, path, at, listened, playing });
    }

    // ── What happens ────────────────────────────────────────────────────────

    fn tapped(&mut self, tap: Tap) {
        if self.owns != Some(true) {
            return;
        }
        self.is_new = false;
        // Whoever taps may see that the network is back, before this has.
        self.tell(Word::Reached);
        if std::mem::take(&mut self.aside) {
            // From here on nothing of Audion's reaches the engine, and what did is stopped.
            self.outside.plays_here(true);
            self.player.take_back();
            self.outside.engine(Effect::Stop);
            self.outside.engine(Effect::Loop(false));
        }
        let pauses = matches!(tap, Tap::Pause | Tap::Stop);
        self.is_away |= tap == Tap::Stop;
        if self.has_session {
            self.happens(Event::Tap(tap));
        } else {
            self.early.push((Instant::now(), tap));
            if self.lacks_server {
                self.gives_up();
            }
        }
        if pauses || self.player.is_to_play() {
            self.is_held = false;
        }
    }

    /// Until when a tap waits for a session.
    fn waits_until(&self) -> Option<Instant> {
        self.early.first().map(|(since, _)| *since + TAP_WAITS)
    }

    fn unreached(&mut self) {
        self.lacks_server = !self.has_session;
        if self.lacks_server {
            self.gives_up();
        }
    }

    /// There will be no session soon. The last tap that chose something to play is done without one, as Audion's queue
    /// can. That one then has the engine until the next tap, also when the server is back meanwhile.
    fn gives_up(&mut self) {
        let chosen = std::mem::take(&mut self.early).into_iter().map(|(_, tap)| tap).rfind(|tap| {
            matches!(tap, Tap::PlayList { .. } | Tap::PlayNow { .. } | Tap::PlayRadio { .. } | Tap::PlaySpokenRadio { .. } | Tap::PlayItem { .. } | Tap::PlayMix { .. } | Tap::PlayListen { .. })
        });
        if let Some(track) = chosen.and_then(|tap| self.outside.give_up(tap)) {
            // Or what is pressed next would still come here.
            self.set_aside(true);
            self.outside.play_as_own(track);
        }
    }

    // ── Outside the page ────────────────────────────────────────────────────

    fn pressed(&mut self, press: Press) {
        match press {
            Press::Track(track) => return self.play_track(track),
            // From where the person is in it, which the server knows.
            Press::Item { media, show } => {
                let of = show.map(|show| Of { kind: OfKind::Show, media: Some(show), list: None, at: None, sort: None, seed: None });
                return self.chosen_outside(Tap::PlayItem { media, from: None, of });
            }
            _ => {}
        }
        // Audion's queue has come to play since it was pressed.
        if self.owns != Some(true) || self.aside {
            return;
        }
        let sign = self.sign_now();
        let plays = sign.as_ref().is_some_and(|sign| sign.playing);
        match press {
            Press::FocusLost { for_now } => {
                let goes_on = for_now && (plays || self.is_held);
                if plays {
                    self.tapped(Tap::Pause);
                }
                self.is_held = goes_on;
            }
            Press::FocusGained => {
                if self.is_held {
                    self.tapped(Tap::Play);
                }
            }
            Press::Unplugged => {
                self.is_held = false;
                if plays {
                    self.tapped(Tap::Pause);
                }
            }
            press => {
                if let Some(tap) = press.tap(sign.as_ref()) {
                    self.tapped(tap);
                }
            }
        }
    }

    /// Plays a song of the library with its album, from whichever queue can hold that.
    fn play_track(&mut self, track: i64) {
        if self.owns != Some(true) {
            return self.outside.play_as_own(track);
        }
        let Some((songs, from, page)) = self.outside.album_with(track) else {
            self.set_aside(true);
            return self.outside.play_as_own(track);
        };
        self.chosen_outside(Tap::PlayList { songs, from, page, shuffle: None });
    }

    /// Plays what was chosen without the page, which hears of it when its own queue had the engine.
    fn chosen_outside(&mut self, tap: Tap) {
        let takes_back = self.aside && self.owns == Some(true);
        self.tapped(tap);
        if takes_back {
            self.outside.took_back();
        }
    }

    fn sign_now(&mut self) -> Option<Sign> {
        let sign = self.player.sign()?;
        let hopes = sign.playing && !self.player.is_playing();
        self.hopes = hopes.then(|| self.hopes.unwrap_or_else(Instant::now));
        let is_hopeless = self.hopes.is_some_and(|since| since.elapsed() >= HOPES);
        Some(Sign { speed: self.speed, playing: sign.playing && !is_hopeless, ..sign })
    }

    /// Shows what there is to show outside the page, when that is news.
    fn sign(&mut self) {
        if self.owns != Some(true) || self.aside {
            return self.board.forget();
        }
        let sign = self.sign_now();
        if sign.as_ref().is_some_and(|sign| sign.playing) {
            (self.is_new, self.is_away) = (false, false);
        }
        if self.is_new {
            return;
        }
        let placed = std::mem::take(&mut self.placed);
        if let Some(news) = self.board.news(sign.filter(|_| !self.is_away), Instant::now(), placed) {
            self.outside.sign(news);
        }
    }

    fn happens(&mut self, event: Event) {
        // A speed says nothing of the songs that are not to be told.
        let tells_all = matches!(event, Event::Unlearned | Event::PlayAt(_));
        let mut words = Vec::new();
        let mut changed = false;
        let mut took_back = false;
        for effect in self.player.handle(event, &mut self.outside) {
            changed |= matches!(effect, Effect::Log(_) | Effect::Show(_));
            match effect {
                Effect::Log(commands) => {
                    if let Some(open) = self.open.as_ref().filter(|open| tells_all || !self.is_private(open)) {
                        log::locked(&open.log).add(commands);
                        words.push(Word::Logged);
                    }
                }
                Effect::TakeBack(id) => {
                    took_back |= self.open.as_ref().is_some_and(|open| log::locked(&open.log).take_back(&id));
                }
                Effect::Heard { play, over } => {
                    // Nothing goes out for who left, nor of a song from when that was turned off.
                    let who = self.outside.who();
                    if who.owns && who.person.as_ref() == self.open.as_ref().map(|open| &open.person) {
                        self.outside.heard(play, over);
                    }
                }
                Effect::Plan(media) => words.push(Word::Plan(media)),
                Effect::ReadSession { after } => words.push(Word::Read { after }),
                Effect::Wake { after, turn } => self.wake = Some((Instant::now() + after, turn)),
                Effect::Show(shown) => {
                    self.has_session = shown.is_some();
                    self.placed = true;
                    self.outside.show(shown);
                }
                of_engine if !self.aside => self.outside.engine(of_engine),
                _ => {}
            }
        }
        // Only what is in the log already counts as told once that is empty.
        self.changes.store(self.player.changes(), Ordering::Release);
        words.into_iter().for_each(|word| self.tell(word));
        let plays = self.player.is_to_play();
        if std::mem::replace(&mut self.plays, plays) != plays {
            self.tell(Word::Plays(plays));
        }
        let is_away = self.player.is_away();
        if std::mem::replace(&mut self.was_away, is_away) && !is_away {
            self.outside.reached();
        }
        if changed {
            self.keep_within(KEEP_CHANGE);
        }
        if took_back {
            self.happens(Event::TookBack);
        }
        if self.has_session {
            for (_, tap) in std::mem::take(&mut self.early) {
                self.happens(Event::Tap(tap));
            }
        }
    }

    /// Whether they turned it off that songs are told.
    fn is_private(&self, open: &Open) -> bool {
        let who = self.outside.who();
        !who.owns && who.person.as_ref() == Some(&open.person)
    }

    fn tell(&self, word: Word) {
        let _ = self.talk.send(word);
    }

    fn keep_within(&mut self, time: Duration) {
        let at = Instant::now() + time;
        self.keep = Some(self.keep.map_or(at, |before| before.min(at)));
    }

    fn save(&mut self) {
        self.keep = None;
        let (Some(open), Some(mut kept)) = (&self.open, self.player.kept(&self.outside)) else { return };
        if self.is_private(open) {
            kept = kept.untold();
        }
        if let Err(e) = write_private(&file_of(&self.dir, "queue", &open.person), &kept) {
            tracing::error!("[AURALIS] could not keep the queue: {e}");
        }
    }
}

impl Talk {
    /// Runs until the player's thread is gone.
    pub async fn run(mut self, server: &impl Listens) {
        let online = self.online.clone();
        loop {
            // All that was said comes first, as it may say that someone left.
            let word = match (self.words.try_recv(), self.due()) {
                (Ok(word), _) => Some(word),
                (Err(mpsc::error::TryRecvError::Disconnected), _) => return,
                (Err(_), None) => match self.words.recv().await {
                    Some(word) => Some(word),
                    None => return,
                },
                (Err(_), Some(at)) if at > Instant::now() => {
                    match tokio::time::timeout_at(at.into(), self.words.recv()).await {
                        Ok(Some(word)) => Some(word),
                        Ok(None) => return,
                        Err(_) => None,
                    }
                }
                (Err(_), Some(_)) => {
                    tokio::select! {
                        biased;
                        // It is asked again at once, and the server does nothing twice.
                        () = online.notified() => None,
                        word = self.ask(server) => word,
                    }
                }
            };
            if let Some(word) = word {
                self.hear(word);
            }
        }
    }

    fn hear(&mut self, word: Word) {
        match word {
            Word::Open { visit, log, reads } => {
                self.close();
                self.to = Some((visit, log));
                self.reads = reads;
            }
            Word::Close => self.close(),
            Word::FindPerson if self.finds => {}
            Word::FindPerson => {
                self.close();
                self.finds = true;
            }
            Word::Logged => {}
            Word::Plan(media) => (self.plan, self.spoken, self.skips) = (Some(media), None, None),
            Word::SkipsChosen => self.skips = self.spoken.clone().map(Skipping::new),
            Word::Read { after } => self.read = Some(Instant::now() + after),
            Word::Online => self.tries_anew(),
            Word::Reached if self.rests.is_some() => self.tries_anew(),
            Word::Reached => {}
            Word::Plays(plays) => self.plays = plays,
        }
    }

    fn tries_anew(&mut self) {
        self.answered();
        if let Some(skips) = &mut self.skips {
            (skips.at, skips.tries) = (Some(Instant::now()), 0);
        }
        if let Some((_, log)) = &self.to {
            log::locked(log).try_anew();
        }
    }

    fn close(&mut self) {
        (self.to, self.finds, self.plan, self.spoken, self.skips, self.read) = (None, false, None, None, None, None);
        self.answered();
    }

    fn logged(&self) -> bool {
        self.to.as_ref().is_some_and(|(_, log)| !log::locked(log).is_empty())
    }

    /// When the server is to be asked something next. None when there is nothing to ask, or when it is away and nobody
    /// would miss the answer: with nothing to tell and nothing playing, no timer wakes the phone. It is asked once
    /// something says that it may be there.
    fn due(&self) -> Option<Instant> {
        if self.rests.is_some() && !self.plays && !self.logged() {
            return None;
        }
        let reads = self.to.is_some() && self.reads;
        let at = if self.finds || self.logged() || reads && self.plan.is_some() {
            Some(Instant::now())
        } else {
            let skips = self.skips.as_ref().and_then(|skips| skips.at);
            self.read.into_iter().chain(skips).min().filter(|_| reads)
        };
        at.map(|at| self.rests.map_or(at, |rests| at.max(rests)))
    }

    /// Asks the one thing that comes first. The log goes before the session is read, as each answer to it has that. A
    /// plan has the server play what it is of, so the server is to know first how that came about. What to pass over
    /// comes last, and a word that comes while that is asked is given back.
    async fn ask(&mut self, server: &impl Listens) -> Option<Word> {
        if self.finds {
            match self.patiently(server.find_person()).await {
                Ok(person) => {
                    self.finds = false;
                    self.answered();
                    if person.is_some() {
                        let _ = self.say.send(Message::Look);
                    }
                }
                Err(e) => {
                    self.is_unreached();
                    self.rest(&e);
                }
            }
        } else if self.logged() {
            self.send(server).await;
        } else if let Some(media) = self.plan.clone() {
            self.plan(media, server).await;
        } else if self.read.is_none_or(|read| read > Instant::now()) {
            return self.find_skips(server).await;
        } else {
            self.read(server).await;
        }
        None
    }

    async fn send(&mut self, server: &impl Listens) {
        let Some((visit, log)) = self.to.clone() else { return };
        self.patiently(server.look_elsewhere()).await;
        let asked = self.changes.load(Ordering::Acquire);
        let sent = self.patiently(log::send(server, &log, now)).await;
        self.rests = None;
        match sent.then {
            Next::Nothing | Next::More => self.answered(),
            Next::Wait(wait) => {
                self.rests = Some(Instant::now() + wait);
                self.is_unreached();
            }
            // They hear of it from the sign-in.
            Next::SignedOut => self.to = None,
            Next::OtherPerson(person) => return self.is_other(visit, person),
        }
        if let Some(answer) = sent.taken {
            server.has_told();
            let dropped: Vec<String> =
                answer.results.iter().filter(|one| one.outcome == Outcome::Dropped).map(|one| one.id.clone()).collect();
            if !dropped.is_empty() {
                let _ = self.say.send(Message::Answered { visit, event: Event::Dropped(dropped) });
            }
            answer.session.iter().for_each(|session| server.has_queue(session));
            self.answer(visit, &log, answer.session, asked);
        }
    }

    async fn plan(&mut self, media: Media, server: &impl Listens) {
        let Some((visit, _)) = self.to.clone() else { return };
        let asked = server.ask(Method::POST, "/api/play", Some(json!({ "ref": media })));
        let plan = match self.patiently(asked).await {
            Ok((200, plan)) => {
                let has_parts = plan["meta"]["youtube"] == true || plan["meta"]["kind"] == "episode";
                self.spoken = has_parts.then(|| media.clone());
                self.skips = self.spoken.clone().map(Skipping::new);
                Whole::read(media.clone(), &plan).map_or(Planned::Refused, |whole| Planned::Whole(Box::new(whole)))
            }
            Ok((400 | 403 | 404 | 422, body)) if body["error"].is_string() => Planned::Refused,
            _ => Planned::Unreached,
        };
        self.plan = None;
        let _ = self.say.send(Message::Answered { visit, event: Event::Planned { media, plan } });
    }

    /// An episode plays whole until this is known, so nothing waits for it, and that it cannot be had says nothing of
    /// the server. A word, or a session to read, ends the wait, and then it is asked again: the server has the answer
    /// by then, or soon.
    async fn find_skips(&mut self, server: &impl Listens) -> Option<Word> {
        let (visit, _) = self.to.as_ref()?;
        let skips = self.skips.as_mut()?;
        let path = format!("/api/skips/{}", skips.media.key());
        let latest = Instant::now() + SKIPS_TAKE;
        let until = self.read.map_or(latest, |read| read.min(latest));
        let answer = tokio::select! {
            biased;
            word = self.words.recv() => return word,
            answer = tokio::time::timeout_at(until.into(), server.ask(Method::GET, &path, None)) => answer,
        };
        match answer {
            Ok(Ok((200, answer))) => {
                let (media, size) = (skips.media.clone(), answer["size"].as_u64());
                let event = Event::Skips { media, skips: Skip::read(&answer), size };
                let _ = self.say.send(Message::Answered { visit: *visit, event });
                self.skips = None;
            }
            // An older server has none to say.
            Ok(Ok((404, _))) => self.skips = None,
            Err(_) if until < latest => {}
            _ => {
                skips.tries += 1;
                skips.at = (skips.tries < SKIPS_TRIES).then(|| Instant::now() + SKIPS_REST);
                if skips.at.is_none() {
                    tracing::warn!("[AURALIS] what to pass over could not be asked");
                }
            }
        }
        None
    }

    /// Waits for what was `asked`. The player hears of it when that takes long.
    async fn patiently<T>(&self, asked: impl Future<Output = T>) -> T {
        tokio::pin!(asked);
        if let Ok(answer) = tokio::time::timeout(self.slow, &mut asked).await {
            return answer;
        }
        self.is_unreached();
        asked.await
    }

    fn is_unreached(&self) {
        let _ = self.say.send(match self.to {
            Some((visit, _)) => Message::Answered { visit, event: Event::Unreached },
            None => Message::Unreached,
        });
    }

    async fn read(&mut self, server: &impl Listens) {
        let Some((visit, log)) = self.to.clone() else { return };
        let asked = self.changes.load(Ordering::Acquire);
        let body = match self.patiently(server.ask(Method::GET, SESSION, None)).await {
            Ok((200, body)) if body["person"].is_string() => body,
            Ok((status, body)) => {
                // One of an older version has none, and nobody to have one waits for a sign-in.
                if matches!(status, 401 | 404) && body["error"].is_string() {
                    self.read = None;
                    return;
                }
                self.is_unreached();
                return self.rest(&format!("the server answered {status}"));
            }
            Err(e) => {
                self.is_unreached();
                return self.rest(&e);
            }
        };
        self.read = None;
        self.answered();
        let person = body["person"].as_str().unwrap_or_default();
        if person != log::locked(&log).person() {
            return self.is_other(visit, person.into());
        }
        let session = Session::deserialize(&body).ok();
        session.iter().for_each(|session| server.has_queue(session));
        self.answer(visit, &log, session, asked);
    }

    fn answer(&mut self, visit: u64, log: &Mutex<Log>, session: Option<Session>, asked: u64) {
        let all_told = log::locked(log).is_empty();
        if session.is_none() {
            tracing::warn!("[AURALIS] the session could not be read");
        }
        if all_told && asked != self.changes.load(Ordering::Acquire) {
            // It was changed as this was asked, and told with it. The player leaves such an answer aside.
            self.read.get_or_insert_with(Instant::now);
        }
        let session = session.map(Box::new);
        let _ = self.say.send(Message::Answered { visit, event: Event::Answer { session, asked, all_told } });
    }

    fn is_other(&mut self, visit: u64, person: String) {
        self.to = None;
        let _ = self.say.send(Message::OtherPerson { visit, person });
    }

    fn answered(&mut self) {
        (self.rests, self.tries) = (None, 0);
    }

    fn rest(&mut self, why: &str) {
        tracing::warn!("[AURALIS] the queue waits: {why}");
        let rest = FIRST_REST * 2u32.pow(self.tries.min(8));
        self.tries += 1;
        self.rests = Some(Instant::now() + rest.min(LONGEST_REST));
    }
}

/// Milliseconds since 1970.
pub fn now() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use serde_json::{Value, json};

    use super::super::files::tests::Folder;
    use super::super::line::tests::{pick, session_of, song, spoken, with_spoken};
    use super::super::line::{Command, Entry, Origin, OriginKind, Told, Track};
    use super::super::lists::Server;
    use super::super::plays::Listener;
    use super::super::queue::{Notice, Song, Sound};
    use super::super::rules::Luck;
    use super::super::line::Repeat;
    use super::*;

    /// The app, with what is done to it in the order it is done. The player's thread and the test share it.
    #[derive(Clone, Default)]
    struct App(Arc<Mutex<State>>);

    #[derive(Default)]
    struct State {
        who: Who,
        done: Vec<String>,
        shown: Option<Snapshot>,
        heard: Vec<(Play, bool)>,
        ids: usize,
        inbox: Option<Sender<Message>>,
        /// What is shown outside the page, and whether this queue plays here.
        signs: Vec<Option<Sign>>,
        here: bool,
        /// The songs of the album that each song of the library is on.
        album: Vec<Song>,
        /// The songs that are on this device.
        on_phone: Vec<String>,
        /// How often it was said that the server is there again.
        reached: usize,
        /// How many of the next questions for a song's file end in a panic.
        faults: usize,
        /// The taps the page was given for Audion's queue.
        given: Vec<Tap>,
        /// Without a page, the library's song that Audion's queue plays instead.
        instead: Option<i64>,
        /// What the engine says before it answers that nothing follows, and whether it is changing to the next song.
        says: Vec<Event>,
        changes: bool,
    }

    impl App {
        fn does(&self, what: String) {
            self.0.lock().unwrap().done.push(what);
        }

        fn done(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap().done)
        }

        /// What plays or is to play, and whether it does.
        fn shown(&self) -> Option<(String, bool)> {
            let state = self.0.lock().unwrap();
            let shown = state.shown.as_ref()?;
            Some((shown.currents.music.as_ref()?.item.title.clone(), shown.playing))
        }

        fn heard(&self) -> Vec<String> {
            let heard = std::mem::take(&mut self.0.lock().unwrap().heard);
            let heard = heard.into_iter().map(|(play, over)| {
                let title = play.item.trim_start_matches("jellyfin:song");
                format!("{title} for {}, {}", play.listened, if over { "over" } else { "playing" })
            });
            heard.collect()
        }

        fn is(&self, owns: bool, person: Option<&str>) {
            self.0.lock().unwrap().who = Who { queue: person.is_some() || owns, owns, person: person.map(str::to_string) };
        }
    }

    impl Luck for App {
        fn new_id(&mut self) -> String {
            let mut state = self.0.lock().unwrap();
            state.ids += 1;
            format!("new{}", state.ids)
        }
        fn below(&mut self, _: usize) -> usize {
            0
        }
    }

    impl World for App {
        fn now(&self) -> i64 {
            1
        }
        fn sound(&mut self, entry: &Entry) -> Option<Sound> {
            let faults = self.0.lock().unwrap().faults;
            if faults > 0 {
                self.0.lock().unwrap().faults -= 1;
                panic!("a fault of the test's");
            }
            let streamed = !self.0.lock().unwrap().on_phone.contains(&entry.item.title);
            Some(Sound { path: path(&entry.item.title), gain: None, streamed, part: None })
        }
        fn any_song(&mut self, _: &[Media]) -> Option<Song> {
            None
        }
        fn address(&mut self, media: &Media, track: &Track) -> Option<String> {
            Some(path(&format!("{}@{}", media.id.trim_start_matches("song"), track.offset)))
        }
        fn whole(&mut self, page: &Page, _: &[Song]) -> Option<Origin> {
            let media = Media { source: "jellyfin".into(), id: format!("{page:?}") };
            Some(Origin { kind: OriginKind::Album, media: Some(media), list: None, title: None })
        }
    }

    impl Outside for App {
        fn who(&self) -> Who {
            self.0.lock().unwrap().who.clone()
        }
        fn person_is(&self, person: String) {
            self.0.lock().unwrap().who.person = Some(person);
        }
        fn plays_here(&self, here: bool) {
            self.does(if here { "ours" } else { "not ours" }.into());
            self.0.lock().unwrap().here = here;
        }
        fn engine(&mut self, effect: Effect) {
            let name = |sound: Sound| sound.path.trim_start_matches("http://a/").to_string();
            self.does(match effect {
                Effect::Play { sound, from, .. } => format!("play {} from {from}", name(sound)),
                Effect::Load(sound) => format!("load {}", name(sound)),
                other => format!("{other:?}").to_lowercase(),
            });
        }
        fn settle(&mut self) -> bool {
            self.does("settle".into());
            let mut state = self.0.lock().unwrap();
            let says = std::mem::take(&mut state.says);
            says.into_iter().for_each(|event| state.inbox.as_ref().unwrap().send(Message::Engine(event)).unwrap());
            std::mem::take(&mut state.changes)
        }
        fn song_at(&mut self, path: &str) -> Option<Song> {
            path.strip_prefix("/audion/").map(listed)
        }
        fn show(&self, shown: Option<Box<Snapshot>>) {
            self.0.lock().unwrap().shown = shown.map(|shown| *shown);
        }
        fn heard(&self, play: Play, over: bool) {
            self.0.lock().unwrap().heard.push((play, over));
        }
        fn sign(&mut self, sign: Option<Sign>) {
            let mut state = self.0.lock().unwrap();
            assert!(state.here, "Audion's queue shows what is there now");
            state.signs.push(sign);
        }
        fn album_with(&mut self, track: i64) -> Option<(Vec<Song>, usize, Option<Page>)> {
            let album = self.0.lock().unwrap().album.clone();
            (track < album.len() as i64).then_some((album, track as usize, Some(Page::Album(1))))
        }
        fn play_as_own(&self, track: i64) {
            self.does(format!("audion plays {track}"));
        }
        fn reached(&self) {
            self.0.lock().unwrap().reached += 1;
        }
        fn took_back(&self) {
            self.does("tell the page".into());
        }
        fn broke(&self) {
            self.does("broke".into());
        }
        fn give_up(&self, tap: Tap) -> Option<i64> {
            let mut state = self.0.lock().unwrap();
            state.given.push(tap);
            state.instead
        }
    }

    fn path(title: &str) -> String {
        format!("http://a/{title}")
    }

    struct Bench {
        app: App,
        shell: Shell<App>,
        talk: Talk,
    }

    impl Bench {
        /// Kara is signed in, and has a queue.
        fn new(folder: &Folder) -> Bench {
            let app = App::default();
            app.is(true, Some("kara"));
            Bench::of(app, folder)
        }

        fn of(app: App, folder: &Folder) -> Bench {
            let way = way();
            app.0.lock().unwrap().inbox = Some(way.0.clone());
            let (shell, talk) = new(app.clone(), folder.0.clone(), way);
            let mut bench = Bench { app, shell, talk };
            bench.shell.look();
            bench
        }

        /// a plays from its start, with b and c queued and a pick after them.
        fn playing(folder: &Folder) -> Bench {
            let mut bench = Bench::new(folder);
            bench.answers(session());
            bench.taps(Tap::Play);
            bench.hears("a", 1.0);
            bench.app.done();
            bench
        }

        fn notice(&self) -> Option<Notice> {
            self.app.0.lock().unwrap().shown.as_ref().unwrap().notice.clone()
        }

        fn has_on_phone(&self, songs: &[&str]) {
            self.app.0.lock().unwrap().on_phone = songs.iter().map(|song| song.to_string()).collect();
        }

        fn ends(&mut self, title: &str) -> Vec<String> {
            self.hears(title, 6.0);
            self.shell.hear(Message::Engine(Event::Finished));
            self.app.done()
        }

        fn taps(&mut self, tap: Tap) -> Vec<String> {
            self.shell.hear(Message::Tap(tap));
            self.app.done()
        }

        fn presses(&mut self, name: &str) -> Vec<String> {
            self.shell.hear(Message::Press(Press::read(name).unwrap()));
            self.app.done()
        }

        /// What was shown outside the page since this was last asked.
        fn signs(&self) -> Vec<String> {
            let signs = std::mem::take(&mut self.app.0.lock().unwrap().signs);
            let signs = signs.into_iter().map(|sign| match sign {
                None => "nothing".into(),
                Some(Sign { title, position, playing, moves, .. }) => {
                    let state = if !playing { "paused" } else if moves { "plays" } else { "waits" };
                    format!("{title} {state} at {position}")
                }
            });
            signs.collect()
        }

        fn hears(&mut self, title: &str, at: f64) -> Vec<String> {
            self.shell.hear(Message::Engine(Event::Position { path: path(title), at, listened: 1.0 }));
            self.app.done()
        }

        fn looks(&mut self) -> Vec<String> {
            self.shell.hear(Message::Look);
            self.app.done()
        }

        fn sets_aside(&mut self) -> Vec<String> {
            let (done, mut silent) = oneshot::channel();
            self.shell.hear(Message::SetAside { clear: false, done });
            silent.try_recv().unwrap();
            self.app.done()
        }

        /// What Audion's queue is to go on from, by its songs, once the engine is ready for it.
        fn hands_over(&mut self) -> oneshot::Receiver<Option<Box<Handed>>> {
            let (reply, handed) = oneshot::channel();
            self.shell.hear(Message::HandOver(reply));
            handed
        }

        fn handed_over(&mut self) -> Option<Adopted> {
            self.goes_over(true)
        }

        fn goes_over(&mut self, tells: bool) -> Option<Adopted> {
            let (reply, mut adopted) = oneshot::channel();
            self.shell.hear(Message::HandedOver { tells, reply });
            adopted.try_recv().unwrap()
        }

        /// Audion's queue has the engine play `title`, a second more of it.
        fn overhears(&mut self, title: &str, at: f64) {
            let path = format!("/audion/{title}");
            self.shell.hear(Message::Overheard(Some(Overheard { path, at, listened: 1.0, playing: true })));
        }

        fn overhears_own(&mut self) {
            let path = "/own/tone.mp3".to_string();
            self.shell.hear(Message::Overheard(Some(Overheard { path, at: 1.0, listened: 1.0, playing: true })));
        }

        /// The server's answer to a read of the session, asked for just now.
        fn answers(&mut self, session: Session) {
            let asked = self.shell.player.changes();
            let event = Event::Answer { session: Some(Box::new(session)), asked, all_told: true };
            self.shell.hear(Message::Answered { visit: self.shell.visits, event });
        }

        /// The task hears all it was told, and asks the server for what is due.
        fn asks(&mut self, server: &Fake) {
            while let Ok(word) = self.talk.words.try_recv() {
                self.talk.hear(word);
            }
            if self.talk.due().is_some_and(|at| at <= Instant::now()) {
                tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(self.talk.ask(server));
            }
        }

        /// And the player hears of the answers.
        fn hears_the_server(&mut self) {
            while let Ok(message) = self.shell.inbox.try_recv() {
                self.shell.hear(message);
            }
        }
    }

    /// What is in the log of `person`, by its kinds.
    fn log_of(folder: &Folder, person: &str) -> Vec<String> {
        let commands = Log::open(&folder.0, person).next_batch();
        commands.iter().map(|c| serde_json::to_value(c).unwrap()["type"].as_str().unwrap().to_string()).collect()
    }

    fn session() -> Session {
        let queued = ["b", "c"].map(song).to_vec();
        session_of(Some(song("a")), queued.clone(), [queued, vec![pick("p")]].concat())
    }

    fn listed(title: &str) -> Song {
        let Entry { item, art, .. } = song(title);
        Song { media: item.named.media, title: item.title, sub: None, duration: item.duration, art }
    }

    type Said = Result<(u16, Value), String>;

    /// The server, with the session as it has it.
    struct Fake {
        session: Mutex<Value>,
        person: Result<Option<String>, String>,
        is_away: bool,
        /// What comes in the place of every answer.
        instead: Option<(u16, Value)>,
        asked: Mutex<Vec<String>>,
        got: Mutex<Vec<Command>>,
        /// What there is to pass over in each episode, which is a YouTube channel's then.
        skips: Option<(u16, Value)>,
        /// Done while it works out an answer.
        meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Whether the next question is never answered.
        is_stuck: Mutex<bool>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                session: Mutex::new(serde_json::to_value(session()).unwrap()),
                person: Ok(Some("kara".into())),
                is_away: false,
                instead: None,
                asked: Mutex::default(),
                got: Mutex::default(),
                skips: None,
                meanwhile: Mutex::default(),
                is_stuck: Mutex::default(),
            }
        }

        fn asked(&self) -> Vec<String> {
            std::mem::take(&mut self.asked.lock().unwrap())
        }

        fn answer(&self, method: Method, path: &str, body: Option<Value>) -> Said {
            self.asked.lock().unwrap().push(format!("{method} {path}"));
            if let Some(meanwhile) = self.meanwhile.lock().unwrap().take() {
                meanwhile();
            }
            if self.is_away {
                return Err("away".into());
            }
            if let Some(instead) = &self.instead {
                return Ok(instead.clone());
            }
            let session = self.session.lock().unwrap().clone();
            if let Some(skips) = self.skips.as_ref().filter(|_| path.starts_with("/api/skips/")) {
                return Ok(skips.clone());
            }
            let Some(body) = body else { return Ok((200, session)) };
            if path == "/api/play" {
                let track = json!({ "url": "/api/media/x", "mime": "audio/mpeg", "duration": 90, "offset": 0 });
                return Ok((200, json!({ "ref": body["ref"], "meta": { "title": "tale", "youtube": self.skips.is_some() }, "tracks": [track], "chapters": [] })));
            }
            if body["person"] != session["person"] {
                return Ok((409, json!({ "error": "conflict" })));
            }
            let commands: Vec<Command> = Vec::deserialize(&body["commands"]).unwrap();
            let results: Vec<Value> = commands.iter().map(|c| json!({ "id": c.id, "outcome": "applied" })).collect();
            self.got.lock().unwrap().extend(commands);
            Ok((200, json!({ "session": session, "results": results })))
        }
    }

    impl Server for Fake {
        fn ask(&self, method: Method, path: &str, body: Option<Value>) -> impl Future<Output = Said> + Send {
            let is_stuck = std::mem::take(&mut *self.is_stuck.lock().unwrap());
            let said = self.answer(method, path, body);
            async move { if is_stuck { std::future::pending().await } else { said } }
        }
        fn token(&self) -> Option<String> {
            Some("a token".into())
        }
    }

    impl Listens for Fake {
        fn listener(&self) -> Listener {
            Listener::default()
        }
        fn find_person(&self) -> impl Future<Output = Result<Option<String>, String>> + Send {
            std::future::ready(self.person.clone())
        }
    }

    // ── Taps, and what the engine is told ───────────────────────────────────

    #[test]
    fn a_tap_is_done_on_the_engine_and_kept_for_the_server_in_the_order_it_came() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
        assert_eq!(bench.taps(Tap::Pause), ["pause"]);
        assert_eq!(bench.taps(Tap::Seek { to: 9.0 }), ["seek(9.0)"]);
        assert_eq!(log_of(&folder, "kara"), ["position", "started"]);
        assert_eq!(bench.app.shown(), Some(("b".into(), false)));
    }

    #[test]
    fn the_engine_goes_from_song_to_song_and_what_is_loaded_is_dropped_when_it_is_taken_out() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.shell.hear(Message::Engine(Event::Advanced { path: path("b") }));
        assert_eq!(bench.app.done(), ["load c"]);
        assert_eq!(bench.taps(Tap::Remove { ids: vec!["c".into()] }), ["load p"]);
        assert_eq!(bench.taps(Tap::StopAfterThis { on: true }), ["unload"]);
        // The engine went into the song taken out all the same.
        bench.taps(Tap::StopAfterThis { on: false });
        bench.shell.hear(Message::Engine(Event::Advanced { path: path("c") }));
        assert_eq!(bench.app.done(), ["play p from 0"]);
    }

    #[test]
    fn a_song_that_failed_is_tried_again_when_its_time_comes() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let message = format!("Failed to open HTTP stream '{}': 503", path("a"));
        bench.taps(Tap::Next);
        bench.taps(Tap::Back);
        bench.shell.hear(Message::Engine(Event::Failed { message }));
        assert_eq!(bench.app.done(), ["stop"]);
        let (at, _) = bench.shell.wake.unwrap();
        bench.shell.pass(at - Duration::from_millis(1));
        assert_eq!(bench.app.done(), [""; 0]);
        bench.shell.pass(at);
        assert_eq!(bench.app.done(), ["play a from 0"]);
        assert!(bench.shell.wake.is_none());
    }

    #[test]
    fn a_tap_before_there_is_a_session_waits_for_it() {
        let folder = Folder::new();
        let mut bench = Bench::new(&folder);
        assert_eq!(bench.taps(Tap::PlayNow { song: listed("z") }), ["ours"; 1]);
        bench.answers(session());
        assert_eq!(bench.app.done(), ["play z from 0"]);
    }

    #[test]
    fn a_song_tapped_before_there_is_a_session_is_the_phone_s_own_queue_s_to_play_with_no_server() {
        let z = || Tap::PlayNow { song: listed("z") };
        let given = |bench: &Bench| std::mem::take(&mut bench.app.0.lock().unwrap().given);
        // Whose the sign-in is, is not known, or it is.
        for person in [None, Some("kara")] {
            let folder = Folder::new();
            let app = App::default();
            app.is(true, person);
            let mut bench = Bench::of(app, &folder);
            bench.taps(Tap::Play);
            bench.taps(z());
            bench.taps(Tap::Repeat { mode: Repeat::One });
            assert_eq!(given(&bench), []);
            let mut server = Fake { person: Err("away".into()), ..away() };
            bench.asks(&server);
            bench.hears_the_server();
            assert_eq!(given(&bench), [z()], "{person:?}");
            // The page has the engine let go before it plays that, and the next tap need not wait.
            bench.sets_aside();
            bench.shell.hear(Message::OutOfSight(false));
            assert_eq!(bench.app.done(), [""; 0]);
            // The server is back, and leaves what plays alone until this queue is asked for again.
            (server.is_away, server.person) = (false, Ok(Some("kara".into())));
            bench.app.is(true, Some("kara"));
            bench.shell.hear(Message::Look);
            bench.shell.hear(Message::Online);
            (0..3).for_each(|_| bench.asks(&server));
            bench.hears_the_server();
            assert_eq!(bench.app.shown(), Some(("a".into(), false)));
            assert!(bench.app.done().iter().all(|did| did == "not ours"));
            assert_eq!(bench.taps(Tap::Play), ["ours", "stop", "loop(false)", "play a from 0"]);
            assert_eq!(given(&bench), []);
        }
    }

    #[test]
    fn with_a_server_known_to_be_away_it_is_given_there_at_once_and_with_a_silent_one_before_long() {
        let z = || Tap::PlayNow { song: listed("z") };
        let given = |bench: &Bench| std::mem::take(&mut bench.app.0.lock().unwrap().given);
        let mut bench = Bench::new(&Folder::new());
        bench.asks(&away());
        bench.hears_the_server();
        bench.taps(z());
        assert_eq!(given(&bench), [z()]);
        // It may be there again, so it is asked first.
        bench.shell.hear(Message::Online);
        bench.taps(z());
        assert_eq!(given(&bench), []);
        bench.shell.pass(Instant::now());
        assert_eq!(given(&bench), []);
        let until = bench.shell.due().unwrap();
        assert!(until <= Instant::now() + TAP_WAITS);
        bench.shell.pass(until);
        assert_eq!(given(&bench), [z()]);
        // What has nothing play is not for the other queue.
        bench.taps(Tap::Next);
        bench.shell.pass(Instant::now() + TAP_WAITS);
        assert_eq!(given(&bench), []);
    }

    // ── Speaking with the server ────────────────────────────────────────────

    #[test]
    fn the_session_is_read_at_the_start_and_after_each_batch_of_commands() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut bench = Bench::new(&folder);
        bench.asks(&server);
        assert_eq!(server.asked(), ["GET /api/sessions/this"]);
        bench.hears_the_server();
        assert_eq!(bench.app.shown(), Some(("a".into(), false)));
        bench.taps(Tap::Repeat { mode: super::super::line::Repeat::Queue });
        bench.asks(&server);
        assert_eq!(server.asked(), ["POST /api/sessions/this/commands"]);
        assert!(log_of(&folder, "kara").is_empty());
        // The server's word on the queue stands, as it knows of all that was done here.
        bench.hears_the_server();
        assert_eq!(bench.app.0.lock().unwrap().shown.as_ref().unwrap().repeat, super::super::line::Repeat::Off);
    }

    #[test]
    fn a_tap_while_the_session_is_read_is_not_undone_by_it() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut bench = Bench::playing(&folder);
        bench.asks(&server);
        bench.hears_the_server();
        // Next is tapped after the question and before the answer.
        let shell = Arc::new(Mutex::new(bench.shell));
        let tapping = shell.clone();
        *server.meanwhile.lock().unwrap() =
            Some(Box::new(move || tapping.lock().unwrap().hear(Message::Tap(Tap::Next))));
        bench.talk.read = Some(Instant::now());
        let run = |talk: &mut Talk, server: &Fake| {
            while let Ok(word) = talk.words.try_recv() {
                talk.hear(word);
            }
            tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(talk.ask(server));
        };
        run(&mut bench.talk, &server);
        assert!(server.meanwhile.lock().unwrap().is_none());
        let message = shell.lock().unwrap().inbox.try_recv().unwrap();
        assert!(matches!(&message, Message::Answered { event: Event::Answer { all_told: false, .. }, .. }));
        shell.lock().unwrap().hear(message);
        assert_eq!(bench.app.shown(), Some(("b".into(), true)));
        // Then it is told.
        run(&mut bench.talk, &server);
        let got = server.got.lock().unwrap();
        assert!(got.iter().any(|c| matches!(&c.told, Told::Started(named) if named.item_id == "b")));
    }

    #[test]
    fn a_server_that_is_away_is_left_alone_for_a_while_and_the_log_waits() {
        let folder = Folder::new();
        let mut server = Fake::new();
        server.is_away = true;
        let mut bench = Bench::new(&folder);
        bench.asks(&server);
        bench.asks(&server);
        assert_eq!(server.asked().len(), 1);
        let rest = |talk: &Talk| talk.rests.unwrap().duration_since(Instant::now()).as_secs();
        assert_eq!(rest(&bench.talk), 9);
        // Nothing plays and nothing is to be told, so it is not asked again by itself.
        assert_eq!(bench.talk.due(), None);
        bench.talk.hear(Word::Plays(true));
        bench.talk.rests = Some(Instant::now());
        bench.asks(&server);
        assert_eq!(rest(&bench.talk), 19);
        server.is_away = false;
        bench.talk.rests = Some(Instant::now());
        bench.asks(&server);
        bench.hears_the_server();
        assert_eq!(bench.app.shown(), Some(("a".into(), false)));
        assert_eq!((bench.talk.rests, bench.talk.tries), (None, 0));
    }

    #[test]
    fn a_later_read_takes_the_place_of_one_that_waits() {
        let folder = Folder::new();
        let mut bench = Bench::new(&folder);
        bench.talk.hear(Word::Read { after: Duration::from_secs(9) });
        bench.talk.hear(Word::Read { after: Duration::from_secs(4) });
        assert!(bench.talk.read.unwrap() <= Instant::now() + Duration::from_secs(4));
        // Someone else's is not read.
        bench.talk.hear(Word::Close);
        assert!(bench.talk.read.is_none() && bench.talk.due().is_none());
        bench.taps(Tap::Play);
    }

    // ── Whose queue it is ───────────────────────────────────────────────────

    #[test]
    fn who_is_there_is_asked_of_the_server_when_it_is_not_known() {
        let folder = Folder::new();
        let app = App::default();
        app.is(true, None);
        let mut bench = Bench::of(app, &folder);
        let server = Fake::new();
        bench.asks(&server);
        assert!(bench.shell.open.is_none());
        bench.app.is(true, Some("kara"));
        bench.hears_the_server();
        assert_eq!(bench.shell.open.as_ref().unwrap().person, "kara");
        assert!(!bench.shell.aside);
    }

    #[test]
    fn a_sign_out_during_a_song_says_where_it_was_and_leaves_that_to_its_person() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hears("a", 20.0);
        bench.app.is(false, None);
        assert_eq!(bench.looks(), ["stop", "not ours"]);
        assert_eq!(bench.app.shown(), None);
        assert_eq!(log_of(&folder, "kara"), ["position"]);
        // Nothing that comes late is heard.
        let asked = bench.shell.player.changes();
        let event =
            Event::Answer { session: Some(Box::new(session())), asked, all_told: true };
        bench.shell.hear(Message::Answered { visit: 1, event });
        assert_eq!(bench.taps(Tap::Play), [""; 0]);
        assert_eq!(bench.app.shown(), None);
        // Someone else has nothing of it.
        bench.app.is(true, Some("omar"));
        bench.looks();
        assert_eq!(bench.app.shown(), None);
        assert!(log_of(&folder, "omar").is_empty());
        // Kara's is as she left it.
        bench.app.is(true, Some("kara"));
        bench.looks();
        assert_eq!(bench.app.shown(), Some(("a".into(), false)));
        assert_eq!(bench.taps(Tap::Play), ["ours", "stop", "loop(false)", "play a from 20"]);
    }

    #[test]
    fn a_sign_in_that_turns_out_to_be_another_s_opens_theirs() {
        let folder = Folder::new();
        let server = Fake::new();
        server.session.lock().unwrap()["person"] = json!("omar");
        let mut bench = Bench::playing(&folder);
        bench.asks(&server);
        assert!(server.asked().len() > 0);
        bench.hears_the_server();
        assert_eq!(bench.shell.open.as_ref().unwrap().person, "omar");
        assert_eq!(bench.app.done(), ["stop", "ours"]);
    }

    #[test]
    fn a_song_heard_is_told_as_whose_it_was_and_not_once_that_is_turned_off() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hears("a", 20.0);
        bench.taps(Tap::Next);
        assert_eq!(bench.app.heard(), ["a for 2, playing", "a for 2, over"]);
        bench.hears("b", 1.0);
        // Kara stays signed in, but her songs are private from here on.
        bench.app.is(false, Some("kara"));
        bench.looks();
        assert_eq!(bench.app.heard(), [""; 0]);
        bench.app.is(true, Some("kara"));
        bench.looks();
        bench.taps(Tap::Play);
        bench.hears("b", 2.0);
        bench.taps(Tap::Next);
        assert_eq!(bench.app.heard(), ["b for 1, playing", "b for 1, over"]);
        // Someone else signed in while c played.
        bench.hears("c", 1.0);
        bench.app.is(true, Some("omar"));
        bench.looks();
        assert_eq!(bench.app.heard(), [""; 0]);
    }

    #[test]
    fn a_song_set_aside_goes_on_as_the_same_play() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.sets_aside();
        assert_eq!(bench.app.heard(), ["a for 1, playing"]);
        bench.taps(Tap::Play);
        bench.hears("a", 2.0);
        bench.taps(Tap::Next);
        assert_eq!(bench.app.heard(), ["a for 2, playing", "a for 2, over"]);
    }

    #[test]
    fn a_restart_finds_the_queue_where_it_was_and_paused() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.taps(Tap::Next);
        bench.hears("b", 33.0);
        // The place is kept as it plays, and without the app being closed in order.
        let at = bench.shell.keep.unwrap();
        bench.shell.pass(at);
        assert!(bench.shell.keep.is_none());
        drop(bench);
        let mut bench = Bench::new(&folder);
        assert_eq!(bench.app.done(), ["ours"]);
        assert_eq!(bench.app.shown(), Some(("b".into(), false)));
        assert_eq!(bench.taps(Tap::Play), ["play b from 33"]);
    }

    #[test]
    fn out_of_sight_the_place_is_kept_once_a_minute() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let mut wait_for = |bench: &mut Bench, at: f64| {
            bench.shell.keep = None;
            bench.hears("a", at);
            bench.shell.keep.unwrap().duration_since(Instant::now()).as_secs_f64().round()
        };
        assert_eq!(wait_for(&mut bench, 20.0), 5.0);
        bench.shell.hear(Message::OutOfSight(true));
        assert_eq!(wait_for(&mut bench, 21.0), 60.0);
        // A change is kept as soon as ever.
        bench.taps(Tap::Next);
        assert!(bench.shell.keep.unwrap() <= Instant::now() + KEEP_CHANGE);
        bench.shell.hear(Message::OutOfSight(false));
        bench.hears("b", 1.0);
        assert_eq!(wait_for(&mut bench, 2.0), 5.0);
    }

    #[test]
    fn set_aside_it_is_silent_until_the_next_tap() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hears("a", 20.0);
        assert_eq!(bench.sets_aside(), ["stop", "loop(false)", "settle", "not ours"]);
        assert_eq!(log_of(&folder, "kara"), ["position"]);
        // The engine plays something of Audion's.
        assert_eq!(bench.hears("a", 90.0), [""; 0]);
        bench.shell.hear(Message::Engine(Event::Finished));
        assert_eq!(bench.looks(), ["not ours"]);
        assert_eq!(bench.taps(Tap::Play), ["ours", "stop", "loop(false)", "play a from 20"]);
    }

    #[test]
    fn a_sign_in_while_audion_s_queue_plays_waits_for_a_tap() {
        let folder = Folder::new();
        let app = App::default();
        let mut bench = Bench::of(app, &folder);
        assert_eq!(bench.app.done(), ["not ours"]);
        bench.app.is(true, Some("kara"));
        assert_eq!(bench.looks(), ["not ours"]);
        bench.answers(session());
        assert_eq!(bench.taps(Tap::Play), ["ours", "stop", "loop(false)", "play a from 0"]);
    }

    #[test]
    fn a_fault_in_one_thing_done_leaves_the_rest_working() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().faults = 1;
        bench.shell.guarded(|shell| shell.hear(Message::Tap(Tap::Next)));
        bench.shell.guarded(|shell| shell.hear(Message::Tap(Tap::PlayNow { song: listed("z") })));
        assert_eq!(bench.app.done().last().unwrap(), "play z from 0");
        assert!(bench.app.0.lock().unwrap().here);
        // One later is again the first.
        bench.app.0.lock().unwrap().faults = 1;
        bench.shell.guarded(|shell| shell.hear(Message::Tap(Tap::PlayNow { song: listed("y") })));
        assert!(bench.app.0.lock().unwrap().here);
    }

    #[test]
    fn a_second_fault_in_a_row_gives_what_plays_to_audion_s_queue_and_a_tap_has_this_one_start_anew() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().faults = 2;
        for title in ["y", "z"] {
            bench.shell.guarded(|shell| shell.hear(Message::Tap(Tap::PlayNow { song: listed(title) })));
        }
        let done = bench.app.done();
        assert_eq!(&done[done.len() - 5..], ["stop", "loop(false)", "not ours", "not ours", "broke"]);
        // The page finds nothing to take over but what it shows.
        assert!(bench.hands_over().try_recv().unwrap().is_none());
        bench.answers(session());
        assert_eq!(bench.app.done(), [""; 0]);
        assert_eq!(bench.taps(Tap::Play), ["ours", "stop", "loop(false)", "play a from 0"]);
    }

    // ── Audion's own queue ──────────────────────────────────────────────────

    fn current(handed: &mut oneshot::Receiver<Option<Box<Handed>>>) -> String {
        handed.try_recv().unwrap().unwrap().shown.currents.music.unwrap().item.title
    }

    const PLAYS_ON: Adopted = Adopted { sounds: true, ended: false, playing: true, position: 1.0 };

    #[test]
    fn a_song_goes_over_to_audion_s_queue_without_the_engine_being_told_of_it() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let mut handed = bench.hands_over();
        assert_eq!(current(&mut handed), "a");
        assert_eq!(bench.app.done(), ["settle"]);
        assert_eq!(bench.handed_over(), Some(PLAYS_ON));
        assert_eq!(bench.app.done(), ["not ours", "settle"]);
        assert_eq!(log_of(&folder, "kara"), ["position", "clear"]);
        // It has it only once.
        assert!(bench.hands_over().try_recv().unwrap().is_none());
        assert_eq!(bench.handed_over(), None);
    }

    #[test]
    fn a_change_to_the_next_song_during_the_handover_is_waited_for() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().changes = true;
        let mut handed = bench.hands_over();
        assert!(handed.try_recv().is_err());
        bench.hears("a", 2.0);
        assert!(handed.try_recv().is_err());
        bench.shell.hear(Message::Engine(Event::Advanced { path: path("b") }));
        assert_eq!(current(&mut handed), "b");
        assert_eq!(bench.app.done(), ["settle"]);
        // Or it was said just before the engine answered.
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().says = vec![Event::Advanced { path: path("b") }];
        assert_eq!(current(&mut bench.hands_over()), "b");
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().says = vec![Event::Advanced { path: path("b") }];
        bench.app.0.lock().unwrap().changes = true;
        assert_eq!(current(&mut bench.hands_over()), "b");
    }

    #[test]
    fn a_song_that_takes_too_long_to_open_is_left_to_audion_s_queue() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().changes = true;
        let mut handed = bench.hands_over();
        bench.app.done();
        let at = bench.shell.passes_until().unwrap();
        bench.shell.pass(at);
        assert_eq!(bench.app.done(), ["stop"]);
        assert_eq!(current(&mut handed), "a");
        assert_eq!(bench.handed_over().unwrap().sounds, false);
    }

    #[test]
    fn a_song_that_ends_as_the_page_gets_ready_is_said_to_have_ended() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hands_over();
        bench.app.0.lock().unwrap().says = vec![Event::Finished];
        assert_eq!(bench.handed_over(), Some(Adopted { sounds: false, ended: true, playing: true, position: 0.0 }));
        assert!(!bench.app.done().iter().any(|what| what.starts_with("play")));
    }

    #[test]
    fn a_page_that_starts_again_or_never_answers_leaves_the_queue_with_auralis() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hands_over();
        let (reply, mut now) = oneshot::channel();
        bench.shell.hear(Message::Now(reply));
        assert!(now.try_recv().unwrap().unwrap().playing);
        assert_eq!(bench.handed_over(), None);
        assert_eq!(bench.app.done(), ["settle", "load b"]);
        bench.hands_over();
        let at = bench.shell.passes_until().unwrap();
        bench.shell.pass(at);
        assert_eq!(bench.handed_over(), None);
        // One whose page was gone before the answer.
        bench.app.0.lock().unwrap().changes = true;
        drop(bench.hands_over());
        bench.shell.hear(Message::Engine(Event::Advanced { path: path("b") }));
        assert!(bench.shell.passing.is_none());
        assert_eq!(bench.app.shown(), Some(("b".into(), true)));
    }

    #[test]
    fn a_sign_out_during_the_handover_ends_it() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hands_over();
        bench.app.is(false, None);
        bench.looks();
        assert_eq!(bench.handed_over(), None);
    }

    #[test]
    fn a_tap_after_a_handover_takes_the_engine_before_it_stops_audion_s_song() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hands_over();
        bench.handed_over();
        bench.app.done();
        let done = bench.taps(Tap::PlayList { songs: vec![listed("x")], from: 0, page: None, shuffle: None });
        assert_eq!(done, ["ours", "stop", "loop(false)", "play x from 0"]);
    }

    #[test]
    fn songs_audion_s_queue_plays_are_told_and_the_phone_s_own_are_not() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hands_over();
        bench.handed_over();
        bench.app.done();
        bench.app.heard();
        bench.overhears("a", 2.0);
        bench.overhears_own();
        assert_eq!(bench.app.heard(), ["a for 2, playing", "a for 2, over"]);
        bench.overhears_own();
        bench.overhears("x", 1.0);
        bench.shell.hear(Message::Overheard(None));
        assert_eq!(bench.app.heard(), ["x for 1, playing", "x for 1, over"]);
        assert_eq!(log_of(&folder, "kara"), ["position", "clear", "position", "add", "position"]);
        // None of it is the engine's to know.
        assert_eq!(bench.app.done(), [""; 0]);
        let kept = std::fs::read_to_string(file_of(&folder.0, "commands", "kara")).unwrap();
        assert!(!kept.contains("tone"));
    }

    #[test]
    fn a_speed_is_told_though_songs_are_private_and_audion_s_queue_plays() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut bench = Bench::playing(&folder);
        bench.asks(&server);
        bench.hands_over();
        bench.handed_over();
        bench.app.is(false, Some("kara"));
        bench.looks();
        let of = Media { source: "abs".into(), id: "show".into() };
        bench.shell.hear(Message::PlayAt(Speed { of, rate: 1.5 }));
        assert_eq!(log_of(&folder, "kara").last().unwrap(), "speed");
    }

    #[test]
    fn once_songs_are_private_only_the_emptied_queue_is_told_and_the_session_is_not_read() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut bench = Bench::playing(&folder);
        bench.asks(&server);
        bench.hears("a", 30.0);
        bench.hands_over();
        bench.handed_over();
        server.got.lock().unwrap().clear();
        server.asked();
        bench.app.is(false, Some("kara"));
        bench.looks();
        bench.overhears("x", 1.0);
        assert_eq!(log_of(&folder, "kara"), ["clear"]);
        assert_eq!(bench.app.shown(), None);
        bench.asks(&server);
        bench.hears_the_server();
        bench.asks(&server);
        assert_eq!(server.asked(), ["POST /api/sessions/this/commands"]);
        assert_eq!(server.got.lock().unwrap().len(), 1);
        assert_eq!(bench.app.shown(), None);
        // Turned on again, nothing changes until a list is played.
        bench.app.is(true, Some("kara"));
        bench.app.done();
        assert_eq!(bench.looks(), ["not ours"]);
        bench.overhears("y", 1.0);
        assert_eq!(log_of(&folder, "kara"), ["add"]);
    }

    #[test]
    fn a_handover_because_songs_turn_private_does_not_tell_how_far_the_song_was() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hears("a", 5.0);
        bench.hands_over();
        bench.app.heard();
        let adopted = bench.goes_over(false).unwrap();
        assert!(adopted.sounds && adopted.playing);
        assert_eq!(adopted.position, 5.0);
        assert_eq!(log_of(&folder, "kara"), ["clear"]);
        assert_eq!(bench.app.heard(), [""; 0]);
    }

    #[test]
    fn a_word_of_the_song_that_comes_as_it_turns_private_is_not_told() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hands_over();
        bench.handed_over();
        bench.app.is(false, Some("kara"));
        bench.app.heard();
        bench.overhears("x", 1.0);
        assert_eq!(log_of(&folder, "kara"), ["position", "clear"]);
        assert_eq!(bench.app.heard(), [""; 0]);
    }

    // ── Outside the page ────────────────────────────────────────────────────

    #[test]
    fn each_button_outside_the_page_is_done_on_the_engine_and_told_the_server() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        assert_eq!(bench.presses("pause"), ["pause"]);
        assert_eq!(bench.presses("pause"), [""; 0]);
        assert_eq!(bench.presses("play"), ["resume"]);
        assert_eq!(bench.presses("playPause"), ["pause"]);
        assert_eq!(bench.presses("playPause"), ["resume"]);
        assert_eq!(bench.presses("seek 30.5"), ["seek(30.5)"]);
        assert_eq!(bench.presses("back"), ["seek(0.0)"]);
        assert_eq!(bench.presses("next"), ["play b from 0"]);
        bench.hears("b", 1.0);
        bench.app.done();
        assert_eq!(bench.presses("back"), ["play a from 0"]);
        bench.hears("a", 1.0);
        bench.app.done();
        assert_eq!(bench.presses("repeat one"), ["loop(true)", "unload"]);
        assert_eq!(bench.presses("repeat none"), ["loop(false)", "load b"]);
        // What it went back from still follows.
        assert_eq!(bench.presses("shuffle on"), [""; 0]);
        assert_eq!(bench.presses("stop"), ["pause", "stop"]);
        let told = log_of(&folder, "kara");
        for one in ["position", "started", "back", "shuffle", "repeat"] {
            assert!(told.iter().any(|told| told == one), "{one} of {told:?}");
        }
    }

    #[test]
    fn what_plays_is_shown_outside_the_page_on_every_change_and_only_then() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        assert_eq!(bench.signs(), ["a waits at 0", "a plays at 1"]);
        bench.hears("a", 1.1);
        assert_eq!(bench.signs(), [""; 0]);
        bench.shell.hear(Message::Engine(Event::Advanced { path: path("b") }));
        assert_eq!(bench.signs(), ["b plays at 0"]);
        bench.taps(Tap::Seek { to: 40.0 });
        assert_eq!(bench.signs(), ["b plays at 40"]);
        bench.taps(Tap::Pause);
        assert_eq!(bench.signs(), ["b paused at 40"]);
        bench.taps(Tap::AddToQueue { songs: vec![listed("z")], page: None });
        assert_eq!(bench.signs(), [""; 0]);
        bench.taps(Tap::Shuffle { on: true });
        bench.taps(Tap::Repeat { mode: super::super::line::Repeat::Queue });
        assert_eq!(bench.signs().len(), 2);
        bench.shell.hear(Message::Speed(1.5));
        assert_eq!(bench.app.0.lock().unwrap().signs[0].as_ref().unwrap().speed, 1.5);
        // Audion's page had something else there for a while.
        bench.signs();
        bench.shell.hear(Message::ShowAgain);
        assert_eq!(bench.signs(), ["b paused at 40"]);
    }

    #[test]
    fn a_song_that_waits_to_be_tried_again_is_shown_as_one_that_waits() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.taps(Tap::Next);
        bench.signs();
        let message = format!("Failed to open HTTP stream '{}': 503", path("b"));
        bench.shell.hear(Message::Engine(Event::Failed { message }));
        assert_eq!(bench.signs(), [""; 0]);
        bench.app.done();
        assert_eq!(bench.presses("pause"), [""; 0]);
        assert_eq!(bench.signs(), ["b paused at 0"]);
    }

    #[test]
    fn what_the_server_is_to_pick_next_is_waited_for_and_not_for_ever() {
        let folder = Folder::new();
        let mut bench = Bench::new(&folder);
        bench.answers(session_of(Some(song("a")), vec![], vec![]));
        bench.taps(Tap::Play);
        bench.hears("a", 1.0);
        bench.signs();
        bench.shell.hear(Message::Engine(Event::Finished));
        assert_eq!(bench.signs(), ["a waits at 0"]);
        bench.shell.hopes = bench.shell.hopes.map(|since| since - HOPES);
        bench.shell.pass(Instant::now());
        assert_eq!(bench.signs(), ["a paused at 0"]);
    }

    #[test]
    fn nothing_is_shown_after_a_start_until_the_page_asks_or_something_plays() {
        let folder = Folder::new();
        let mut bench = Bench::new(&folder);
        bench.answers(session());
        assert_eq!(bench.signs(), [""; 0]);
        let (reply, _now) = oneshot::channel();
        bench.shell.hear(Message::Now(reply));
        assert_eq!(bench.signs(), ["a paused at 0"]);
        let mut bench = Bench::new(&Folder::new());
        bench.answers(session());
        bench.presses("play");
        assert_eq!(bench.signs(), ["a waits at 0"]);
    }

    #[test]
    fn stopped_it_is_put_away_until_something_plays() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.signs();
        bench.presses("stop");
        assert_eq!(bench.signs(), ["nothing"]);
        bench.taps(Tap::Shuffle { on: true });
        assert_eq!(bench.signs(), [""; 0]);
        assert_eq!(bench.taps(Tap::Play), ["play a from 1"]);
        assert_eq!(bench.signs(), ["a waits at 1"]);
    }

    #[test]
    fn only_the_queue_that_has_the_engine_shows_what_plays_outside_the_page() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.signs();
        // `sign` of the test's app sees to it that nothing is shown while Audion's has it.
        bench.sets_aside();
        bench.overhears("x", 1.0);
        bench.shell.hear(Message::ShowAgain);
        assert_eq!(bench.presses("next"), [""; 0]);
        assert_eq!(bench.signs(), [""; 0]);
        bench.taps(Tap::Play);
        assert_eq!(bench.signs().last().unwrap(), "x waits at 1");
        bench.hears("x", 2.0);
        // Until the handover is done, it is this one's.
        bench.hands_over();
        bench.shell.hear(Message::Engine(Event::Advanced { path: path("b") }));
        assert_eq!(bench.signs().last().unwrap(), "b plays at 0");
        bench.handed_over();
        bench.overhears("b", 2.0);
        assert_eq!(bench.signs(), [""; 0]);
    }

    #[test]
    fn a_sign_out_leaves_nothing_shown() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.signs();
        bench.app.is(false, None);
        bench.looks();
        assert_eq!(bench.signs(), ["nothing"]);
        bench.looks();
        assert_eq!(bench.signs(), [""; 0]);
    }

    // ── Books and podcasts ──────────────────────────────────────────────────

    fn with_tale() -> Session {
        let mut session = with_spoken(session(), Some(Entry { start_at: 30.0, ..spoken("tale") }), vec![]);
        session.active = super::super::line::QueueType::Spoken;
        session
    }

    fn chooses(title: &str) -> Tap {
        Tap::PlayItem { media: listed(title).media, from: None, of: None }
    }

    #[test]
    fn a_book_is_planned_once_the_server_knows_that_it_plays() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let server = Fake::new();
        *server.session.lock().unwrap() = serde_json::to_value(with_tale()).unwrap();
        bench.taps(chooses("tale"));
        bench.asks(&server);
        bench.hears_the_server();
        assert_eq!(bench.app.done(), ["play tale@0 from 30"]);
        bench.hears("tale@0", 31.0);
        bench.taps(Tap::Pause);
        assert_eq!(server.asked(), ["POST /api/sessions/this/commands"]);
        bench.asks(&server);
        bench.asks(&server);
        assert_eq!(server.asked(), ["POST /api/sessions/this/commands", "POST /api/play"]);
        bench.hears_the_server();
        let whole = bench.app.0.lock().unwrap().shown.as_ref().unwrap().whole.clone();
        assert_eq!(whole.unwrap().length, 90.0);
        bench.asks(&server);
        assert!(!server.asked().contains(&"POST /api/play".to_string()));
    }

    #[test]
    fn what_to_pass_over_in_an_episode_is_asked_once_it_is_planned_and_again_only_when_that_failed() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let part = json!({ "kind": "selfpromo", "start": 40, "end": 55 });
        let mut server = Fake { skips: Some((502, json!({ "error": "upstream" }))), ..Fake::new() };
        *server.session.lock().unwrap() = serde_json::to_value(with_tale()).unwrap();
        bench.taps(chooses("tale"));
        bench.asks(&server);
        bench.hears_the_server();
        bench.hears("tale@0", 31.0);
        bench.asks(&server);
        server.asked();
        let asks = format!("GET /api/skips/{}", listed("tale").media.key());
        bench.asks(&server);
        assert_eq!(server.asked(), [asks.clone()]);
        assert!(bench.talk.rests.is_none());
        let again = bench.talk.skips.as_mut().unwrap();
        assert!(again.at.unwrap() > Instant::now() && again.tries == 1);
        again.at = Some(Instant::now());
        server.skips = Some((200, json!({ "skips": [part] })));
        bench.asks(&server);
        assert_eq!(server.asked(), [asks]);
        bench.hears_the_server();
        assert!(bench.talk.skips.is_none());
        bench.app.done();
        assert_eq!(bench.hears("tale@0", 41.0), ["seek(55.0)"]);
    }

    /// The tale plays, planned, and what to pass over in it is to be asked next.
    fn planned_tale(folder: &Folder) -> (Bench, Fake) {
        let mut bench = Bench::playing(folder);
        let server = Fake { skips: Some((502, json!({ "error": "upstream" }))), ..Fake::new() };
        *server.session.lock().unwrap() = serde_json::to_value(with_tale()).unwrap();
        bench.taps(chooses("tale"));
        bench.asks(&server);
        bench.hears_the_server();
        bench.hears("tale@0", 31.0);
        bench.asks(&server);
        server.asked();
        (bench, server)
    }

    #[test]
    fn what_to_pass_over_is_asked_again_once_the_person_chose_anew() {
        let folder = Folder::new();
        let (mut bench, mut server) = planned_tale(&folder);
        server.skips = Some((200, json!({ "skips": [] })));
        bench.asks(&server);
        bench.hears_the_server();
        server.asked();
        bench.asks(&server);
        assert_eq!(server.asked(), [""; 0]);
        server.skips = Some((200, json!({ "skips": [{ "kind": "sponsor", "start": 40, "end": 55 }] })));
        bench.shell.hear(Message::SkipsChosen);
        bench.asks(&server);
        assert_eq!(server.asked(), [format!("GET /api/skips/{}", listed("tale").media.key())]);
        bench.hears_the_server();
        bench.app.done();
        assert_eq!(bench.hears("tale@0", 41.0), ["seek(55.0)"]);
    }

    #[test]
    fn nothing_waits_for_what_to_pass_over_and_it_is_asked_again_after_what_came_between() {
        let folder = Folder::new();
        let (bench, server) = planned_tale(&folder);
        let asks = format!("GET /api/skips/{}", listed("tale").media.key());
        *server.is_stuck.lock().unwrap() = true;
        let Bench { mut shell, mut talk, .. } = bench;
        // Something else to do, and later a session to read.
        talk.read = Some(Instant::now() + Duration::from_millis(300));
        let soon = |ms| tokio::time::sleep(Duration::from_millis(ms));
        let other = async {
            soon(30).await;
            assert_eq!(server.asked(), [asks.clone()]);
            *server.is_stuck.lock().unwrap() = false;
            shell.hear(Message::Tap(Tap::Pause));
            soon(60).await;
            let asked = server.asked();
            assert_eq!(asked.first().map(String::as_str), Some("POST /api/sessions/this/commands"), "{asked:?}");
            assert!(asked.contains(&asks), "{asked:?}");
            drop(shell);
        };
        let run = async { tokio::join!(talk.run(&server), other) };
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(run);
        assert!(log_of(&folder, "kara").is_empty());
    }

    #[test]
    fn a_session_to_read_does_not_wait_for_what_to_pass_over() {
        let folder = Folder::new();
        let (mut bench, server) = planned_tale(&folder);
        *server.is_stuck.lock().unwrap() = true;
        bench.talk.read = Some(Instant::now() + Duration::from_millis(50));
        bench.asks(&server);
        assert_eq!(server.asked().len(), 1);
        assert_eq!(bench.talk.skips.as_ref().unwrap().tries, 0);
        bench.asks(&server);
        assert_eq!(server.asked(), ["GET /api/sessions/this"]);
    }

    #[test]
    fn what_to_pass_over_that_was_asked_in_vain_is_asked_again_once_there_is_a_network() {
        let folder = Folder::new();
        let (mut bench, server) = planned_tale(&folder);
        for tries in 1..=SKIPS_TRIES {
            bench.asks(&server);
            let skips = bench.talk.skips.as_mut().unwrap();
            assert_eq!((skips.tries, skips.at.is_some()), (tries, tries < SKIPS_TRIES));
            skips.at = skips.at.map(|_| Instant::now());
        }
        server.asked();
        bench.asks(&server);
        assert!(server.asked().is_empty());
        bench.shell.hear(Message::Online);
        bench.asks(&server);
        assert_eq!(server.asked().len(), 1);
    }

    #[test]
    fn the_buttons_outside_the_page_go_by_time_in_a_book() {
        let folder = Folder::new();
        let mut bench = Bench::new(&folder);
        bench.answers(with_tale());
        bench.taps(Tap::Play);
        bench.hears("tale@0", 45.0);
        assert_eq!(bench.presses("back"), ["seek(15.0)"]);
        assert_eq!(bench.presses("next"), ["seek(30.0)"]);
        assert_eq!(bench.presses("seek 50"), ["seek(50.0)"]);
        assert_eq!(bench.signs().last().unwrap(), "tale plays at 50");
    }

    #[test]
    fn with_no_server_what_is_chosen_is_given_up_at_once() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let server = Fake { is_away: true, ..Fake::new() };
        bench.taps(chooses("tale"));
        bench.asks(&server);
        bench.hears_the_server();
        // The song before goes on. The one after it is not on this device.
        assert_eq!(bench.app.done(), [""; 0]);
        assert_eq!(bench.app.shown(), Some(("a".into(), true)));
        assert_eq!(bench.notice(), Some(Notice::Unreached));
    }

    // ── The sound's other users ─────────────────────────────────────────────

    #[test]
    fn a_call_pauses_what_plays_and_it_goes_on_after_it() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        assert_eq!(bench.presses("focusLost forNow"), ["pause"]);
        assert_eq!(bench.presses("focusLost forNow"), [""; 0]);
        assert_eq!(bench.presses("focusGained"), ["resume"]);
        assert_eq!(bench.presses("focusGained"), [""; 0]);
        // What was paused before it stays paused.
        bench.presses("pause");
        bench.presses("focusLost forNow");
        assert_eq!(bench.presses("focusGained"), [""; 0]);
    }

    #[test]
    fn what_is_done_during_a_call_stands_after_it() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        for pause in ["pause", "stop"] {
            bench.presses("play");
            bench.hears("a", 1.0);
            bench.presses("focusLost forNow");
            bench.presses(pause);
            assert_eq!(bench.presses("focusGained"), [""; 0]);
        }
        // Played on during the call and paused again after it, that is no longer the call's doing.
        bench.presses("play");
        bench.hears("a", 1.0);
        bench.presses("focusLost forNow");
        bench.presses("play");
        bench.presses("pause");
        assert_eq!(bench.presses("focusGained"), [""; 0]);
        // Another order of what follows is no reason to stay silent.
        bench.presses("play");
        bench.presses("focusLost forNow");
        bench.presses("shuffle on");
        assert_eq!(bench.presses("focusGained"), ["resume"]);
    }

    #[test]
    fn another_app_that_takes_the_sound_for_good_or_no_headphones_pause_it_for_good() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        for loss in ["focusLost", "unplugged"] {
            bench.presses("play");
            assert_eq!(bench.presses(loss), ["pause"]);
            assert_eq!(bench.presses("focusGained"), [""; 0]);
            // Nor does it go on when that comes during a call.
            bench.presses("play");
            bench.presses("focusLost forNow");
            bench.presses(loss);
            assert_eq!(bench.presses("focusGained"), [""; 0]);
        }
    }

    // ── A song tapped in a car ──────────────────────────────────────────────

    #[test]
    fn a_song_tapped_in_a_car_plays_with_its_album_from_this_queue_once() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.app.0.lock().unwrap().album = ["x", "y", "z"].map(listed).to_vec();
        assert_eq!(bench.presses("play track:1"), ["play y from 0"]);
        // The server hears that the album plays, and not only its songs.
        let told = Log::open(&folder.0, "kara").next_batch();
        assert!(told.iter().any(|command| matches!(&command.told, Told::Add { of: Some(_), .. })), "{told:?}");
        // Audion's had the engine, and the page did not ask for this.
        bench.sets_aside();
        let done = bench.presses("play track:2");
        assert_eq!(done, ["ours", "stop", "loop(false)", "play z from 0", "tell the page"]);
    }

    #[test]
    fn a_song_tapped_in_a_car_that_auralis_cannot_name_plays_from_audion_s() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let done = bench.presses("play track:7");
        assert_eq!(done[done.len() - 2..], ["not ours", "audion plays 7"]);
        assert_eq!(bench.presses("play track:8"), ["audion plays 8"]);
        bench.app.is(false, None);
        bench.looks();
        assert_eq!(bench.presses("play track:9"), ["audion plays 9"]);
    }

    #[test]
    fn a_song_tapped_in_a_car_with_no_session_and_no_server_is_audion_s_to_play_and_to_pause() {
        let mut bench = Bench::new(&Folder::new());
        {
            let mut state = bench.app.0.lock().unwrap();
            (state.album, state.instead) = (["x", "y", "z"].map(listed).to_vec(), Some(1));
        }
        bench.asks(&away());
        bench.hears_the_server();
        let done = bench.presses("play track:1");
        assert_eq!(done[done.len() - 2..], ["not ours", "audion plays 1"]);
        assert!(!bench.app.0.lock().unwrap().here);
        assert_eq!(bench.presses("pause"), [""; 0]);
    }

    #[test]
    fn an_episode_tapped_in_a_car_plays_from_the_saved_place_and_the_server_hears_of_its_show() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let server = Fake::new();
        let mut tale = Entry { start_at: 30.0, ..spoken("tale") };
        tale.item.named.media = Media { source: "abs".into(), id: "tale".into() };
        let mut session = with_spoken(session(), Some(tale), vec![]);
        session.active = super::super::line::QueueType::Spoken;
        *server.session.lock().unwrap() = serde_json::to_value(session).unwrap();
        bench.sets_aside();
        let done = bench.presses("play abs:tale of abs:show");
        assert_eq!(done, ["ours", "stop", "loop(false)", "tell the page"]);
        let told = Log::open(&folder.0, "kara").next_batch();
        let is_of_show = |of: &Of| of.kind == OfKind::Show && of.media.as_ref().is_some_and(|show| show.key() == "abs:show");
        assert!(told.iter().any(|command| matches!(&command.told, Told::Add { of: Some(of), .. } if is_of_show(of))), "{told:?}");
        bench.asks(&server);
        bench.hears_the_server();
        assert_eq!(bench.app.done(), ["play tale@0 from 30"]);
    }

    // ── The network ─────────────────────────────────────────────────────────

    #[test]
    fn a_network_that_is_back_has_the_log_sent_at_once() {
        let folder = Folder::new();
        let mut server = Fake::new();
        server.is_away = true;
        let mut bench = Bench::playing(&folder);
        bench.taps(Tap::Next);
        for _ in 0..4 {
            bench.asks(&server);
            bench.talk.rests = None;
        }
        bench.asks(&server);
        server.asked();
        bench.asks(&server);
        assert!(server.asked().is_empty());
        bench.shell.hear(Message::Online);
        bench.asks(&server);
        assert_eq!(server.asked(), ["POST /api/sessions/this/commands"]);
        // Should it fail still, the waits begin anew.
        let rests = bench.talk.rests.unwrap().duration_since(Instant::now());
        assert!(rests <= FIRST_REST);
        server.is_away = false;
        bench.shell.hear(Message::Online);
        bench.asks(&server);
        assert!(log_of(&folder, "kara").is_empty());
    }

    #[test]
    fn what_was_asked_over_the_network_that_is_gone_is_asked_again() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut bench = Bench::playing(&folder);
        bench.taps(Tap::Next);
        *server.is_stuck.lock().unwrap() = true;
        let Bench { mut shell, talk, .. } = bench;
        let soon = || tokio::time::sleep(Duration::from_millis(30));
        let online = async {
            soon().await;
            assert_eq!(server.asked(), ["POST /api/sessions/this/commands"]);
            shell.hear(Message::Online);
            soon().await;
            assert!(server.asked().contains(&"POST /api/sessions/this/commands".to_string()));
            drop(shell);
        };
        let run = async { tokio::join!(talk.run(&server), online) };
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(run);
        assert!(log_of(&folder, "kara").is_empty());
    }

    // ── With no server ──────────────────────────────────────────────────────

    fn away() -> Fake {
        Fake { is_away: true, ..Fake::new() }
    }

    /// a plays, and the server does not answer.
    fn cut_off(folder: &Folder, server: &Fake) -> Bench {
        let mut bench = Bench::new(folder);
        bench.has_on_phone(&["a", "c"]);
        bench.answers(session());
        bench.taps(Tap::Play);
        bench.asks(server);
        bench.hears_the_server();
        bench.hears("a", 1.0);
        bench.app.done();
        bench
    }

    #[test]
    fn a_start_with_no_server_has_the_queue_at_once_and_plays_what_is_on_the_phone() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hears("a", 33.0);
        bench.shell.pass(bench.shell.keep.unwrap());
        drop(bench);
        let server = away();
        let mut bench = Bench::new(&folder);
        bench.has_on_phone(&["a", "c"]);
        assert_eq!(bench.app.shown(), Some(("a".into(), false)));
        assert_eq!(bench.app.0.lock().unwrap().shown.as_ref().unwrap().position, 33.0);
        bench.asks(&server);
        bench.hears_the_server();
        assert_eq!(bench.app.shown(), Some(("a".into(), false)));
        assert!(bench.app.done().iter().all(|did| !did.starts_with("play")));
        assert_eq!(bench.taps(Tap::Play), ["play a from 33"]);
        assert_eq!(bench.hears("a", 34.0), ["load c"]);
        assert_eq!(bench.ends("a"), ["play c from 0"]);
    }

    #[test]
    fn a_server_that_answers_with_anything_but_the_queue_is_away_and_keeps_all_that_was_told() {
        let page = Value::String("<html>Sign in</html>".into());
        let error = json!({ "error": "internal" });
        for instead in [(500, error), (502, page.clone()), (200, page.clone()), (200, Value::Null), (401, page), (200, json!({}))] {
            let folder = Folder::new();
            let mut server = Fake { instead: Some(instead.clone()), ..Fake::new() };
            // On a read of the session.
            let mut bench = cut_off(&folder, &server);
            assert!(bench.shell.player.is_away(), "{instead:?}");
            // And as it is told something.
            assert_eq!(bench.taps(Tap::Next), ["play c from 0"], "{instead:?}");
            bench.talk.rests = None;
            bench.asks(&server);
            bench.hears_the_server();
            assert!(bench.shell.player.is_away(), "{instead:?}");
            assert_eq!(log_of(&folder, "kara"), ["position", "move", "started"], "{instead:?}");
            assert_eq!(bench.app.shown(), Some(("c".into(), true)));
            server.instead = None;
            bench.shell.hear(Message::Online);
            bench.asks(&server);
            assert!(log_of(&folder, "kara").is_empty(), "{instead:?}");
        }
    }

    #[test]
    fn a_server_that_is_away_is_asked_again_while_something_plays_or_is_to_be_told_and_else_when_called_for() {
        let folder = Folder::new();
        let server = away();
        let mut bench = Bench::new(&folder);
        bench.has_on_phone(&["a"]);
        bench.answers(session());
        bench.asks(&server);
        assert!(bench.talk.rests.is_some() && bench.talk.due().is_none());
        // Something else heard from it.
        bench.shell.hear(Message::Reached);
        server.asked();
        bench.asks(&server);
        assert_eq!(server.asked(), ["GET /api/sessions/this"]);
        assert!(bench.talk.due().is_none());
        // Whoever taps may know better. While it plays, it is asked every now and then.
        bench.taps(Tap::Play);
        bench.asks(&server);
        assert_eq!(server.asked().len(), 1);
        let until = bench.talk.due().unwrap().duration_since(Instant::now());
        assert!(until > Duration::from_secs(8) && until <= FIRST_REST, "{until:?}");
        // Paused, it has the place to tell.
        bench.hears("a", 5.0);
        bench.taps(Tap::Pause);
        bench.asks(&server);
        assert!(!log_of(&folder, "kara").is_empty() && bench.talk.due().is_some());
    }

    #[test]
    fn a_word_of_the_server_while_it_is_not_away_changes_nothing() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        let server = Fake::new();
        bench.asks(&server);
        bench.hears_the_server();
        bench.asks(&server);
        server.asked();
        let read = bench.talk.read;
        bench.shell.hear(Message::Reached);
        bench.asks(&server);
        assert_eq!((server.asked(), bench.talk.read), (vec![], read));
        assert_eq!(bench.app.0.lock().unwrap().reached, 0);
    }

    #[test]
    fn once_it_is_back_the_log_goes_first_and_what_plays_goes_on() {
        let folder = Folder::new();
        let mut server = away();
        let mut bench = cut_off(&folder, &server);
        bench.taps(Tap::Next);
        bench.hears("c", 3.0);
        bench.asks(&server);
        bench.hears_the_server();
        assert_eq!(bench.app.0.lock().unwrap().reached, 0);
        server.is_away = false;
        server.asked();
        // The server has it as the player told it.
        let there = bench.shell.player.kept(&bench.app).unwrap();
        *server.session.lock().unwrap() = serde_json::to_value(there).unwrap()["session"].take();
        bench.shell.hear(Message::Online);
        bench.asks(&server);
        assert_eq!(server.asked(), ["POST /api/sessions/this/commands"]);
        bench.app.done();
        bench.hears_the_server();
        assert_eq!((bench.app.shown(), bench.app.done()), (Some(("c".into(), true)), vec!["load b".to_string()]));
        // What else waits for the server hears of it once.
        assert_eq!(bench.app.0.lock().unwrap().reached, 1);
        bench.shell.hear(Message::Online);
        bench.asks(&server);
        bench.hears_the_server();
        assert_eq!(bench.app.0.lock().unwrap().reached, 1);
    }

    #[test]
    fn a_slow_answer_is_not_waited_for_and_counts_when_it_comes() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut bench = Bench::playing(&folder);
        bench.asks(&server);
        bench.hears_the_server();
        bench.talk.slow = Duration::from_millis(20);
        *server.is_stuck.lock().unwrap() = true;
        bench.taps(Tap::Next);
        while let Ok(word) = bench.talk.words.try_recv() {
            bench.talk.hear(word);
        }
        let asks = async { tokio::time::timeout(Duration::from_millis(100), bench.talk.ask(&server)).await.is_err() };
        assert!(tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(asks));
        bench.hears_the_server();
        assert!(bench.shell.player.is_away());
        // Nothing of the log is lost with it.
        assert!(log_of(&folder, "kara").contains(&"started".to_string()));
        bench.asks(&server);
        bench.hears_the_server();
        assert!(!bench.shell.player.is_away());
    }

    #[test]
    fn what_was_done_with_no_server_is_there_after_the_app_was_killed_and_told_once() {
        let folder = Folder::new();
        let mut server = away();
        let mut bench = cut_off(&folder, &server);
        bench.taps(Tap::Next);
        bench.taps(Tap::PlayNext { songs: vec![listed("x")], page: None });
        bench.asks(&server);
        let told = log_of(&folder, "kara");
        assert_eq!(told, ["position", "move", "started", "add"]);
        bench.shell.pass(bench.shell.keep.unwrap());
        drop(bench);
        let mut bench = Bench::new(&folder);
        assert_eq!(bench.app.shown(), Some(("c".into(), false)));
        assert_eq!(log_of(&folder, "kara"), told);
        server.is_away = false;
        bench.asks(&server);
        assert!(log_of(&folder, "kara").is_empty());
        assert_eq!(server.got.lock().unwrap().len(), 4);
    }
}
