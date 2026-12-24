//! What runs the player of Auralis's queue: one thread that owns it and hears of everything in turn, a tap, a word
//! of the engine, an answer, and does what the player says to. One task beside it speaks with the server: it sends
//! the log and reads the session, a request at a time. Neither needs the page.
//!
//! The queue is Auralis's while someone is signed in whose songs may be told and `server_queue` is on. Audion's own
//! queue has it for a while when something plays that this one does not hold: the player is then set aside, paused,
//! until the next tap.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam::channel::{self, Receiver, RecvTimeoutError, Sender};
use reqwest::Method;
use serde::Deserialize;
use tokio::sync::{mpsc, oneshot};

use super::files::{file_of, read_kept, write_private};
use super::line::Session;
use super::log::{self, Log, Next, SESSION};
use super::plays::{Listens, Play};
use super::queue::{Effect, Event, Kept, Player, Snapshot, Tap, World};

/// How soon a change is on the disk, and how often where the song is.
const KEEP_CHANGE: Duration = Duration::from_secs(1);
const KEEP_PLACE: Duration = Duration::from_secs(5);
/// For how long a tap made before there is a session waits for it. Nobody expects music to start after that.
const TAP_WAITS: Duration = Duration::from_secs(30);
/// The wait before the session is asked for again. It doubles with each try.
const FIRST_REST: Duration = Duration::from_secs(10);
const LONGEST_REST: Duration = Duration::from_secs(60);

/// Who is there to play for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    /// Whether Auralis has their queue.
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
    fn show(&self, shown: Option<Box<Snapshot>>);
    /// Whoever is signed in hears this song, or it is over.
    fn heard(&self, play: Play, over: bool);
}

/// What the player's thread hears.
pub enum Message {
    /// The sign-in, or what may be told, may have changed.
    Look,
    Tap(Tap),
    Engine(Event),
    /// Audion's own queue is to play. Answered once this one is silent.
    SetAside(oneshot::Sender<()>),
    Now(oneshot::Sender<Option<Snapshot>>),
    /// The server's answer, to who was there on that visit.
    Answered { visit: u64, event: Event },
    OtherPerson { visit: u64, person: String },
}

/// What the task that speaks with the server hears.
enum Word {
    /// Someone's queue is open, and this is their log.
    Open { visit: u64, log: Arc<Mutex<Log>> },
    Close,
    /// Find out whose the sign-in is.
    FindPerson,
    /// There is more in the log.
    Logged,
    /// Read the session after this long, in the place of a read still to come.
    Read { after: Duration },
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
    open: Option<Open>,
    /// Every log opened, as a request for one may still be under way when its person comes back.
    logs: HashMap<String, Arc<Mutex<Log>>>,
    visits: u64,
    /// Whether there is a session, and so whether taps do anything.
    has_session: bool,
    early: Vec<(Instant, Tap)>,
    wake: Option<(Instant, u64)>,
    keep: Option<Instant>,
}

/// Whose queue is open.
struct Open {
    person: String,
    visit: u64,
    log: Arc<Mutex<Log>>,
}

/// The task that speaks with the server, before it runs.
pub struct Talk {
    words: mpsc::UnboundedReceiver<Word>,
    say: Sender<Message>,
    changes: Arc<AtomicU64>,
    to: Option<(u64, Arc<Mutex<Log>>)>,
    finds: bool,
    read: Option<Instant>,
    /// The server is left alone until then.
    rests: Option<Instant>,
    tries: u32,
}

/// The way to the player's thread, and what hears there.
pub fn way() -> (Sender<Message>, Receiver<Message>) {
    channel::unbounded()
}

/// The two that run the player: `Shell` on a thread of its own, and `Talk` as a task.
pub fn new<O: Outside>(outside: O, dir: PathBuf, (say, inbox): (Sender<Message>, Receiver<Message>)) -> (Shell<O>, Talk) {
    let (talk, words) = mpsc::unbounded_channel();
    let changes = Arc::new(AtomicU64::new(0));
    let shell = Shell {
        outside,
        dir,
        player: Player::default(),
        inbox,
        talk,
        changes: changes.clone(),
        owns: None,
        aside: false,
        open: None,
        logs: HashMap::new(),
        visits: 0,
        has_session: false,
        early: Vec::new(),
        wake: None,
        keep: None,
    };
    let talk = Talk { words, say, changes, to: None, finds: false, read: None, rests: None, tries: 0 };
    (shell, talk)
}

impl<O: Outside> Shell<O> {
    pub fn run(mut self) {
        self.look();
        loop {
            let due = self.wake.map(|(at, _)| at).into_iter().chain(self.keep).min();
            let message = match due {
                Some(at) => self.inbox.recv_deadline(at),
                None => self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match message {
                Ok(message) => self.hear(message),
                Err(RecvTimeoutError::Timeout) => self.pass(Instant::now()),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn hear(&mut self, message: Message) {
        match message {
            Message::Look => self.look(),
            Message::Tap(tap) => self.tapped(tap),
            Message::Engine(event) => {
                if !self.aside {
                    let plays = matches!(event, Event::Position { listened, .. } if listened > 0.0);
                    self.happens(event);
                    if plays {
                        self.keep_within(KEEP_PLACE);
                    }
                }
            }
            Message::SetAside(done) => {
                self.set_aside();
                let _ = done.send(());
            }
            Message::Now(reply) => {
                let _ = reply.send(self.player.snapshot());
            }
            Message::Answered { visit, event } if self.is_open(visit) => self.happens(event),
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
    }

    // ── Whose queue it is ───────────────────────────────────────────────────

    fn look(&mut self) {
        let Who { owns, person } = self.outside.who();
        if self.owns == Some(false) && owns {
            // Audion's queue has had it, and may be playing.
            self.aside = true;
        }
        self.owns = Some(owns);
        let person = person.filter(|_| owns);
        if self.open.as_ref().map(|open| &open.person) != person.as_ref() {
            self.leave();
            if let Some(person) = person {
                self.enter(person);
            }
        }
        if self.open.is_none() {
            self.tell(if owns { Word::FindPerson } else { Word::Close });
        }
        if !owns {
            self.early.clear();
        }
        self.outside.plays_here(owns && !self.aside);
    }

    fn enter(&mut self, person: String) {
        let log = self.logs.entry(person.clone()).or_insert_with(|| Arc::new(Mutex::new(Log::open(&self.dir, &person))));
        let log = log.clone();
        self.visits += 1;
        self.tell(Word::Open { visit: self.visits, log: log.clone() });
        let kept = Kept::deserialize(read_kept(&file_of(&self.dir, "queue", &person))).ok();
        self.open = Some(Open { person, visit: self.visits, log });
        self.happens(Event::SignedIn { kept: kept.map(Box::new) });
        self.tell(Word::Read { after: Duration::ZERO });
    }

    /// The player says a last time where it was, and falls silent. Only then is the log closed.
    fn leave(&mut self) {
        if self.open.is_none() {
            return;
        }
        self.early.clear();
        self.save();
        self.happens(Event::SignedOut);
        self.open = None;
        (self.wake, self.keep) = (None, None);
        self.tell(Word::Close);
    }

    /// Lets go of the engine, and has all as after a start of the app.
    fn set_aside(&mut self) {
        if self.owns != Some(true) || self.aside {
            return;
        }
        self.save();
        self.wake = None;
        match self.player.kept(&self.outside) {
            Some(kept) => self.happens(Event::SignedIn { kept: Some(Box::new(kept)) }),
            None => self.outside.engine(Effect::Stop),
        }
        self.outside.engine(Effect::Loop(false));
        self.aside = true;
        self.outside.plays_here(false);
    }

    // ── What happens ────────────────────────────────────────────────────────

    fn tapped(&mut self, tap: Tap) {
        if self.owns != Some(true) {
            return;
        }
        if std::mem::take(&mut self.aside) {
            self.outside.engine(Effect::Stop);
            self.outside.engine(Effect::Loop(false));
            self.outside.plays_here(true);
        }
        if self.has_session {
            self.happens(Event::Tap(tap));
        } else {
            self.early.push((Instant::now(), tap));
        }
    }

    fn happens(&mut self, event: Event) {
        let mut words = Vec::new();
        let mut changed = false;
        for effect in self.player.handle(event, &mut self.outside) {
            changed |= matches!(effect, Effect::Log(_) | Effect::Show(_));
            match effect {
                Effect::Log(commands) => {
                    if let Some(open) = &self.open {
                        open.log.lock().unwrap().add(commands);
                        words.push(Word::Logged);
                    }
                }
                Effect::Heard { play, over } => {
                    // Nothing goes out for who left, nor of a song from when that was turned off.
                    let who = self.outside.who();
                    if who.owns && who.person.as_ref() == self.open.as_ref().map(|open| &open.person) {
                        self.outside.heard(play, over);
                    }
                }
                Effect::ReadSession { after } => words.push(Word::Read { after }),
                Effect::Wake { after, turn } => self.wake = Some((Instant::now() + after, turn)),
                Effect::Show(shown) => {
                    self.has_session = shown.is_some();
                    self.outside.show(shown);
                }
                of_engine => self.outside.engine(of_engine),
            }
        }
        // Only what is in the log already counts as told once that is empty.
        self.changes.store(self.player.changes(), Ordering::Release);
        words.into_iter().for_each(|word| self.tell(word));
        if changed {
            self.keep_within(KEEP_CHANGE);
        }
        if self.has_session {
            for (since, tap) in std::mem::take(&mut self.early) {
                if since.elapsed() <= TAP_WAITS {
                    self.happens(Event::Tap(tap));
                }
            }
        }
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
        let who = self.outside.who();
        if !who.owns && who.person.as_ref() == Some(&open.person) {
            // They turned it off that songs are told.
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
                    self.ask(server).await;
                    None
                }
            };
            if let Some(word) = word {
                self.hear(word);
            }
        }
    }

    fn hear(&mut self, word: Word) {
        match word {
            Word::Open { visit, log } => {
                self.close();
                self.to = Some((visit, log));
            }
            Word::Close => self.close(),
            Word::FindPerson if self.finds => {}
            Word::FindPerson => {
                self.close();
                self.finds = true;
            }
            Word::Logged => {}
            Word::Read { after } => self.read = Some(Instant::now() + after),
        }
    }

    fn close(&mut self) {
        (self.to, self.finds, self.read) = (None, false, None);
        self.answered();
    }

    fn logged(&self) -> bool {
        self.to.as_ref().is_some_and(|(_, log)| !log.lock().unwrap().is_empty())
    }

    /// When the server is to be asked something next. None when there is nothing to ask.
    fn due(&self) -> Option<Instant> {
        let at = if self.finds || self.logged() { Some(Instant::now()) } else { self.to.as_ref().and(self.read) };
        at.map(|at| self.rests.map_or(at, |rests| at.max(rests)))
    }

    /// Asks the one thing that comes first. The log goes before the session is read, as each answer to it has that.
    async fn ask(&mut self, server: &impl Listens) {
        if self.finds {
            match server.find_person().await {
                Ok(person) => {
                    self.finds = false;
                    self.answered();
                    if person.is_some() {
                        let _ = self.say.send(Message::Look);
                    }
                }
                Err(e) => self.rest(&e),
            }
        } else if self.logged() {
            self.send(server).await;
        } else {
            self.read(server).await;
        }
    }

    async fn send(&mut self, server: &impl Listens) {
        let Some((visit, log)) = self.to.clone() else { return };
        let asked = self.changes.load(Ordering::Acquire);
        let sent = log::send(server, &log, now).await;
        self.rests = None;
        match sent.then {
            Next::Nothing | Next::More => self.answered(),
            Next::Wait(wait) => self.rests = Some(Instant::now() + wait),
            // They hear of it from the sign-in.
            Next::SignedOut => self.to = None,
            Next::OtherPerson(person) => return self.is_other(visit, person),
        }
        if let Some((_, answer, ids)) = sent.taken {
            self.answer(visit, &log, answer.session, ids, asked);
        }
    }

    async fn read(&mut self, server: &impl Listens) {
        let Some((visit, log)) = self.to.clone() else { return };
        let asked = self.changes.load(Ordering::Acquire);
        let body = match server.ask(Method::GET, SESSION, None).await {
            Ok((200, body)) if body["person"].is_string() => body,
            Ok((status, body)) => {
                // One of an older version has none, and nobody to have one waits for a sign-in.
                if matches!(status, 401 | 404) && body["error"].is_string() {
                    self.read = None;
                    return;
                }
                return self.rest(&format!("the server answered {status}"));
            }
            Err(e) => return self.rest(&e),
        };
        self.read = None;
        self.answered();
        let person = body["person"].as_str().unwrap_or_default();
        if person != log.lock().unwrap().person() {
            return self.is_other(visit, person.into());
        }
        self.answer(visit, &log, Session::deserialize(&body).ok(), HashMap::new(), asked);
    }

    fn answer(&mut self, visit: u64, log: &Mutex<Log>, session: Option<Session>, ids: HashMap<String, String>, asked: u64) {
        let all_told = log.lock().unwrap().is_empty();
        if session.is_none() {
            tracing::warn!("[AURALIS] the session could not be read");
        }
        if all_told && asked != self.changes.load(Ordering::Acquire) {
            // It was changed as this was asked, and told with it. The player leaves such an answer aside.
            self.read.get_or_insert_with(Instant::now);
        }
        let session = session.map(Box::new);
        let _ = self.say.send(Message::Answered { visit, event: Event::Answer { session, ids, asked, all_told } });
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
    use super::super::line::tests::{pick, session_of, song};
    use super::super::line::{Command, Entry, Told};
    use super::super::lists::Server;
    use super::super::plays::Listener;
    use super::super::queue::{Song, Sound};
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
            self.0.lock().unwrap().who = Who { owns, person: person.map(str::to_string) };
        }
    }

    impl World for App {
        fn now(&self) -> i64 {
            1
        }
        fn new_id(&mut self) -> String {
            let mut state = self.0.lock().unwrap();
            state.ids += 1;
            format!("new{}", state.ids)
        }
        fn below(&mut self, _: usize) -> usize {
            0
        }
        fn sound(&mut self, entry: &Entry) -> Option<Sound> {
            Some(Sound { path: path(&entry.item.title), gain: None, streamed: true })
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
        }
        fn engine(&mut self, effect: Effect) {
            let name = |sound: Sound| sound.path.trim_start_matches("http://a/").to_string();
            self.does(match effect {
                Effect::Play { sound, from } => format!("play {} from {from}", name(sound)),
                Effect::Load(sound) => format!("load {}", name(sound)),
                other => format!("{other:?}").to_lowercase(),
            });
        }
        fn show(&self, shown: Option<Box<Snapshot>>) {
            self.0.lock().unwrap().shown = shown.map(|shown| *shown);
        }
        fn heard(&self, play: Play, over: bool) {
            self.0.lock().unwrap().heard.push((play, over));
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
            let (shell, talk) = new(app.clone(), folder.0.clone(), way());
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

        fn taps(&mut self, tap: Tap) -> Vec<String> {
            self.shell.hear(Message::Tap(tap));
            self.app.done()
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
            self.shell.hear(Message::SetAside(done));
            silent.try_recv().unwrap();
            self.app.done()
        }

        /// The server's answer to a read of the session, asked for just now.
        fn answers(&mut self, session: Session) {
            let asked = self.shell.player.changes();
            let event = Event::Answer { session: Some(Box::new(session)), ids: HashMap::new(), asked, all_told: true };
            self.shell.hear(Message::Answered { visit: self.shell.visits, event });
        }

        /// The task hears all it was told, and asks the server for what is due.
        fn asks(&mut self, server: &Fake) {
            while let Ok(word) = self.talk.words.try_recv() {
                self.talk.hear(word);
            }
            if self.talk.due().is_some_and(|at| at <= Instant::now()) {
                tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(self.talk.ask(server));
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
        asked: Mutex<Vec<String>>,
        got: Mutex<Vec<Command>>,
        /// Done while it works out an answer.
        meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                session: Mutex::new(serde_json::to_value(session()).unwrap()),
                person: Ok(Some("kara".into())),
                is_away: false,
                asked: Mutex::default(),
                got: Mutex::default(),
                meanwhile: Mutex::default(),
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
            let session = self.session.lock().unwrap().clone();
            let Some(body) = body else { return Ok((200, session)) };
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
            std::future::ready(self.answer(method, path, body))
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
        // But not for long.
        let mut bench = Bench::new(&Folder::new());
        bench.taps(Tap::Play);
        bench.shell.early[0].0 -= TAP_WAITS;
        bench.answers(session());
        assert_eq!(bench.app.shown(), Some(("a".into(), false)));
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
            tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(talk.ask(server));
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
            Event::Answer { session: Some(Box::new(session())), ids: HashMap::new(), asked, all_told: true };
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
        assert_eq!(bench.taps(Tap::Play), ["stop", "loop(false)", "ours", "play a from 20"]);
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
    fn set_aside_it_is_silent_until_the_next_tap() {
        let folder = Folder::new();
        let mut bench = Bench::playing(&folder);
        bench.hears("a", 20.0);
        assert_eq!(bench.sets_aside(), ["stop", "loop(false)", "not ours"]);
        assert_eq!(log_of(&folder, "kara"), ["position"]);
        // The engine plays something of Audion's.
        assert_eq!(bench.hears("a", 90.0), [""; 0]);
        bench.shell.hear(Message::Engine(Event::Finished));
        assert_eq!(bench.looks(), ["not ours"]);
        assert_eq!(bench.taps(Tap::Play), ["stop", "loop(false)", "ours", "play a from 20"]);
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
        assert_eq!(bench.taps(Tap::Play), ["stop", "loop(false)", "ours", "play a from 0"]);
    }
}
