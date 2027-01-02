//! Songs played, told to the server once each is over, for what Home starts from. A play waits here until the
//! server has it, so one heard offline, or cut off by the app's end, is told later. The server keeps one play of a
//! song at a moment, so telling it twice adds nothing.
//!
//! Each person's wait in a file of their own, `auralis-plays-<their id>.json`, also while someone else is signed
//! in. Until the server has said whose the sign-in is, they wait in `auralis-plays.json`, where every version up to
//! 1.6.3-9 kept them.
//!
//! Nothing here is on the way of playing: this task has its own queue, and what it cannot send waits.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TryRecvError;

use super::files::{file_of, read_kept, write_private};
use super::lists::Server;

const RETRY_EVERY: Duration = Duration::from_secs(5 * 60);
/// As many as the server takes at once.
const MOST_AT_ONCE: usize = 200;
const MOST_WAITING: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Play {
    pub item: String,
    /// When it began, in milliseconds since 1970.
    pub at: i64,
    /// Seconds spent playing it, by the clock.
    pub listened: f64,
    /// Where in it, in seconds, it was left. The server knows its length, and so whether it was skipped.
    pub position: f64,
    /// Whether the server planned it as it played, and so counted it already.
    pub planned: bool,
}

impl Play {
    fn body(&self) -> Option<Value> {
        let (source, id) = self.item.split_once(':')?;
        Some(json!({
            "ref": { "source": source, "id": id },
            "at": self.at,
            "listened": self.listened,
            "position": self.position,
            "planned": self.planned,
        }))
    }
}

pub enum Told {
    /// What plays, as if it were left now. Kept only for when the app ends before the song does.
    Playing(Play),
    Over(Play),
    /// Neither what plays nor anything that waits is to be told.
    Forget,
    /// The person, by the name they sign in with, signed out. What they played waits for them.
    SignedOut { username: Option<String> },
    /// The server may be there again.
    Retry,
}

/// Who is signed in.
#[derive(Clone, Default)]
pub(crate) struct Listener {
    /// Their Auralis id, once the server has said it.
    pub person: Option<String>,
    pub username: Option<String>,
    /// Whether songs played are told.
    pub learns: bool,
    /// Whether Auralis has their queue, which goes on with the song the app's end cut off.
    pub owns_queue: bool,
}

/// The server, as far as the plays need it.
pub(crate) trait Listens: Server {
    fn listener(&self) -> Listener;
    /// Whose the sign-in is, asked of the server unless that is known. None when it does not say.
    fn find_person(&self) -> impl Future<Output = Result<Option<String>, String>> + Send;
    /// Asks where the person got to elsewhere in what was heard here with no word of that. What was heard here is told
    /// next, and then nobody knows any more.
    fn look_elsewhere(&self) -> impl Future<Output = ()> + Send {
        std::future::ready(())
    }
    /// The server took what was told.
    fn has_told(&self) {}
    /// The server answered with this queue.
    fn has_queue(&self, _session: &super::line::Session) {}
}

#[derive(Default, Serialize)]
struct Kept {
    playing: Option<Play>,
    waiting: Vec<Play>,
}

impl Kept {
    /// What `file` keeps. A play that cannot be read takes no other with it.
    fn read(file: &Path) -> Kept {
        let kept = read_kept(file);
        let waiting = kept["waiting"].as_array().into_iter().flatten();
        Kept {
            playing: Play::deserialize(&kept["playing"]).ok(),
            waiting: waiting.filter_map(|play| Play::deserialize(play).ok()).collect(),
        }
    }

    /// Every play in it, what the app's end cut off too.
    fn all(self) -> impl Iterator<Item = Play> {
        self.waiting.into_iter().chain(self.playing)
    }
}

/// The plays of whoever is signed in.
struct Plays {
    dir: PathBuf,
    /// None until the server has said it.
    person: Option<String>,
    kept: Kept,
}

impl Plays {
    fn open(dir: PathBuf, who: &Listener) -> Plays {
        let kept = Kept { playing: None, waiting: Kept::read(&unnamed(&dir)).all().collect() };
        let mut plays = Plays { dir, person: None, kept };
        if let Some(person) = &who.person {
            if who.owns_queue {
                plays.kept.playing = Kept::read(&file_of(&plays.dir, "plays", person)).playing;
            }
            plays.becomes(person, who.username.as_deref());
        }
        plays
    }

    fn file(&self) -> PathBuf {
        match &self.person {
            Some(person) => file_of(&self.dir, "plays", person),
            None => unnamed(&self.dir),
        }
    }

    fn save(&self) -> bool {
        let saved = write_private(&self.file(), &self.kept);
        if let Err(e) = &saved {
            tracing::error!("[AURALIS] could not keep the songs played: {e}");
        }
        saved.is_ok()
    }

    /// Those kept until now turn out to be `person`'s, and join what they left here before.
    fn becomes(&mut self, person: &str, username: Option<&str>) {
        let mut before = vec![unnamed(&self.dir)];
        self.person = Some(person.into());
        let mut waiting: Vec<Play> = Kept::read(&self.file()).all().collect();
        if let Some(username) = username {
            let file = left_by(&self.dir, username);
            waiting.extend(Kept::read(&file).all());
            before.push(file);
        }
        let playing = self.kept.playing.as_ref().map(|play| play.at);
        waiting.retain(|play| Some(play.at) != playing);
        waiting.append(&mut self.kept.waiting);
        self.kept.waiting = waiting;
        self.trim();
        // Only once they are in their new place do they leave the old one.
        if self.save() {
            before.iter().for_each(|file| drop(std::fs::remove_file(file)));
        }
    }

    /// Whoever signed out left what they played, also what still played then. Nobody's come next.
    fn leave(&mut self, username: Option<&str>) {
        self.kept.waiting.extend(self.kept.playing.take());
        self.trim();
        if self.person.is_none() {
            // Their id was never learned, so their name says whose these are.
            let file = left_by(&self.dir, username.unwrap_or_default());
            let mut waiting: Vec<Play> = Kept::read(&file).all().collect();
            waiting.append(&mut self.kept.waiting);
            if !waiting.is_empty() && write_private(&file, &Kept { playing: None, waiting }).is_ok() {
                let _ = std::fs::remove_file(unnamed(&self.dir));
            }
        } else {
            self.save();
        }
        self.person = None;
        self.kept = Kept::default();
    }

    fn trim(&mut self) {
        let over = self.kept.waiting.len().saturating_sub(MOST_WAITING);
        self.kept.waiting.drain(..over);
    }

    /// Whether `left` is another play than `now`, one the app's end cut off, and so is to be told too.
    fn is_over(&mut self, left: Option<Play>, now: &Play) -> bool {
        let left = left.filter(|left| left.at != now.at && left.listened > 0.0);
        let is_over = left.is_some();
        self.kept.waiting.extend(left);
        self.trim();
        is_over
    }

    /// Takes in what was told, and says whether to tell the server now.
    fn hear(&mut self, told: Told) -> bool {
        match told {
            Told::Playing(play) => {
                let left = self.kept.playing.replace(play.clone());
                if self.is_over(left, &play) {
                    self.save();
                    return true;
                }
            }
            Told::Over(play) => {
                let left = self.kept.playing.take();
                self.is_over(left, &play);
                self.kept.waiting.push(play);
                self.trim();
                self.save();
                return true;
            }
            Told::Forget => self.kept = Kept::default(),
            Told::SignedOut { username } => {
                self.leave(username.as_deref());
                return false;
            }
            Told::Retry => return true,
        }
        self.save();
        false
    }

    /// Takes out of what waits what the server has now, once it is known whose they are.
    async fn tell(&mut self, server: &impl Listens) {
        if server.token().is_some() && (self.person.is_none() || self.person != server.listener().person) {
            if self.person.is_some() {
                // Another sign-in than the one they were kept for, if only a new one of the same person.
                self.leave(None);
            }
            match server.find_person().await {
                Ok(Some(person)) => self.becomes(&person, server.listener().username.as_deref()),
                // An older server, which has no name for them. They are told all the same.
                Ok(None) => {}
                Err(e) => return tracing::warn!("[AURALIS] plays wait: {e}"),
            }
        }
        let mut most = MOST_AT_ONCE;
        while !self.kept.waiting.is_empty() {
            // Someone else may have signed in since, of which this will hear.
            let who = server.listener();
            if !who.learns || who.person != self.person {
                return;
            }
            let part = self.kept.waiting.len().min(most);
            let plays: Vec<Value> = self.kept.waiting[..part].iter().filter_map(Play::body).collect();
            match server.ask(Method::POST, "/api/plays", Some(json!({ "plays": plays }))).await {
                Ok((200, answer)) if answer["ok"] == true => {}
                // One of them would be refused every time, and hold up the rest. Half as many show which it is.
                Ok((400, answer)) if answer["error"].is_string() && part > 1 => {
                    most = part / 2;
                    continue;
                }
                Ok((400, answer)) if answer["error"].is_string() => {
                    tracing::warn!("[AURALIS] a play was refused")
                }
                Ok((status, _)) => return tracing::warn!("[AURALIS] plays not taken: {status}"),
                Err(e) => return tracing::warn!("[AURALIS] plays wait: {e}"),
            }
            self.kept.waiting.drain(..part);
            self.save();
            most = (most * 2).min(MOST_AT_ONCE);
        }
    }
}

/// Where plays wait before it is known whose they are.
fn unnamed(dir: &Path) -> PathBuf {
    dir.join("auralis-plays.json")
}

/// Where the plays wait of someone who signed out before their id was known. No id has an `@`.
fn left_by(dir: &Path, username: &str) -> PathBuf {
    file_of(dir, "plays", &format!("@{username}"))
}

pub(crate) async fn keep(server: &'static impl Listens, mut told: mpsc::UnboundedReceiver<Told>, dir: PathBuf) {
    let mut plays = Plays::open(dir, &server.listener());
    let mut tell_now = true;
    loop {
        // All that was told comes first, as it may say that someone signed out.
        let next = match told.try_recv() {
            Ok(next) => next,
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {
                if std::mem::take(&mut tell_now) {
                    plays.tell(server).await;
                    continue;
                }
                if plays.kept.waiting.is_empty() {
                    let Some(next) = told.recv().await else { return };
                    next
                } else {
                    match tokio::time::timeout(RETRY_EVERY, told.recv()).await {
                        Ok(Some(next)) => next,
                        Ok(None) => return,
                        Err(_) => Told::Retry,
                    }
                }
            }
        };
        tell_now |= plays.hear(next);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::files::tests::Folder;
    use super::*;

    fn play(at: i64) -> Play {
        Play { item: "jellyfin:a".into(), at, listened: 200.0, position: 201.5, planned: false }
    }

    /// Someone signed in as Kara, whose id the server says when it is asked.
    struct Fake {
        who: Mutex<Listener>,
        person: Result<Option<String>, String>,
        says: Mutex<Result<(u16, Value), String>>,
        told: Mutex<Vec<i64>>,
        /// The plays, by when they began, that no batch may have.
        refuses: Vec<i64>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                who: Mutex::new(Listener { username: Some("Kara".into()), learns: true, ..Listener::default() }),
                person: Ok(Some("kara".into())),
                says: Mutex::new(Ok((200, json!({ "ok": true })))),
                told: Mutex::default(),
                refuses: vec![],
            }
        }

        fn says(&self, says: Result<(u16, Value), String>) {
            *self.says.lock().unwrap() = says;
        }

        fn told(&self) -> Vec<i64> {
            std::mem::take(&mut self.told.lock().unwrap())
        }
    }

    impl Server for Fake {
        fn ask(
            &self,
            _: Method,
            path: &str,
            body: Option<Value>,
        ) -> impl Future<Output = Result<(u16, Value), String>> + Send {
            assert_eq!(path, "/api/plays");
            let mut says = self.says.lock().unwrap().clone();
            let has = |at: &i64| body.as_ref().unwrap()["plays"].as_array().unwrap().iter().any(|play| play["at"] == *at);
            if self.refuses.iter().any(has) {
                says = Ok((400, json!({ "error": "bad_request" })));
            }
            if matches!(&says, Ok((200, answer)) if answer["ok"] == true) {
                let body = body.unwrap();
                let plays = body["plays"].as_array().unwrap().iter();
                self.told.lock().unwrap().extend(plays.map(|p| p["at"].as_i64().unwrap()));
            }
            std::future::ready(says)
        }

        fn token(&self) -> Option<String> {
            Some("a token".into())
        }
    }

    impl Listens for Fake {
        fn listener(&self) -> Listener {
            self.who.lock().unwrap().clone()
        }

        fn find_person(&self) -> impl Future<Output = Result<Option<String>, String>> + Send {
            if let Ok(Some(person)) = &self.person {
                self.who.lock().unwrap().person = Some(person.clone());
            }
            std::future::ready(self.person.clone())
        }
    }

    fn open(folder: &Folder, server: &Fake) -> Plays {
        Plays::open(folder.0.clone(), &server.listener())
    }

    fn kept_in(folder: &Folder, file: &str) -> Vec<i64> {
        Kept::read(&folder.0.join(file)).all().map(|play| play.at).collect()
    }

    /// As version 1.6.3-9 wrote it.
    fn left_by_an_installed_version(folder: &Folder) {
        let one = |at| json!({ "item": "ytmusic:b", "at": at, "listened": 31.5, "position": 32.0, "planned": true });
        let kept = json!({ "playing": one(3), "waiting": [one(1), one(2)] });
        std::fs::write(unnamed(&folder.0), serde_json::to_vec_pretty(&kept).unwrap()).unwrap();
    }

    #[tokio::test]
    async fn what_an_installed_version_left_is_told_as_the_person_signed_in() {
        let folder = Folder::new();
        left_by_an_installed_version(&folder);
        let server = Fake::new();
        open(&folder, &server).tell(&server).await;
        assert_eq!(server.told(), [1, 2, 3]);
        assert_eq!(folder.files(), ["auralis-plays-kara.json"]);
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [0; 0]);
    }

    #[tokio::test]
    async fn what_an_installed_version_left_waits_while_the_server_is_away() {
        let folder = Folder::new();
        left_by_an_installed_version(&folder);
        let server = Fake { person: Err("Could not reach Auralis".into()), ..Fake::new() };
        let mut plays = open(&folder, &server);
        plays.tell(&server).await;
        // The app ends and starts again, with another song heard before.
        plays.hear(Told::Over(play(4)));
        drop(plays);
        assert_eq!(kept_in(&folder, "auralis-plays.json"), [1, 2, 3, 4]);

        // It then says whose they are, but does not take them.
        let server = Fake::new();
        server.says(Ok((503, Value::Null)));
        open(&folder, &server).tell(&server).await;
        assert_eq!(folder.files(), ["auralis-plays-kara.json"]);
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [1, 2, 3, 4]);
    }

    #[test]
    fn they_stay_in_the_old_file_when_the_new_one_cannot_be_written() {
        let folder = Folder::new();
        left_by_an_installed_version(&folder);
        // A folder stands where the file would be written.
        std::fs::create_dir(folder.0.join("auralis-plays-kara.json.new")).unwrap();
        let mut plays = open(&folder, &Fake::new());
        plays.becomes("kara", None);
        assert_eq!(kept_in(&folder, "auralis-plays.json"), [1, 2, 3]);
        assert_eq!(plays.kept.waiting.len(), 3);
    }

    #[tokio::test]
    async fn a_song_the_app_s_end_cut_off_is_told_once_whether_or_not_the_queue_goes_on_with_it() {
        let cut_off = |owns_queue| {
            let folder = Folder::new();
            let server = Fake::new();
            *server.who.lock().unwrap() =
                Listener { person: Some("kara".into()), learns: true, owns_queue, ..Listener::default() };
            let mut plays = open(&folder, &server);
            plays.hear(Told::Over(play(1)));
            plays.hear(Told::Playing(play(2)));
            drop(plays);
            let plays = open(&folder, &server);
            (folder, server, plays)
        };
        let (_folder, server, mut plays) = cut_off(false);
        plays.tell(&server).await;
        assert_eq!(server.told(), [1, 2]);

        let (_folder, server, mut plays) = cut_off(true);
        plays.tell(&server).await;
        assert_eq!(server.told(), [1]);
        plays.hear(Told::Playing(play(2)));
        plays.hear(Told::Over(play(2)));
        plays.tell(&server).await;
        assert_eq!(server.told(), [2]);

        // The queue has gone on to another meanwhile.
        for next in [Told::Playing(play(3)), Told::Over(play(3))] {
            let (_folder, server, mut plays) = cut_off(true);
            assert!(plays.hear(next));
            plays.tell(&server).await;
            assert_eq!(server.told()[..2], [1, 2]);
        }
    }

    #[tokio::test]
    async fn a_play_that_cannot_be_read_takes_no_other_with_it() {
        let folder = Folder::new();
        let kept = json!({ "playing": null, "waiting": [play(1), { "item": 5 }, play(2)] });
        std::fs::write(unnamed(&folder.0), kept.to_string()).unwrap();
        let server = Fake::new();
        open(&folder, &server).tell(&server).await;
        assert_eq!(server.told(), [1, 2]);
    }

    #[tokio::test]
    async fn signing_out_keeps_a_persons_plays_until_they_are_back() {
        let folder = Folder::new();
        let kara = Fake::new();
        let mut plays = open(&folder, &kara);
        plays.tell(&kara).await;
        kara.says(Err("Could not reach Auralis".into()));
        plays.hear(Told::Over(play(1)));
        plays.hear(Told::Playing(play(2)));
        plays.hear(Told::SignedOut { username: Some("Kara".into()) });

        let otto = Fake { person: Ok(Some("otto".into())), ..Fake::new() };
        plays.hear(Told::Over(play(3)));
        plays.tell(&otto).await;
        assert_eq!(otto.told(), [3]);
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [1, 2]);

        plays.hear(Told::SignedOut { username: Some("Otto".into()) });
        let kara = Fake::new();
        plays.tell(&kara).await;
        assert_eq!(kara.told(), [1, 2]);
    }

    #[tokio::test]
    async fn signed_out_before_the_server_said_who_they_are_they_wait_under_the_name() {
        let folder = Folder::new();
        left_by_an_installed_version(&folder);
        let mut plays = open(&folder, &Fake::new());
        plays.hear(Told::SignedOut { username: Some("Kara".into()) });
        let otto = Fake { person: Ok(Some("otto".into())), ..Fake::new() };
        otto.who.lock().unwrap().username = Some("Otto".into());
        plays.tell(&otto).await;
        assert_eq!(otto.told(), [0; 0]);
        plays.hear(Told::SignedOut { username: Some("Otto".into()) });
        let kara = Fake::new();
        plays.tell(&kara).await;
        assert_eq!(kara.told(), [1, 2, 3]);
        assert_eq!(folder.files(), ["auralis-plays-kara.json", "auralis-plays-otto.json"]);
    }

    #[tokio::test]
    async fn nobody_elses_plays_go_out_under_a_new_sign_in() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut plays = open(&folder, &server);
        plays.tell(&server).await;
        plays.hear(Told::Over(play(1)));
        // Otto has signed in, and the word that Kara left is still on its way here.
        let otto = Fake { person: Ok(Some("otto".into())), ..Fake::new() };
        plays.tell(&otto).await;
        assert_eq!(otto.told(), [0; 0]);
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [1]);
    }

    #[tokio::test]
    async fn the_same_person_signed_in_anew_is_told_of() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut plays = open(&folder, &server);
        plays.tell(&server).await;
        // The server took no more of the old sign-in, and nobody signed out here.
        server.who.lock().unwrap().learns = false;
        plays.hear(Told::Over(play(1)));
        plays.tell(&server).await;
        *server.who.lock().unwrap() = Listener { learns: true, ..Listener::default() };
        plays.tell(&server).await;
        assert_eq!(server.told(), [1]);
    }

    #[tokio::test]
    async fn a_server_that_does_not_say_who_they_are_is_told_all_the_same() {
        let folder = Folder::new();
        left_by_an_installed_version(&folder);
        let server = Fake { person: Ok(None), ..Fake::new() };
        open(&folder, &server).tell(&server).await;
        assert_eq!(server.told(), [1, 2, 3]);
        assert_eq!(kept_in(&folder, "auralis-plays.json"), [0; 0]);
    }

    #[tokio::test]
    async fn only_the_servers_own_word_lets_go_of_a_play() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut plays = open(&folder, &server);
        plays.hear(Told::Over(play(1)));
        // A page something on the way answers with, and a server that is down.
        for (status, answer) in [(200, Value::Null), (400, Value::Null), (502, json!({ "error": "upstream" }))] {
            server.says(Ok((status, answer)));
            plays.tell(&server).await;
            assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [1]);
        }
        server.says(Ok((400, json!({ "error": "bad_request" }))));
        plays.tell(&server).await;
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [0; 0]);
    }

    #[tokio::test]
    async fn a_play_the_server_refuses_takes_no_other_with_it() {
        let folder = Folder::new();
        let server = Fake { refuses: vec![7, 100, 205], ..Fake::new() };
        let mut plays = open(&folder, &server);
        plays.kept.waiting = (1..=300).map(play).collect();
        plays.tell(&server).await;
        let taken: Vec<i64> = (1..=300).filter(|at| ![7, 100, 205].contains(at)).collect();
        assert_eq!(server.told(), taken);
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [0; 0]);
    }

    #[tokio::test]
    async fn once_songs_are_turned_private_nothing_of_them_is_told_or_kept() {
        let folder = Folder::new();
        let server = Fake::new();
        let mut plays = open(&folder, &server);
        plays.hear(Told::Over(play(1)));
        plays.hear(Told::Playing(play(2)));
        plays.hear(Told::Forget);
        plays.tell(&server).await;
        assert_eq!(server.told(), [0; 0]);
        assert_eq!(kept_in(&folder, "auralis-plays-kara.json"), [0; 0]);
    }
}
