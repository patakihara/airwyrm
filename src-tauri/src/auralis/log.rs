//! What the player did that Auralis has yet to answer for: its commands, in order, in a file of each person's own.
//! They go from here at once or when the server is reached again, and leave only once it has answered for them.
//! One sent twice applies once, by its id, so nothing is lost or counted twice when the app dies in between. What
//! a person did waits there until they sign in here again.
//!
//! `Log` decides everything and knows no network. `send` is the little that does.
//!
//! It follows Auralis's `web/src/player/log.ts`, and the sending in its `store.ts`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::files::{file_of, read_kept, write_private};
use super::is_song;
use super::line::{Answer, Command, Late, OfKind, QueueType, Told};
use super::lists::Server;

/// As many as the server takes at once.
const MOST_AT_ONCE: usize = 200;
const MOST_WAITING: usize = 10_000;
/// The wait before a server that takes nothing is tried again. It doubles with each try.
const FIRST_WAIT: Duration = Duration::from_secs(10);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// How often, and over how many milliseconds, the server must break on one command, and answer everything else,
/// before that is given up for what waits behind it.
const FAILING_TRIES: u32 = 5;
const FAILING_FOR: i64 = 10 * 60 * 1000;

/// A command sent within so many milliseconds was made while the server answers.
const FRESH: i64 = 2_000;

const COMMANDS: &str = "/api/sessions/this/commands";
/// Whose the sign-in is.
pub const SESSION: &str = "/api/sessions/this";
/// Asked only to see whether the server answers.
const SESSIONS: &str = "/api/sessions";

/// One person's commands. Only one may be open of the same person's at a time.
pub struct Log {
    person: String,
    file: PathBuf,
    commands: Vec<Command>,
    /// How many of the first may have been sent. The server may have applied them, so they stay as they are.
    sent: usize,
    /// How many are still to be sent one at a time, to find the one that is refused.
    singly: usize,
    fault: Option<Fault>,
    tries: u32,
}

/// The command at the head of what the server breaks on.
struct Fault {
    id: String,
    since: i64,
    times: u32,
}

/// What came of a batch sent.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Settled, but for those its results do not name.
    Taken(Box<Answer>),
    /// The sign-in is gone.
    SignedOut,
    /// Something in it will never be taken.
    Refused,
    /// The sign-in is another person's.
    Conflict,
    /// The server broke on it.
    Failing,
    /// Nothing answered, or not the server itself, or it takes nothing now.
    Away,
}

/// What to do after a batch.
#[derive(Debug, PartialEq)]
pub enum Then {
    /// Send the next one.
    GoOn,
    Wait(Duration),
    /// See whether the server answers anything else, and tell `others_answered`.
    AskOthers,
    /// See whose the sign-in is.
    AskWhose,
    /// Send nothing until this person is signed in again.
    Stop,
}

/// What a fault left half done in the log is there still, and the rest of it is good.
pub fn locked(log: &Mutex<Log>) -> MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads what the server said to a batch.
pub fn verdict(said: Result<(u16, Value), String>) -> Verdict {
    let Ok((status, body)) = said else { return Verdict::Away };
    if let Some(answer) = Answer::read(&body).filter(|_| status == 200) {
        return Verdict::Taken(Box::new(answer));
    }
    // What is not in Auralis's own words came from something on the way to it.
    if !body["error"].is_string() {
        return Verdict::Away;
    }
    match status {
        400 | 413 | 422 => Verdict::Refused,
        401 => Verdict::SignedOut,
        409 => Verdict::Conflict,
        500 => Verdict::Failing,
        _ => Verdict::Away,
    }
}

impl Log {
    /// The commands `person` left here.
    pub fn open(dir: &Path, person: &str) -> Log {
        let file = file_of(dir, "commands", person);
        let kept = read_kept(&file);
        let kept = kept["commands"].as_array().into_iter().flatten();
        let commands: Vec<Command> = kept.filter_map(|one| Command::deserialize(one).ok()).collect();
        Log {
            person: person.into(),
            file,
            // Nothing says which of them the app had sent when it ended.
            sent: commands.len(),
            commands,
            singly: 0,
            fault: None,
            tries: 0,
        }
    }

    pub fn person(&self) -> &str {
        &self.person
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Keeps `commands`, to be sent in this order after what waits.
    pub fn add(&mut self, commands: impl IntoIterator<Item = Command>) {
        for command in commands {
            let last = self.commands.len();
            match self.commands.last_mut().filter(|_| last > self.sent) {
                Some(last) if continues(last, &command) => *last = joined(last, command),
                _ => self.commands.push(command),
            }
        }
        let over = self.commands.len().saturating_sub(MOST_WAITING);
        self.commands.drain(..over);
        self.sent = self.sent.saturating_sub(over);
        self.save();
    }

    /// Takes the command `id` out again, unless it may have been sent. Whether it did.
    pub fn take_back(&mut self, id: &str) -> bool {
        let is_unsent = self.commands[self.sent..].iter().any(|command| command.id == id);
        if is_unsent {
            self.let_go(&HashSet::from([id]));
        }
        is_unsent
    }

    /// Drops what is not told for good of the queue of music, by the ids of what is in the one of books and podcasts.
    pub fn forget_music(&mut self, is_spoken: impl Fn(&str) -> bool) {
        let stays = |command: &Command| match &command.told {
            Told::Started(named) => is_spoken(&named.item_id),
            Told::Jump { item_id, .. } | Told::Position { item_id, .. } | Told::Move { item_id, .. } => is_spoken(item_id),
            Told::Remove { item_ids } => item_ids.iter().all(|id| is_spoken(id)),
            Told::Add { refs, of, .. } => match of {
                Some(of) => matches!(of.kind, OfKind::Book | OfKind::Show),
                None => !refs.iter().any(|added| is_song(&added.media.key())),
            },
            Told::Speed(_) => true,
            Told::Clear { queue } | Told::Switch { queue } => *queue == QueueType::Spoken,
            Told::Next | Told::Back | Told::Shuffle { .. } | Told::Repeat { .. } => false,
        };
        let gone: Vec<String> = self.commands.iter().filter(|c| !stays(c)).map(|c| c.id.clone()).collect();
        self.let_go(&gone.iter().map(String::as_str).collect());
    }

    /// The commands to send now, which stay here until they are `settle`d. None when nothing waits.
    pub fn next_batch(&mut self) -> Vec<Command> {
        let most = if self.singly > 0 { 1 } else { MOST_AT_ONCE };
        let batch = self.commands[..self.commands.len().min(most)].to_vec();
        self.sent = self.sent.max(batch.len());
        batch
    }

    /// How many of the first commands come before one that goes on to another entry. Music played by the order it had
    /// here then, and by any other the server would take what lies between for passed over.
    fn played_by_here(&self) -> usize {
        self.commands.iter().rposition(goes_on).unwrap_or(0)
    }

    /// Tells the order of `withheld` after all, if music went on by it while the server was asked.
    fn says_order(&mut self, withheld: Command) {
        if self.commands.iter().any(goes_on) {
            let id = uuid::Uuid::new_v4().to_string();
            self.commands.insert(0, Command { id, late: None, ..withheld });
            self.save();
        }
    }

    /// Takes in what came of `batch`, now, in milliseconds since 1970.
    pub fn settle(&mut self, batch: &[Command], verdict: &Verdict, now: i64) -> Then {
        match verdict {
            Verdict::Taken(answer) => {
                let settled: HashSet<&str> = answer.results.iter().map(|r| r.id.as_str()).collect();
                if !batch.iter().any(|command| settled.contains(command.id.as_str())) {
                    return self.wait();
                }
                self.let_go(&settled);
                self.singly = self.singly.saturating_sub(1);
                self.fault = None;
                self.tries = 0;
                Then::GoOn
            }
            Verdict::Refused => {
                self.tries = 0;
                match batch {
                    [one] => self.set_aside(one),
                    _ => self.singly = batch.len(),
                }
                Then::GoOn
            }
            Verdict::Failing => self.failed(batch, now),
            Verdict::Conflict => Then::AskWhose,
            Verdict::SignedOut => Then::Stop,
            Verdict::Away => self.wait(),
        }
    }

    /// The server broke on `batch`. Whether one command is to blame is asked once it has done so twice, and again
    /// before a lone one is given up.
    fn failed(&mut self, batch: &[Command], now: i64) -> Then {
        let Some(first) = batch.first() else { return self.wait() };
        let fault = match self.fault.take().filter(|fault| fault.id == first.id) {
            Some(fault) => Fault { times: fault.times + 1, ..fault },
            None => Fault { id: first.id.clone(), since: now, times: 1 },
        };
        let ask = if batch.len() == 1 {
            fault.times >= FAILING_TRIES && now - fault.since >= FAILING_FOR
        } else {
            fault.times >= 2
        };
        self.fault = Some(fault);
        if ask { Then::AskOthers } else { self.wait() }
    }

    /// Whether the server answered something else, while it breaks on `batch`.
    pub fn others_answered(&mut self, batch: &[Command], answered: bool) -> Then {
        if !answered {
            // The server is unwell, and no command is to blame.
            self.fault = None;
            return self.wait();
        }
        match batch {
            [one] => self.set_aside(one),
            _ => self.singly = batch.len(),
        }
        Then::GoOn
    }

    /// The server may be there again, and is not left alone for long at first.
    pub fn try_anew(&mut self) {
        self.tries = 0;
    }

    /// How long to leave the server alone.
    pub fn wait(&mut self) -> Then {
        let wait = FIRST_WAIT * 2u32.pow(self.tries.min(8));
        self.tries += 1;
        Then::Wait(wait.min(LONGEST_WAIT))
    }

    /// Gives up a command the server will not take, for what waits behind it.
    fn set_aside(&mut self, command: &Command) {
        let what = serde_json::to_value(&command.told).unwrap_or_default();
        tracing::warn!("[AURALIS] the server would not take a command: {}", what["type"]);
        self.let_go(&HashSet::from([command.id.as_str()]));
        self.singly = 0;
        self.fault = None;
    }

    fn let_go(&mut self, ids: &HashSet<&str>) {
        let gone = |command: &Command| ids.contains(command.id.as_str());
        self.sent -= self.commands[..self.sent].iter().filter(|c| gone(c)).count();
        self.commands.retain(|command| !gone(command));
        self.save();
    }

    /// What cannot be written waits here for as long as the app runs.
    fn save(&self) {
        if let Err(e) = write_private(&self.file, &json!({ "commands": self.commands })) {
            tracing::error!("[AURALIS] could not keep what was played: {e}");
        }
    }
}

/// Whether `next` says where the player now is in the entry that `last` says it of. A seek back over a chapter is
/// told apart, as it changes the queue.
fn continues(last: &Command, next: &Command) -> bool {
    match (&last.told, &next.told) {
        (
            Told::Position { item_id: last, back_to: None, .. },
            Told::Position { item_id: next, back_to: None, .. },
        ) => last == next,
        _ => false,
    }
}

/// `next` with what was heard before `last` too.
fn joined(last: &Command, mut next: Command) -> Command {
    if let (Told::Position { listened: before, .. }, Told::Position { listened, .. }) = (&last.told, &mut next.told) {
        *listened += before;
    }
    next
}

fn goes_on(command: &Command) -> bool {
    matches!(command.told, Told::Started(_) | Told::Jump { .. } | Told::Next)
}

fn orders(command: &Command) -> bool {
    matches!(command.told, Told::Shuffle { order: Some(_), .. })
}

/// `command` as it is sent now. How an album is kept, and the order of a shuffle, are the server's to say, which knows
/// all that is queued. It takes this device's only once music has played by that without it. None when nothing is left.
fn as_sent(command: &Command, is_late: bool) -> Option<Command> {
    let mut sent = command.clone();
    match (&mut sent.told, sent.late.take()) {
        (_, Some(Late::All)) if !is_late => return None,
        (Told::Add { shuffle, .. }, Some(Late::Shuffled(on))) if is_late => *shuffle = Some(on),
        (Told::Shuffle { order, .. }, _) if !is_late => *order = None,
        _ => {}
    }
    Some(sent)
}

/// What came of `send`.
pub struct Sent {
    pub then: Next,
    /// The answer to what was sent. None when it was not taken.
    pub taken: Option<Answer>,
}

#[derive(Debug, PartialEq)]
pub enum Next {
    /// Everything is told.
    Nothing,
    /// More waits, to be sent now.
    More,
    Wait(Duration),
    SignedOut,
    /// Someone else is signed in, by their Auralis id. This log waits for its own person.
    OtherPerson(String),
}

/// Sends what waits longest in `log`, a batch at most. `now` is the time in milliseconds since 1970.
pub(crate) async fn send(server: &impl Server, log: &Mutex<Log>, now: impl Fn() -> i64) -> Sent {
    let (person, batch, by_here) = {
        let mut log = locked(log);
        (log.person.clone(), log.next_batch(), log.played_by_here())
    };
    if batch.is_empty() {
        return Sent { then: Next::Nothing, taken: None };
    }
    if server.token().is_none() {
        return Sent { then: Next::SignedOut, taken: None };
    }
    let sent_at = now();
    let is_late = |at: usize| at < by_here || !(0..FRESH).contains(&(sent_at - batch[at].at));
    let withheld = (0..batch.len()).rfind(|at| !is_late(*at) && orders(&batch[*at])).map(|at| batch[at].clone());
    let mut commands: Vec<Command> =
        batch.iter().enumerate().filter_map(|(at, command)| as_sent(command, is_late(at))).collect();
    if commands.is_empty() {
        commands = batch.iter().filter_map(|command| as_sent(command, true)).collect();
    }
    let sent: HashSet<String> = commands.iter().map(|command| command.id.clone()).collect();
    let (batch, unsaid): (Vec<Command>, Vec<Command>) = batch.into_iter().partition(|c| sent.contains(&c.id));
    let body = json!({ "person": person, "sentAt": sent_at, "commands": commands });
    let verdict = verdict(server.ask(Method::POST, COMMANDS, Some(body)).await);
    let mut then = locked(log).settle(&batch, &verdict, now());
    if matches!(verdict, Verdict::Taken(_)) && then == Then::GoOn {
        let mut log = locked(log);
        log.let_go(&unsaid.iter().map(|command| command.id.as_str()).collect());
        if let Some(withheld) = withheld {
            log.says_order(withheld);
        }
    }
    if then == Then::AskOthers {
        let answered = matches!(server.ask(Method::GET, SESSIONS, None).await, Ok((200, _)));
        then = locked(log).others_answered(&batch, answered);
    }
    let taken = match verdict {
        Verdict::Taken(answer) if then == Then::GoOn => Some(*answer),
        _ => None,
    };
    if then == Then::AskWhose {
        if let Ok((200, session)) = server.ask(Method::GET, SESSION, None).await {
            if let Some(other) = session["person"].as_str().filter(|who| *who != person) {
                return Sent { then: Next::OtherPerson(other.into()), taken };
            }
        }
        then = locked(log).wait();
    }
    let then = match then {
        Then::Wait(wait) => Next::Wait(wait),
        Then::Stop => Next::SignedOut,
        _ if locked(log).is_empty() => Next::Nothing,
        _ => Next::More,
    };
    Sent { then, taken }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::future::Future;

    use super::super::files::tests::Folder;
    use super::super::line::tests::{recorded_answer, recorded_session};
    use super::super::line::{Added, How, Media, Of, QueueType, Reason};
    use super::*;

    const MINUTE: i64 = 60_000;

    fn command(id: &str, at: i64, told: Told) -> Command {
        Command { id: id.into(), at, told, late: None }
    }

    fn skip(at: i64) -> Command {
        command(&format!("skip{at}"), at, Told::Next)
    }

    fn position(entry: &str, at: i64, listened: f64) -> Command {
        let told =
            Told::Position { item_id: entry.into(), ms: at as u64, listened, paused: false, back_to: None };
        command(&format!("position{at}"), at, told)
    }

    fn add(id: &str, entry: &str) -> Command {
        let media = Media { source: "jellyfin".into(), id: "a".into() };
        let refs = vec![Added { media, item_id: Some(entry.into()) }];
        command(id, 1, Told::Add { refs, how: How::Next, start: None, from: None, of: None, shuffle: None, listen: None })
    }

    fn many(from: i64, to: i64) -> Vec<Command> {
        (from..to).map(skip).collect()
    }

    fn holds(log: &Log) -> Vec<&str> {
        log.commands.iter().map(|c| c.id.as_str()).collect()
    }

    fn heard(log: &Log) -> Vec<f64> {
        let told = log.commands.iter().map(|c| &c.told);
        told.filter_map(|told| match told {
            Told::Position { listened, .. } => Some(*listened),
            _ => None,
        })
        .collect()
    }

    fn waits(seconds: u64) -> Then {
        Then::Wait(Duration::from_secs(seconds))
    }

    /// The server's answer to `batch`, all of it applied.
    fn taken(batch: &[Command]) -> Value {
        let results: Vec<Value> = batch.iter().map(|c| json!({ "id": c.id, "outcome": "applied" })).collect();
        json!({ "session": recorded_session(), "results": results })
    }

    // ── What is kept ────────────────────────────────────────────────────────

    #[test]
    fn commands_wait_in_order_with_the_id_and_time_they_were_made_with() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        assert!(log.is_empty());
        log.add([skip(1)]);
        log.add([skip(2), skip(3)]);
        assert_eq!(log.next_batch(), [skip(1), skip(2), skip(3)]);
        // Until the server has answered for them, they stay.
        assert_eq!(log.next_batch().len(), 3);
    }

    #[test]
    fn they_are_there_after_the_app_ended() {
        let folder = Folder::new();
        let cases = super::super::rules::tests::cases().cases;
        let all: Vec<Command> = cases.iter().map(|case| Command::deserialize(&case["command"]).unwrap()).collect();
        let mut log = Log::open(&folder.0, "kara");
        log.add(all);
        let mut again = Log::open(&folder.0, "kara");
        assert!(log.commands.len() > 50);
        assert_eq!(again.next_batch(), log.next_batch());
    }

    #[test]
    fn music_that_is_not_to_be_told_leaves_books_and_podcasts_waiting() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        let clear = |id: &str, queue| command(id, 1, Told::Clear { queue });
        let of = |id: &str, kind, how| {
            let of = Some(Of { kind, media: None, list: Some("x".into()), at: None, sort: None, seed: None, unplayed: None });
            command(id, 1, Told::Add { refs: vec![], how, start: None, from: None, of, shuffle: None, listen: None })
        };
        log.add([of("list", OfKind::List, How::End), of("show", OfKind::Show, How::End)]);
        log.add([add("add", "song"), position("song", 2, 9.0), position("book", 3, 9.0), skip(4)]);
        log.add([clear("spoken", QueueType::Spoken), clear("music", QueueType::Music)]);
        // Also what may have been sent, as the server may not have had it.
        log.next_batch();
        log.add([position("song", 5, 1.0)]);
        log.forget_music(|id| id == "book");
        assert_eq!(holds(&log), ["show", "position3", "spoken"]);
        assert_eq!(log.sent, 3);
        assert_eq!(Log::open(&folder.0, "kara").commands.len(), 3);
    }

    #[test]
    fn what_cannot_be_read_is_left_out_and_the_rest_kept() {
        let folder = Folder::new();
        let file = folder.0.join("auralis-commands-kara.json");
        std::fs::write(&file, json!({ "commands": [{ "type": "dance" }, skip(1)] }).to_string()).unwrap();
        assert_eq!(holds(&Log::open(&folder.0, "kara")), ["skip1"]);
        std::fs::write(&file, "not json").unwrap();
        assert!(Log::open(&folder.0, "kara").is_empty());
    }

    #[test]
    fn a_disk_that_refuses_them_loses_none_while_the_app_runs() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0.join("gone"), "kara");
        log.add([skip(1)]);
        log.add([skip(2)]);
        assert_eq!(holds(&log), ["skip1", "skip2"]);
    }

    #[test]
    fn what_one_person_did_stays_apart_from_what_another_did() {
        let folder = Folder::new();
        Log::open(&folder.0, "kara").add([skip(1)]);
        let mut otto = Log::open(&folder.0, "otto");
        assert!(otto.is_empty());
        otto.add([skip(2)]);
        assert_eq!(holds(&Log::open(&folder.0, "kara")), ["skip1"]);
        assert_eq!(Log::open(&folder.0, "otto").person(), "otto");
    }

    #[test]
    fn at_most_ten_thousand_wait_and_the_oldest_go_first() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add(many(0, 9_999));
        log.next_batch();
        log.add(many(9_999, 10_050));
        assert_eq!(log.commands.len(), 10_000);
        assert_eq!(log.commands[0], skip(50));
        assert_eq!(log.sent, 150);
    }

    #[test]
    fn positions_in_one_entry_are_one_with_the_listening_of_all() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add([position("a", 1, 15.0), position("a", 2, 15.0), position("a", 3, 4.5)]);
        assert_eq!(log.commands, [position("a", 3, 34.5)]);
        // Another entry, or anything told in between, keeps them apart.
        log.add([position("b", 4, 1.0), skip(5), position("b", 6, 2.0)]);
        assert_eq!(heard(&log), [34.5, 1.0, 2.0]);
        // So does a seek back over a chapter, which changes the queue.
        let mut back = position("b", 7, 3.0);
        if let Told::Position { back_to, .. } = &mut back.told {
            *back_to = Some("c".into());
        }
        log.add([back, position("b", 8, 4.0)]);
        assert_eq!(heard(&log), [34.5, 1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn nothing_is_joined_to_a_position_the_server_may_have() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add([position("a", 1, 15.0)]);
        let batch = log.next_batch();
        log.add([position("a", 2, 15.0), position("a", 3, 15.0)]);
        assert_eq!(heard(&log), [15.0, 30.0]);
        // It got no answer, and may have been applied all the same.
        log.settle(&batch, &Verdict::Away, 0);
        assert_eq!(heard(&log), [15.0, 30.0]);
        // Nor is it known after a restart which were sent.
        let mut log = Log::open(&folder.0, "kara");
        log.add([position("a", 4, 5.0)]);
        assert_eq!(heard(&log), [15.0, 30.0, 5.0]);
        let batch = log.next_batch();
        log.settle(&batch, &verdict(Ok((200, taken(&batch)))), 0);
        log.add([position("a", 5, 6.0), position("a", 6, 6.0)]);
        assert_eq!(heard(&log), [12.0]);
    }

    // ── What the server's answers mean ──────────────────────────────────────

    #[test]
    fn the_servers_own_refusals_are_told_from_anything_else() {
        let recorded: Value = serde_json::from_str(include_str!("fixtures/refusals.json")).unwrap();
        let read: Vec<Verdict> = (recorded.as_array().unwrap().iter())
            .map(|r| verdict(Ok((r["status"].as_u64().unwrap() as u16, r["body"].clone()))))
            .collect();
        assert_eq!(read, [Verdict::Conflict, Verdict::Conflict, Verdict::Refused, Verdict::SignedOut]);
        let own = |status| verdict(Ok((status, json!({ "error": "some_word" }))));
        assert_eq!(own(500), Verdict::Failing);
        for status in [403, 404, 408, 429, 502, 503] {
            assert_eq!(own(status), Verdict::Away, "{status}");
        }
        // A page something on the way answers with.
        for status in [200, 400, 401, 500, 502] {
            assert_eq!(verdict(Ok((status, Value::Null))), Verdict::Away, "{status}");
        }
        assert_eq!(verdict(Err("Could not reach Auralis".into())), Verdict::Away);
        assert!(matches!(verdict(Ok((200, recorded_answer()))), Verdict::Taken(_)));
    }

    #[test]
    fn only_what_the_server_answered_for_leaves() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add(many(0, 3));
        let batch = log.next_batch();
        log.add([skip(3)]);
        let answer = verdict(Ok((200, taken(&batch[..2]))));
        assert_eq!(log.settle(&batch, &answer, 0), Then::GoOn);
        assert_eq!(holds(&log), ["skip2", "skip3"]);
        assert_eq!(log.sent, 1);
        assert_eq!(holds(&Log::open(&folder.0, "kara")), ["skip2", "skip3"]);
        // An answer to something else settles nothing.
        assert_eq!(log.settle(&batch[2..], &answer, 0), waits(10));
        assert_eq!(log.commands.len(), 2);
    }

    #[test]
    fn a_server_that_takes_nothing_is_tried_less_and_less_often() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add([skip(1), skip(2)]);
        let batch = log.next_batch();
        let mut wait = || log.settle(&batch, &Verdict::Away, 0);
        assert_eq!([wait(), wait(), wait(), wait(), wait()], [waits(10), waits(20), waits(40), waits(60), waits(60)]);
        assert_eq!(log.commands.len(), 2);
        // Once it answers, the next wait is short again.
        log.settle(&batch, &verdict(Ok((200, taken(&batch[..1])))), 0);
        assert_eq!(log.settle(&batch[1..], &Verdict::Away, 0), waits(10));
    }

    #[test]
    fn signed_out_or_with_another_person_everything_stays() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add([skip(1)]);
        let batch = log.next_batch();
        assert_eq!(log.settle(&batch, &Verdict::SignedOut, 0), Then::Stop);
        assert_eq!(log.settle(&batch, &Verdict::Conflict, 0), Then::AskWhose);
        assert_eq!(holds(&log), ["skip1"]);
    }

    #[test]
    fn of_a_refused_batch_only_the_command_at_fault_goes() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add(many(0, 5));
        let mut took = vec![];
        while !log.is_empty() {
            let batch = log.next_batch();
            if batch.contains(&skip(2)) {
                assert_eq!(log.settle(&batch, &Verdict::Refused, 0), Then::GoOn);
            } else {
                took.push(batch.len());
                log.settle(&batch, &verdict(Ok((200, taken(&batch)))), 0);
            }
        }
        // The two before it alone, and the two after it together again.
        assert_eq!(took, [1, 1, 2]);
    }

    #[test]
    fn a_command_the_server_breaks_on_is_given_up_only_after_long() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add(many(0, 3));
        let batch = log.next_batch();
        assert_eq!(log.settle(&batch, &Verdict::Failing, 0), waits(10));
        assert_eq!(log.settle(&batch, &Verdict::Failing, MINUTE), Then::AskOthers);
        assert_eq!(log.others_answered(&batch, true), Then::GoOn);
        let alone = log.next_batch();
        assert_eq!(alone, [skip(0)]);
        // Three times and four, and a fifth too soon.
        for minutes in [2, 3, 4] {
            assert!(matches!(log.settle(&alone, &Verdict::Failing, minutes * MINUTE), Then::Wait(_)));
        }
        assert_eq!(log.settle(&alone, &Verdict::Failing, 10 * MINUTE), Then::AskOthers);
        assert_eq!(log.commands.len(), 3);
        assert_eq!(log.others_answered(&alone, true), Then::GoOn);
        assert_eq!(log.next_batch(), [skip(1), skip(2)]);
    }

    #[test]
    fn a_server_that_breaks_on_everything_loses_no_command() {
        let folder = Folder::new();
        let mut log = Log::open(&folder.0, "kara");
        log.add([skip(1)]);
        let batch = log.next_batch();
        for minutes in 0..60 {
            if log.settle(&batch, &Verdict::Failing, minutes * MINUTE) == Then::AskOthers {
                assert_eq!(log.others_answered(&batch, false), waits(60));
            }
        }
        assert_eq!(holds(&log), ["skip1"]);
    }

    // ── Sending ─────────────────────────────────────────────────────────────

    /// A server that takes commands, unless it was given something else to say.
    #[derive(Default)]
    struct Fake {
        says: Mutex<VecDeque<Result<(u16, Value), String>>>,
        asked: Mutex<Vec<(String, Option<Value>)>>,
        signed_out: bool,
    }

    impl Fake {
        fn saying(says: impl IntoIterator<Item = Result<(u16, Value), String>>) -> Fake {
            Fake { says: Mutex::new(says.into_iter().collect()), ..Fake::default() }
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().iter().map(|(what, _)| what.clone()).collect()
        }
    }

    impl Server for Fake {
        fn ask(
            &self,
            method: Method,
            path: &str,
            body: Option<Value>,
        ) -> impl Future<Output = Result<(u16, Value), String>> + Send {
            self.asked.lock().unwrap().push((format!("{method} {path}"), body.clone()));
            let next = self.says.lock().unwrap().pop_front();
            std::future::ready(next.unwrap_or_else(|| {
                let sent = Vec::<Command>::deserialize(&body.unwrap()["commands"]).unwrap();
                Ok((200, taken(&sent)))
            }))
        }

        fn token(&self) -> Option<String> {
            (!self.signed_out).then(|| "a token".into())
        }
    }

    fn refusal(status: u16, error: &str) -> Result<(u16, Value), String> {
        Ok((status, json!({ "error": error })))
    }

    #[tokio::test]
    async fn everything_is_sent_two_hundred_at_a_time_in_order() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        log.lock().unwrap().add(many(0, 450));
        let server = Fake::default();
        let mut then = vec![];
        for _ in 0..4 {
            then.push(send(&server, &log, || 7).await.then);
        }
        assert_eq!(then, [Next::More, Next::More, Next::Nothing, Next::Nothing]);
        let asked = server.asked.lock().unwrap();
        let bodies: Vec<&Value> = asked.iter().map(|(_, body)| body.as_ref().unwrap()).collect();
        let sizes: Vec<usize> = bodies.iter().map(|b| b["commands"].as_array().unwrap().len()).collect();
        assert_eq!(sizes, [200, 200, 50]);
        assert_eq!((&bodies[0]["person"], &bodies[0]["sentAt"]), (&json!("kara"), &json!(7)));
        assert_eq!(bodies[1]["commands"][0], json!({ "id": "skip200", "at": 200, "type": "next" }));
    }

    #[tokio::test]
    async fn what_was_taken_comes_back_with_the_session_after_it() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        let recorded = recorded_answer();
        let sent: Vec<Command> = (recorded["results"].as_array().unwrap().iter())
            .map(|r| command(r["id"].as_str().unwrap(), 1, Told::Next))
            .collect();
        log.lock().unwrap().add(sent);
        let done = send(&Fake::saying([Ok((200, recorded))]), &log, || 7).await;
        assert_eq!(done.then, Next::Nothing);
        let answer = done.taken.unwrap();
        assert_eq!(answer.session.unwrap().active, QueueType::Spoken);
        assert_eq!(answer.results[4].reason, Some(Reason::Superseded));
    }

    #[tokio::test]
    async fn how_a_list_was_shuffled_is_the_server_s_to_say_unless_it_played_without_it() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        let shuffle = |id: &str, order| command(id, 1_000, Told::Shuffle { on: true, order });
        let order = || Some(vec!["b".to_string(), "a".to_string()]);
        let of = Some(Of { kind: OfKind::Album, media: None, list: None, at: None, sort: None, seed: None, unplayed: None });
        let add = |shuffle| Told::Add { refs: vec![], how: How::Now, start: None, from: None, of: of.clone(), shuffle, listen: None };
        let made = [
            Command { late: Some(Late::Shuffled(true)), ..command("add", 1_000, add(None)) },
            Command { late: Some(Late::All), ..shuffle("order", order()) },
            shuffle("tap", order()),
        ];
        log.lock().unwrap().add(made.clone());
        let away = || Err("Could not reach Auralis".into());
        let server = Fake::saying([away(), away()]);
        for now in [2_999, 3_000] {
            assert!(matches!(send(&server, &log, || now).await.then, Next::Wait(_)));
        }
        let sent = |server: &Fake| -> Vec<Vec<Command>> {
            let asked = std::mem::take(&mut *server.asked.lock().unwrap());
            asked.into_iter().map(|(_, body)| Vec::deserialize(&body.unwrap()["commands"]).unwrap()).collect()
        };
        let online = [command("add", 1_000, add(None)), shuffle("tap", None)].to_vec();
        let late = [command("add", 1_000, add(Some(true))), shuffle("order", order()), shuffle("tap", order())].to_vec();
        assert_eq!(sent(&server), [online.clone(), late]);
        // Taken at once, none of it waits any longer.
        assert_eq!(send(&server, &log, || 1_500).await.then, Next::Nothing);
        assert_eq!((sent(&server), log.lock().unwrap().is_empty()), (vec![online], true));
        // One that is alone is told as it is.
        log.lock().unwrap().add([made[1].clone()]);
        assert_eq!(send(&server, &log, || 1_500).await.then, Next::Nothing);
        assert_eq!(sent(&server), [[shuffle("order", order())]]);
    }

    #[tokio::test]
    async fn an_order_that_music_went_on_by_is_told_however_soon() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        let shuffle = |id: &str, order| command(id, 1_000, Told::Shuffle { on: true, order });
        let order = || Some(vec!["b".to_string(), "a".to_string()]);
        let sent = |server: &Fake| -> Vec<Vec<Command>> {
            let asked = std::mem::take(&mut *server.asked.lock().unwrap());
            asked.into_iter().map(|(_, body)| Vec::deserialize(&body.unwrap()["commands"]).unwrap()).collect()
        };
        let server = Fake::default();
        log.lock().unwrap().add([shuffle("tap", order()), command("on", 1_100, Told::Next), shuffle("again", order())]);
        send(&server, &log, || 1_200).await;
        assert_eq!(sent(&server), [[shuffle("tap", order()), command("on", 1_100, Told::Next), shuffle("again", None)]]);
        // It goes on while the server is asked. It is told of the order then, as a new command.
        log.lock().unwrap().add([shuffle("late", order())]);
        let asked = Mutex::new(Some(command("next", 1_300, Told::Next)));
        let during = || {
            let next = asked.lock().unwrap().take();
            next.into_iter().for_each(|next| log.lock().unwrap().add([next]));
            1_200
        };
        assert_eq!(send(&server, &log, during).await.then, Next::More);
        send(&server, &log, || 1_400).await;
        let sent = sent(&server);
        assert_eq!(sent[0], [shuffle("late", None)]);
        assert_eq!((sent[1].len(), &sent[1][0].told), (2, &shuffle("late", order()).told));
        assert!(sent[1][0].id != "late" && sent[1][1].id == "next");
        // Nothing went on, nothing is told anew.
        log.lock().unwrap().add([shuffle("calm", order())]);
        assert_eq!(send(&server, &log, || 1_200).await.then, Next::Nothing);
    }

    #[tokio::test]
    async fn without_an_answer_it_waits_and_sends_the_same_again() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        log.lock().unwrap().add([skip(1)]);
        let server = Fake::saying([Err("Could not reach Auralis".into())]);
        let first = send(&server, &log, || 7).await;
        assert_eq!(first.then, Next::Wait(Duration::from_secs(10)));
        assert!(first.taken.is_none());
        assert_eq!(send(&server, &log, || 8).await.then, Next::Nothing);
        let asked = server.asked.lock().unwrap();
        assert_eq!(asked[0].1.as_ref().unwrap()["commands"], asked[1].1.as_ref().unwrap()["commands"]);
    }

    #[tokio::test]
    async fn another_persons_sign_in_leaves_the_log_alone_and_is_named() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        log.lock().unwrap().add([skip(1)]);
        let conflict = || refusal(409, "other_person");
        let server = Fake::saying([conflict(), Ok((200, recorded_session()))]);
        let person = recorded_session()["person"].as_str().unwrap().to_string();
        assert_eq!(send(&server, &log, || 7).await.then, Next::OtherPerson(person));
        assert_eq!(server.asked(), [format!("POST {COMMANDS}"), format!("GET {SESSION}")]);
        // Whose it is cannot be read: later, then.
        let server = Fake::saying([conflict(), Err("Could not reach Auralis".into())]);
        assert_eq!(send(&server, &log, || 7).await.then, Next::Wait(Duration::from_secs(10)));
        assert_eq!(holds(&log.lock().unwrap()), ["skip1"]);
    }

    #[tokio::test]
    async fn signed_out_nothing_is_sent() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        log.lock().unwrap().add([skip(1)]);
        let server = Fake { signed_out: true, ..Fake::default() };
        assert_eq!(send(&server, &log, || 7).await.then, Next::SignedOut);
        assert_eq!(server.asked(), [""; 0]);
        let server = Fake::saying([refusal(401, "unauthenticated")]);
        assert_eq!(send(&server, &log, || 7).await.then, Next::SignedOut);
        assert_eq!(holds(&log.lock().unwrap()), ["skip1"]);
    }

    #[tokio::test]
    async fn a_command_that_breaks_the_server_is_set_aside_once_the_server_answers_others() {
        let folder = Folder::new();
        let log = Mutex::new(Log::open(&folder.0, "kara"));
        log.lock().unwrap().add([skip(1)]);
        let broken = || refusal(500, "internal");
        let server = Fake::saying([broken(), broken(), broken(), broken(), broken(), Ok((200, json!({})))]);
        for minutes in [0, 1, 2, 4] {
            assert!(matches!(send(&server, &log, || minutes * MINUTE).await.then, Next::Wait(_)));
        }
        assert_eq!(send(&server, &log, || 11 * MINUTE).await.then, Next::Nothing);
        assert_eq!(server.asked().last().unwrap(), &format!("GET {SESSIONS}"));
        assert!(log.lock().unwrap().is_empty());
    }
}
