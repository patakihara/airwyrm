//! The session this device has on Auralis: what plays, what follows it, and what a player tells of it. The
//! server's queue engine decides all of it. The rules here say what one of the player's own commands will make
//! of the session, so that it plays on before the server has answered, or without it. The next answer then stands
//! in the place of what was worked out here. Each rule takes a session and gives a new one.
//!
//! They follow Auralis's `web/src/player/line.ts`, and its `server/src/queues/engine.ts` where the web is simpler.
//! Some of what the server knows, no session says: which entries a Back left waiting and that what it brought back
//! is no second play, what Repeat puts back of what played before it was turned on, and where a queue put aside
//! was. The answer sets that right.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How many queued entries `upcoming` lists. The picks come after them only when that is all.
const UPCOMING_SHOWN: usize = 20;
/// How many of the newest plays a session lists.
const PLAYED_SHOWN: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueType {
    Music,
    /// Books and podcasts.
    Spoken,
}

const QUEUES: [QueueType; 2] = [QueueType::Music, QueueType::Spoken];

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
}

/// Where the current item is, in milliseconds, and when it was there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub ms: u64,
    pub taken_at: i64,
}

/// What a queue plays from in Spotify's style, an album say, and what is left of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub from: Value,
    pub items: Vec<Item>,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub current: Option<Item>,
    pub position: Option<Position>,
    pub user: Vec<Item>,
    pub context: Option<Context>,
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
    /// The queue the controls drive. The other is paused.
    pub active: QueueType,
    /// The queue to go over to once the current item ends.
    pub switch_after_current: Option<QueueType>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub queues: Both<Queue>,
    /// What is current in each queue, ready to play. An older server leaves it out.
    #[serde(default)]
    pub currents: Both<Option<Entry>>,
    /// What plays next, in order: the first of what is queued, then Autoplay's picks once all of that is listed.
    pub upcoming: Vec<Entry>,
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
}

/// One change to the session, with an id of its own, so that one sent twice applies once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    /// When it happened, in milliseconds since 1970.
    pub at: i64,
    #[serde(flatten)]
    pub told: Told,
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
    pub fn id(&self) -> &str {
        &self.named.item_id
    }

    fn is_same(&self, other: &Item) -> bool {
        self.named.media == other.named.media && self.named.chapter == other.named.chapter
    }

    /// It on its own account, no longer there by Repeat alone.
    pub fn once(mut self) -> Item {
        self.named.again = None;
        self
    }

    /// It as Repeat puts it back at the queue's end.
    fn round_on(mut self) -> Item {
        self.named.again = Some(self.named.again.unwrap_or(0) + 1);
        self
    }

    fn played(self, queue: QueueType, seq: i64, played_at: i64, skipped: bool) -> Played {
        let Item { named: Named { media, chapter, .. }, title, sub, duration, youtube } = self;
        Played { seq, queue, media, chapter, played_at, skipped, title, sub, duration, youtube }
    }
}

impl Entry {
    pub fn id(&self) -> &str {
        self.item.id()
    }

    /// An entry that only the queue lists, which says nothing of how it plays.
    pub fn bare(item: Item, queue: QueueType) -> Entry {
        Entry { item, queue, art: None, autoplay: false, start_at: 0.0, end_at: None, tracks: None }
    }

    fn round_on(self) -> Entry {
        Entry { item: self.item.round_on(), start_at: 0.0, ..self }
    }
}

impl Queue {
    /// What it holds after its current item, in order.
    pub fn rest(&self) -> impl Iterator<Item = &Item> {
        self.user.iter().chain(self.context.iter().flat_map(|c| &c.items))
    }

    pub fn holds(&self, id: &str) -> bool {
        self.rest().any(|item| item.id() == id)
    }

    fn lists_mut(&mut self) -> impl Iterator<Item = &mut Vec<Item>> {
        [Some(&mut self.user), self.context.as_mut().map(|c| &mut c.items)].into_iter().flatten()
    }

    fn retain(&mut self, stays: impl Fn(&Item) -> bool) {
        self.lists_mut().for_each(|list| list.retain(&stays));
    }

    /// The list a queue ends in: what it plays from while that has entries left, else the person's own.
    fn tail(&mut self) -> &mut Vec<Item> {
        match &mut self.context {
            Some(context) if !context.items.is_empty() => &mut context.items,
            _ => &mut self.user,
        }
    }

    pub fn is_current(&self, id: &str) -> bool {
        self.current.as_ref().is_some_and(|item| item.id() == id)
    }

    fn set_current(&mut self, item: Option<Item>) {
        self.current = item;
        self.position = None;
    }
}

impl Session {
    /// The current item of the queue the controls drive.
    pub fn current(&self) -> Option<&Item> {
        self.queues.of(self.active).current.as_ref()
    }

    /// Whether what plays is music whose whole queue repeats.
    fn goes_round(&self) -> bool {
        self.repeat == Repeat::Queue && self.active == QueueType::Music
    }

    fn lists(&self, id: &str) -> bool {
        self.upcoming.iter().any(|entry| entry.id() == id)
    }

    /// Whether `upcoming` lists all the music that waits, so that what comes round follows its end.
    fn lists_all(&self) -> bool {
        self.queues.music.rest().all(|item| self.lists(item.id()))
    }

    /// All that plays after the current item, in order: `upcoming`, and what is queued further on than it lists.
    pub fn following(&self) -> Vec<Entry> {
        let follows = self.follows();
        let listed: HashSet<&str> = self.upcoming.iter().map(Entry::id).collect();
        let further = self.queues.of(follows).rest().filter(|item| !listed.contains(item.id()));
        let further = further.map(|item| Entry::bare(item.clone(), follows));
        self.upcoming.iter().cloned().chain(further).collect()
    }

    /// Whether the queue that plays on ends soon, and nothing of Autoplay's is listed after it.
    pub fn lacks_picks(&self) -> bool {
        let ends = self.queues.of(self.follows()).rest().count() <= UPCOMING_SHOWN;
        let goes_round = self.repeat == Repeat::Queue && self.follows() == QueueType::Music;
        self.current().is_some() && ends && !goes_round && !self.upcoming.iter().any(|entry| entry.autoplay)
    }

    /// Whether Repeat has put the same song back already, as when a Back plays it once more.
    fn is_back(&self, item: &Item) -> bool {
        self.queues.music.rest().any(|i| i.named.again.is_some() && i.is_same(item))
    }

    /// The queue that `upcoming` is of.
    fn follows(&self) -> QueueType {
        self.switch_after_current.unwrap_or(self.active)
    }

    /// The current item of `queue` as an entry, from where the person is in it.
    pub fn current_entry(&self, queue: QueueType) -> Option<Entry> {
        let Queue { current, position, .. } = self.queues.of(queue);
        let item = current.clone()?;
        let ready = self.currents.of(queue).clone().filter(|entry| entry.id() == item.id());
        let entry = match ready {
            Some(ready) => Entry { item, ..ready },
            None => Entry::bare(item, queue),
        };
        let start_at = position.map_or(entry.start_at, |p| p.ms as f64 / 1000.0);
        Some(Entry { start_at, ..entry })
    }

    /// Fills in `currents` for `queue`, whose current item was one of `was`'s entries.
    fn ready(&mut self, queue: QueueType, was: &Session) {
        let entry = self.queues.of(queue).current.clone().map(|item| {
            let next = was.upcoming.iter().find(|entry| entry.id() == item.id()).cloned();
            match next.or_else(|| was.current_entry(queue).filter(|entry| entry.id() == item.id())) {
                Some(entry) => Entry { item, autoplay: false, ..entry },
                None => Entry::bare(item, queue),
            }
        });
        *self.currents.of_mut(queue) = entry;
    }

    /// Puts `upcoming` in the order the queues now hold, as far as it is known how the entries play, then
    /// the picks of the queue that ends there.
    fn relist(&mut self) {
        let follows = self.follows();
        let queue = self.queues.of(follows);
        let paused = queue.current.iter().filter(|_| follows != self.active);
        let mut known: HashMap<String, Entry> = QUEUES
            .into_iter()
            .filter(|queue| *queue != self.active)
            .filter_map(|queue| self.currents.of(queue).as_ref().and(self.current_entry(queue)))
            .chain(self.upcoming.iter().cloned())
            .map(|entry| (entry.id().to_string(), entry))
            .collect();
        let line: Vec<Item> = paused.chain(queue.rest()).cloned().collect();
        let mut upcoming: Vec<Entry> = Vec::new();
        for item in line.iter() {
            let Some(entry) = known.remove(item.id()) else { break };
            upcoming.push(Entry { item: item.clone(), ..entry });
        }
        if upcoming.len() == line.len() {
            if self.goes_round() && follows == QueueType::Music {
                // A round ends with what plays.
                let now = self.current().filter(|now| !self.is_back(now));
                let entry = self.currents.music.clone().filter(|entry| now.is_some_and(|now| now.id() == entry.id()));
                upcoming.extend(entry.map(Entry::round_on));
            } else {
                upcoming.extend(self.upcoming.iter().filter(|e| e.autoplay && e.queue == follows).cloned());
            }
        }
        self.upcoming = upcoming;
    }

    /// Nothing is left to go over to in a queue that was emptied.
    fn stay_when_empty(&mut self) {
        let empty = |queue: &Queue| queue.current.is_none() && queue.rest().next().is_none();
        self.switch_after_current.take_if(|queue| empty(self.queues.of(*queue)));
    }

    /// The session gone on to `to`. The current item of `leaves` has played, and `passed` are skipped. While music's
    /// whole queue repeats, each joins its end again. `upcoming` stays as it was.
    fn gone_on(&self, leaves: QueueType, passed: Vec<(QueueType, Item)>, to: (QueueType, Item), now: i64) -> Session {
        let mut next = self.clone();
        let repeats = |queue| queue == QueueType::Music && self.repeat == Repeat::Queue;
        let (into, item) = to;
        let left = self.queues.of(leaves).current.clone();
        let whole = self.goes_round() && self.lists_all();
        let comes_back = |left: &Item| if whole { self.lists(left.id()) } else { !self.is_back(left) };

        let newest = QUEUES.iter().flat_map(|q| &self.queues.of(*q).played).map(|p| p.seq).max();
        let plays: Vec<Played> = (left.iter().map(|item| (leaves, item, false)))
            .chain(passed.iter().map(|(queue, item)| (*queue, item, true)))
            .zip(newest.map_or(0, |seq| seq + 1)..)
            .map(|((queue, item, skipped), seq)| item.clone().played(queue, seq, now, skipped))
            .collect();
        let again: Vec<Item> = (left.into_iter())
            .filter(|left| repeats(leaves) && left.id() != item.id() && comes_back(left))
            .chain(passed.iter().filter(|(queue, _)| repeats(*queue)).map(|(_, item)| item.clone()))
            .map(Item::round_on)
            .collect();
        let gone: HashSet<&str> = passed.iter().map(|(_, item)| item.id()).chain([item.id()]).collect();

        for queue in QUEUES {
            let q = next.queues.of_mut(queue);
            let into_context = q.context.as_ref().is_some_and(|c| !c.items.is_empty());
            q.retain(|item| !gone.contains(item.id()));
            if queue == QueueType::Music {
                match &mut q.context {
                    Some(context) if into_context => context.items.extend(again.iter().cloned()),
                    _ => q.user.extend(again.iter().cloned()),
                }
            }
            // One that was paused goes on from where it was.
            let resumes = queue != leaves && q.is_current(item.id());
            if queue == into && !resumes {
                q.set_current(Some(item.clone()));
            } else if queue != into && (queue == leaves || q.current.as_ref().is_some_and(|c| gone.contains(c.id()))) {
                q.set_current(None);
            }
            q.played.extend(plays.iter().cloned());
            q.played.drain(..q.played.len().saturating_sub(PLAYED_SHOWN));
        }
        if into != self.active {
            next.active = into;
            next.switch_after_current = None;
        }
        QUEUES.into_iter().for_each(|queue| next.ready(queue, self));
        next
    }
}

/// The session moved on to `upcoming[at]`. None when that lists no such entry.
pub fn moved_to(s: &Session, at: usize, now: i64) -> Option<Session> {
    let entry = s.upcoming.get(at)?.clone();
    let passed = s.upcoming[..at].iter().map(|e| (e.queue, e.item.clone())).collect();
    let mut next = s.gone_on(s.active, passed, (entry.queue, entry.item.clone()), now);
    let round = (s.upcoming[..at].iter())
        .chain([&entry])
        .filter(|e| e.queue == QueueType::Music && s.goes_round() && s.lists_all());
    next.upcoming = s.upcoming[at + 1..].iter().cloned().chain(round.cloned().map(Entry::round_on)).collect();
    Some(next)
}

/// The session gone to the entry `id`, wherever it is queued. The current item's own coming round is named by its
/// `again`, and without that nothing changes. None when the session has no such entry.
pub fn jumped(s: &Session, id: &str, again: Option<u32>, now: i64) -> Option<Session> {
    if let Some(current) = s.current().filter(|item| item.id() == id) {
        let later = again.unwrap_or(0) > current.named.again.unwrap_or(0);
        let at = s.upcoming.iter().position(|entry| later && entry.id() == id);
        return at.map_or_else(|| Some(s.clone()), |at| moved_to(s, at, now));
    }
    if let Some(at) = s.upcoming.iter().position(|entry| entry.id() == id) {
        return moved_to(s, at, now);
    }
    if let Some(queue) = QUEUES.into_iter().find(|queue| s.queues.of(*queue).is_current(id)) {
        return Some(switched(s, queue));
    }
    // Further on than `upcoming` lists, or in a queue that what plays does not lead to.
    let queue = QUEUES.into_iter().find(|queue| s.queues.of(*queue).holds(id))?;
    let leads_there = queue == s.follows();
    let q = s.queues.of(queue);
    let resumed = q.current.iter().filter(|_| leads_there && queue != s.active);
    let mut passed: Vec<(QueueType, Item)> = resumed.chain(q.rest()).map(|item| (queue, item.clone())).collect();
    let at = passed.iter().position(|(_, item)| item.id() == id)?;
    let to = passed.swap_remove(at);
    passed.truncate(at);
    let mut next = s.gone_on(if leads_there { s.active } else { queue }, passed, to, now);
    next.relist();
    Some(next)
}

/// The session gone back to `entry`, which played before and has a new id. What it leaves plays after it.
pub fn moved_back(s: &Session, entry: Entry) -> Session {
    let mut next = s.clone();
    let comes_back =
        s.goes_round() && entry.queue == QueueType::Music && s.lists_all() && !s.is_back(&entry.item);
    let left = s.current_entry(s.active).map(|left| Entry { item: left.item.once(), ..left });

    if entry.queue != s.active {
        // The one paused there waits.
        let queue = next.queues.of_mut(entry.queue);
        let paused = queue.current.take();
        queue.user.splice(0..0, paused);
        next.queues.of_mut(s.active).set_current(None);
        *next.currents.of_mut(s.active) = None;
        next.active = entry.queue;
    }
    next.queues.of_mut(s.active).user.splice(0..0, left.clone().map(|left| left.item));
    next.queues.of_mut(entry.queue).set_current(Some(entry.item.clone()));
    *next.currents.of_mut(entry.queue) = Some(entry.clone());

    let gone = left.as_ref().map(|left| left.id().to_string());
    next.upcoming.retain(|e| Some(e.id()) != gone.as_deref());
    next.upcoming.splice(0..0, left);
    next.upcoming.extend(Some(entry.round_on()).filter(|_| comes_back));
    next
}

/// The book gone back, by a seek, to `ms` in its chapter `to`, which has a new id. `gone_back_over` are the chapters
/// after it up to the one it leaves, in order: they play again. None for a place in the chapter that is current
/// already, which only takes the new id. A seek is no play, so history stays as it is.
// Books do not play from this queue yet.
#[allow(dead_code)]
pub fn chapter_back(s: &Session, to: Entry, gone_back_over: Vec<Entry>, ms: u64, at: i64) -> Session {
    let mut next = s.clone();
    let queue = next.queues.of_mut(to.queue);
    queue.user.splice(0..0, gone_back_over.iter().map(|entry| entry.item.clone()));
    queue.current = Some(to.item.clone());
    queue.position = Some(Position { ms, taken_at: at });
    next.upcoming.splice(0..0, gone_back_over);
    *next.currents.of_mut(to.queue) = Some(Entry { start_at: ms as f64 / 1000.0, ..to });
    next.relist();
    next
}

/// The session without the entries `ids`. A current item stays.
pub fn removed(s: &Session, ids: &[String]) -> Session {
    let gone: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut next = s.clone();
    for queue in QUEUES {
        next.queues.of_mut(queue).retain(|item| !gone.contains(item.id()));
    }
    next.stay_when_empty();
    next.relist();
    next
}

/// The session with nothing after `queue`'s current item.
pub fn cleared(s: &Session, queue: QueueType) -> Session {
    let mut next = s.clone();
    let q = next.queues.of_mut(queue);
    q.user.clear();
    q.context = None;
    next.stay_when_empty();
    next.relist();
    next
}

/// The entry `id` put right before `before` in its queue, or last with none. None when it cannot be.
pub fn moved(s: &Session, id: &str, before: Option<&str>) -> Option<Session> {
    let queue = QUEUES.into_iter().find(|queue| s.queues.of(*queue).holds(id))?;
    if before.is_some_and(|before| before == id || !s.queues.of(queue).holds(before)) {
        return None;
    }
    let mut next = s.clone();
    let q = next.queues.of_mut(queue);
    let item = q.rest().find(|item| item.id() == id)?.clone();
    q.retain(|other| other.id() != id);
    match before {
        None => q.tail().push(item),
        Some(before) => {
            let place = |list: &Vec<Item>| list.iter().position(|other| other.id() == before);
            let (list, at) = q.lists_mut().find_map(|list| place(list).map(|at| (list, at)))?;
            list.insert(at, item);
        }
    }
    next.relist();
    Some(next)
}

/// Music's shuffle turned on or off. Its two lists are each put in the order `order` has them. The player picks that
/// order: by chance, or, to turn it off, the one it was in before. What `order` leaves out comes last when it is
/// turned on, and when it is turned off stays where it was put.
pub fn shuffled(s: &Session, on: bool, order: &[String]) -> Session {
    let places: HashMap<&str, usize> = order.iter().enumerate().map(|(at, id)| (id.as_str(), at)).collect();
    let mut next = s.clone();
    next.shuffle = on;
    for list in next.queues.music.lists_mut() {
        let place = |item: &Item| places.get(item.id()).copied();
        if on {
            list.sort_by_key(|item| place(item).unwrap_or(order.len()));
            continue;
        }
        let slots: Vec<usize> = (0..list.len()).filter(|at| place(&list[*at]).is_some()).collect();
        let mut back: Vec<Item> = slots.iter().map(|at| list[*at].clone()).collect();
        back.sort_by_key(place);
        for (at, item) in slots.into_iter().zip(back) {
            list[at] = item;
        }
    }
    next.relist();
    next
}

/// Music's repeat set. A queue that goes round ends with what plays and has no picks. One that stops going round
/// loses what waits there only by it.
pub fn repeated(s: &Session, mode: Repeat) -> Session {
    let mut next = s.clone();
    next.repeat = mode;
    if s.repeat == Repeat::Queue && mode != Repeat::Queue {
        next.queues.music.retain(|item| item.named.again.is_none());
        next.queues.music.current = next.queues.music.current.map(Item::once);
        next.currents.music = next.currents.music.map(|entry| Entry { item: entry.item.once(), ..entry });
        next.upcoming.retain(|entry| entry.item.named.again.is_none());
    }
    if mode == Repeat::Queue && s.repeat != Repeat::Queue {
        next.upcoming.retain(|entry| !entry.autoplay || entry.queue != QueueType::Music);
        if s.active == QueueType::Music && s.lists_all() {
            next.upcoming.extend(s.current_entry(QueueType::Music).map(Entry::round_on));
        }
    }
    next
}

/// `entries`, all of one queue, played now from the first. The rest follow it, ahead of what is queued there. That
/// queue's current item has played, the other's is paused. A list put in the place of another is `cleared` first.
pub fn added_now(s: &Session, entries: Vec<Entry>, now: i64) -> Session {
    let Some((first, rest)) = entries.split_first() else { return s.clone() };
    let kind = first.queue;
    let mut next = s.gone_on(kind, vec![], (kind, first.item.clone()), now);
    next.queues.of_mut(kind).user.splice(0..0, rest.iter().map(|entry| entry.item.clone()));
    *next.currents.of_mut(kind) = Some(first.clone());
    // The picks followed what was there before.
    next.upcoming.retain(|entry| !entry.autoplay);
    next.upcoming.splice(0..0, rest.iter().cloned());
    next.relist();
    next
}

/// `entries`, all of one queue, put right after what plays, as Play Next puts them. When theirs is the paused queue,
/// it is gone over to once the current item ends, and the one paused there waits after them.
pub fn added_next(s: &Session, entries: Vec<Entry>) -> Session {
    let Some(kind) = entries.first().map(|entry| entry.queue) else { return s.clone() };
    let mut next = s.clone();
    let mut items: Vec<Item> = entries.iter().map(|entry| entry.item.clone()).collect();
    next.upcoming.splice(0..0, entries);
    let queue = next.queues.of_mut(kind);
    if kind != s.active {
        items.extend(queue.current.clone());
        queue.set_current(None);
        *next.currents.of_mut(kind) = None;
        next.upcoming.extend(s.current_entry(kind).filter(|_| s.currents.of(kind).is_some()));
        next.switch_after_current = Some(kind);
    }
    next.queues.of_mut(kind).user.splice(0..0, items);
    next.relist();
    next
}

/// `entries`, all of one queue, put at the end of the person's own list there. What the queue plays from, in
/// Spotify's style, still follows them. While music is shuffled the server mixes several songs among themselves, so
/// the player then tells it, and `shuffled`, an order of its own.
pub fn added_last(s: &Session, entries: Vec<Entry>) -> Session {
    let mut next = s.clone();
    for entry in &entries {
        next.queues.of_mut(entry.queue).user.push(entry.item.clone());
    }
    next.upcoming.splice(0..0, entries);
    next.relist();
    next
}

/// The controls drive `queue` from now on. The other is paused and keeps its current item. A queue without one starts
/// on its next, and with nothing left on a pick that only the server can make.
pub fn switched(s: &Session, queue: QueueType) -> Session {
    if queue == s.active {
        return s.clone();
    }
    let mut next = s.clone();
    next.active = queue;
    next.switch_after_current = None;
    let q = next.queues.of_mut(queue);
    if q.current.is_none() {
        let first = q.lists_mut().find(|list| !list.is_empty()).map(|list| list.remove(0));
        q.set_current(first);
        next.ready(queue, s);
    }
    next.relist();
    next
}

/// The session with each entry `ids` names under the id it has there, as the server gave it.
pub fn renamed(s: &Session, ids: &HashMap<String, String>) -> Session {
    let own = |named: &mut Named| {
        if let Some(id) = ids.get(&named.item_id) {
            named.item_id = id.clone();
        }
    };
    let mut next = s.clone();
    for queue in QUEUES {
        let q = next.queues.of_mut(queue);
        q.lists_mut().flatten().for_each(|item| own(&mut item.named));
        q.current.iter_mut().for_each(|item| own(&mut item.named));
        next.currents.of_mut(queue).iter_mut().for_each(|entry| own(&mut entry.item.named));
    }
    next.upcoming.iter_mut().for_each(|entry| own(&mut entry.item.named));
    next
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
            item: Item {
                named: Named {
                    item_id: title.into(),
                    media: Media { source: "jellyfin".into(), id: id.clone() },
                    chapter: None,
                    again: None,
                },
                title: title.into(),
                sub: None,
                duration: Some(60.0),
                youtube: None,
            },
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
        }
    }

    pub(crate) fn spoken(title: &str) -> Entry {
        Entry { queue: QueueType::Spoken, ..song(title) }
    }

    fn chapter(id: &str, chapter: u32) -> Entry {
        let mut entry = Entry { start_at: f64::from(chapter) * 60.0, ..spoken(id) };
        entry.item.named.media.id = "book".into();
        entry.item.named.chapter = Some(chapter);
        entry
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
            played: vec![],
        }
    }

    /// Music plays `current`, or nothing does.
    pub(crate) fn session_of(current: Option<Entry>, user: Vec<Entry>, upcoming: Vec<Entry>) -> Session {
        Session {
            person: "kara".into(),
            rev: 1,
            active: QueueType::Music,
            switch_after_current: None,
            shuffle: false,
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

    /// Music plays a, then b, c and d queued, then a pick.
    fn playing() -> Session {
        let queued = ["b", "c", "d"].map(song).to_vec();
        session_of(Some(song("a")), queued.clone(), [queued, vec![pick("p")]].concat())
    }

    /// Each entry's id, with the round it is in.
    fn round((id, again): (&str, Option<u32>)) -> String {
        format!("{id}{}", again.map(|n| n.to_string()).unwrap_or_default())
    }

    fn next(s: &Session) -> Vec<String> {
        s.upcoming.iter().map(|e| round((e.id(), e.item.named.again))).collect()
    }

    fn queued(s: &Session, queue: QueueType) -> Vec<String> {
        s.queues.of(queue).rest().map(|i| round((i.id(), i.named.again))).collect()
    }

    fn music(s: &Session) -> Vec<String> {
        queued(s, QueueType::Music)
    }

    fn now(s: &Session) -> &str {
        s.current().map_or("nothing", Item::id)
    }

    fn played(s: &Session) -> Vec<(&str, i64, bool)> {
        s.queues.music.played.iter().map(|p| (p.title.as_str(), p.seq, p.skipped)).collect()
    }

    fn twice(s: &Session) -> Session {
        moved_to(&moved_to(s, 0, 5).unwrap(), 0, 6).unwrap()
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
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
                (Outcome::Repeated, None, 2),
                (Outcome::Repeated, None, 1),
                (Outcome::Dropped, Some(Reason::Gone), 0),
                (Outcome::Applied, Some(Reason::Superseded), 0),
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

    // ── The rules, as the web's player has them ─────────────────────────────

    #[test]
    fn it_moves_on_to_the_next_entry_and_what_it_left_has_played() {
        let s = moved_to(&playing(), 0, 5).unwrap();
        assert_eq!(now(&s), "b");
        assert_eq!(music(&s), ["c", "d"]);
        assert_eq!(next(&s), ["c", "d", "p"]);
        assert_eq!(played(&s), [("a", 0, false)]);
        assert_eq!(s.queues.music.played[0].played_at, 5);
        assert_eq!(s.currents.music, Some(song("b")));
    }

    #[test]
    fn a_jump_past_entries_lists_each_as_skipped() {
        let s = moved_to(&moved_to(&playing(), 0, 5).unwrap(), 1, 6).unwrap();
        assert_eq!(now(&s), "d");
        assert_eq!(played(&s), [("a", 0, false), ("b", 1, false), ("c", 2, true)]);
        assert_eq!(moved_to(&s, 9, 7), None);
    }

    #[test]
    fn a_pick_plays_as_the_current_item_of_its_queue() {
        let s = moved_to(&playing(), 3, 5).unwrap();
        assert_eq!(now(&s), "p");
        assert!(!s.currents.music.as_ref().unwrap().autoplay);
        assert_eq!(music(&s), [""; 0]);
        assert_eq!(next(&s), [""; 0]);
    }

    #[test]
    fn a_queue_that_repeats_goes_round() {
        let s = moved_to(&repeated(&playing(), Repeat::Queue), 1, 5).unwrap();
        assert_eq!(now(&s), "c");
        assert_eq!(next(&s), ["d", "a1", "b1", "c1"]);
        assert_eq!(music(&s), ["d", "a1", "b1"]);
    }

    #[test]
    fn it_moves_over_to_the_other_queue_when_that_plays_next() {
        let mut s = with_spoken(session_of(Some(song("a")), vec![song("b")], vec![spoken("x")]), Some(spoken("x")), vec![]);
        s.switch_after_current = Some(QueueType::Spoken);
        s.queues.spoken.position = Some(Position { ms: 9000, taken_at: 1 });
        let s = moved_to(&s, 0, 5).unwrap();
        assert_eq!((s.active, s.switch_after_current), (QueueType::Spoken, None));
        assert_eq!(now(&s), "x");
        // It was paused there, and goes on from there.
        assert_eq!(s.queues.spoken.position.unwrap().ms, 9000);
        assert_eq!((s.queues.music.current.as_ref(), s.currents.music.as_ref()), (None, None));
        assert_eq!(music(&s), ["b"]);
    }

    #[test]
    fn it_goes_back_to_what_played_before_and_what_it_leaves_is_next() {
        let mut s = moved_to(&playing(), 0, 5).unwrap();
        s.queues.music.position = Some(Position { ms: 30_000, taken_at: 6 });
        let s = moved_back(&s, song("a"));
        assert_eq!(now(&s), "a");
        assert_eq!(next(&s), ["b", "c", "d", "p"]);
        assert_eq!(music(&s), ["b", "c", "d"]);
        // From where it was left.
        assert_eq!(s.upcoming[0].start_at, 30.0);
        assert_eq!(s.queues.music.position, None);
        assert_eq!(played(&s), [("a", 0, false)]);
    }

    #[test]
    fn going_back_into_the_paused_queue_keeps_what_was_paused_there() {
        let s = with_spoken(session_of(Some(song("a")), vec![song("b")], vec![song("b")]), Some(spoken("x")), vec![]);
        let s = moved_back(&s, spoken("w"));
        assert_eq!((s.active, now(&s)), (QueueType::Spoken, "w"));
        assert_eq!(queued(&s, QueueType::Spoken), ["x"]);
        assert_eq!(music(&s), ["a", "b"]);
        assert_eq!(next(&s), ["a", "b"]);
        assert_eq!(s.currents.music, None);
    }

    #[test]
    fn removed_entries_leave_the_queue_and_what_plays_next() {
        let s = removed(&playing(), &ids(&["c", "a"]));
        assert_eq!(music(&s), ["b", "d"]);
        assert_eq!(next(&s), ["b", "d", "p"]);
        assert_eq!(now(&s), "a");
    }

    #[test]
    fn a_cleared_queue_plays_on_with_the_picks() {
        let s = cleared(&playing(), QueueType::Music);
        assert_eq!(music(&s), [""; 0]);
        assert_eq!(next(&s), ["p"]);
        assert_eq!(now(&s), "a");
    }

    #[test]
    fn an_emptied_queue_is_not_gone_over_to() {
        let s = added_next(&playing(), vec![spoken("x")]);
        assert_eq!(s.switch_after_current, Some(QueueType::Spoken));
        assert_eq!(removed(&s, &ids(&["x"])).switch_after_current, None);
        assert_eq!(cleared(&s, QueueType::Spoken).switch_after_current, None);
        assert_eq!(cleared(&s, QueueType::Music).switch_after_current, Some(QueueType::Spoken));
    }

    #[test]
    fn an_entry_moves_before_another_or_to_the_end() {
        assert_eq!(next(&moved(&playing(), "d", Some("b")).unwrap()), ["d", "b", "c", "p"]);
        assert_eq!(next(&moved(&playing(), "b", None).unwrap()), ["c", "d", "b", "p"]);
    }

    #[test]
    fn an_entry_cannot_move_before_itself_or_what_is_not_in_its_queue() {
        assert_eq!(moved(&playing(), "b", Some("b")), None);
        assert_eq!(moved(&playing(), "b", Some("x")), None);
        assert_eq!(moved(&playing(), "a", Some("b")), None);
    }

    #[test]
    fn shuffled_it_has_the_order_given_and_the_picks_still_follow() {
        let s = shuffled(&playing(), true, &ids(&["d", "b"]));
        assert!(s.shuffle);
        assert_eq!(next(&s), ["d", "b", "c", "p"]);
    }

    #[test]
    fn only_entries_known_to_play_are_listed_as_next() {
        let mut s = playing();
        s.upcoming.truncate(2);
        let s = moved(&s, "d", Some("c")).unwrap();
        assert_eq!(music(&s), ["b", "d", "c"]);
        assert_eq!(next(&s), ["b"]);
    }

    #[test]
    fn repeating_the_queue_is_one_round_that_ends_in_what_plays_without_picks() {
        let s = repeated(&playing(), Repeat::Queue);
        assert_eq!(next(&s), ["b", "c", "d", "a1"]);
        assert_eq!(repeated(&s, Repeat::Queue), s);
        assert_eq!(next(&removed(&s, &ids(&["c"]))), ["b", "d", "a1"]);
        assert_eq!(next(&repeated(&s, Repeat::One)), ["b", "c", "d"]);
        // One song that repeats is the player's own to do.
        assert_eq!(next(&repeated(&playing(), Repeat::One)), next(&playing()));
    }

    #[test]
    fn each_round_an_entry_comes_back_is_counted() {
        let s = twice(&repeated(&playing(), Repeat::Queue));
        assert_eq!(next(&s), ["d", "a1", "b1", "c1"]);
        assert_eq!(music(&s), ["d", "a1", "b1"]);
        let later = twice(&s);
        assert_eq!((now(&later), later.current().unwrap().named.again), ("a", Some(1)));
        assert_eq!(next(&later), ["b1", "c1", "d1", "a2"]);
        assert_eq!(played(&later).iter().map(|p| p.0).collect::<String>(), "abcd");
    }

    #[test]
    fn a_lone_song_plays_round_after_round() {
        let s = twice(&repeated(&session_of(Some(song("a")), vec![], vec![]), Repeat::Queue));
        assert_eq!((now(&s), s.current().unwrap().named.again), ("a", Some(2)));
        assert_eq!(next(&s), ["a3"]);
        assert_eq!(music(&s), [""; 0]);
        assert_eq!(s.queues.music.played.len(), 2);
    }

    #[test]
    fn what_waits_only_by_repeat_goes_once_it_is_off() {
        let s = twice(&twice(&repeated(&playing(), Repeat::Queue)));
        let off = repeated(&moved_to(&s, 0, 9).unwrap(), Repeat::Off);
        assert_eq!(music(&off), [""; 0]);
        assert_eq!(next(&off), [""; 0]);
        assert_eq!((now(&off), off.current().unwrap().named.again), ("b", None));
        assert_eq!(off.currents.music.unwrap().item.named.again, None);
        assert_eq!(music(&repeated(&twice(&repeated(&playing(), Repeat::Queue)), Repeat::Off)), ["d"]);
    }

    #[test]
    fn going_back_in_a_round_does_not_queue_the_song_twice() {
        let mut again = song("a");
        again.item.named.item_id = "a'".into();
        let s = moved_back(&moved_to(&repeated(&playing(), Repeat::Queue), 0, 5).unwrap(), again);
        assert_eq!(next(&s), ["b", "c", "d", "a1"]);
        assert_eq!(music(&s), ["b", "c", "d", "a1"]);
        assert_eq!(music(&moved_to(&s, 0, 6).unwrap()), ["c", "d", "a1"]);
    }

    #[test]
    fn what_is_added_now_plays_at_once_and_its_rest_goes_ahead_of_the_queue() {
        let s = added_now(&playing(), ["x", "y", "z"].map(song).to_vec(), 5);
        assert_eq!(now(&s), "x");
        assert_eq!(music(&s), ["y", "z", "b", "c", "d"]);
        // The picks were for the end of another queue.
        assert_eq!(next(&s), ["y", "z", "b", "c", "d"]);
        assert_eq!(played(&s), [("a", 0, false)]);
        assert_eq!(s.currents.music, Some(song("x")));
        assert_eq!(added_now(&playing(), vec![], 5), playing());
    }

    #[test]
    fn a_list_takes_the_place_of_the_queue_when_that_is_cleared_first() {
        let s = added_now(&cleared(&playing(), QueueType::Music), ["x", "y"].map(song).to_vec(), 5);
        assert_eq!((now(&s), music(&s), next(&s)), ("x", ids(&["y"]), ids(&["y"])));
    }

    #[test]
    fn music_added_now_pauses_the_book_and_ends_the_song_paused_before() {
        let book = with_spoken(playing(), Some(chapter("one", 1)), vec![chapter("two", 2)]);
        let s = added_now(&switched(&book, QueueType::Spoken), ["x", "y"].map(song).to_vec(), 5);
        assert_eq!((s.active, now(&s)), (QueueType::Music, "x"));
        assert_eq!(s.queues.spoken.current, Some(chapter("one", 1).item));
        assert_eq!(queued(&s, QueueType::Spoken), ["two"]);
        assert_eq!(music(&s), ["y", "b", "c", "d"]);
        assert_eq!(played(&s), [("a", 0, false)]);
    }

    #[test]
    fn what_is_added_now_in_a_round_goes_ahead_of_the_song_it_ends() {
        let s = added_now(&repeated(&playing(), Repeat::Queue), ["x", "y"].map(song).to_vec(), 5);
        assert_eq!(music(&s), ["y", "b", "c", "d", "a1"]);
        assert_eq!(next(&s), ["y", "b", "c", "d", "a1", "x1"]);
    }

    #[test]
    fn what_follows_goes_on_past_what_is_listed() {
        let mut s = playing();
        s.upcoming.truncate(1);
        let following = s.following();
        assert_eq!(following.iter().map(Entry::id).collect::<Vec<_>>(), ["b", "c", "d"]);
        assert!(following[0].tracks.is_some() && following[1].tracks.is_none());
        let s = playing();
        assert_eq!(s.following(), s.upcoming);
    }

    #[test]
    fn picks_are_lacking_only_from_a_queue_that_ends() {
        assert!(!playing().lacks_picks());
        let mut s = playing();
        s.upcoming.pop();
        assert!(s.lacks_picks());
        assert!(!repeated(&s, Repeat::Queue).lacks_picks());
        assert!(!session_of(None, vec![], vec![]).lacks_picks());
        // With more queued than the server lists, it lists no picks.
        let many = vec![song("b"); 21];
        assert!(!session_of(Some(song("a")), many.clone(), many).lacks_picks());
    }

    #[test]
    fn what_is_added_next_plays_right_after_what_plays() {
        let s = added_next(&playing(), vec![song("x"), song("y")]);
        assert_eq!(music(&s), ["x", "y", "b", "c", "d"]);
        assert_eq!(next(&s), ["x", "y", "b", "c", "d", "p"]);
        assert_eq!(added_next(&s, vec![]), s);
    }

    #[test]
    fn what_is_added_next_in_the_paused_queue_is_gone_over_to() {
        let s = added_next(&with_spoken(playing(), Some(spoken("w")), vec![spoken("v")]), vec![spoken("x")]);
        assert_eq!(s.switch_after_current, Some(QueueType::Spoken));
        assert_eq!((s.queues.spoken.current.as_ref(), s.currents.spoken.as_ref()), (None, None));
        assert_eq!(queued(&s, QueueType::Spoken), ["x", "w", "v"]);
        // What was paused there is known to play. What waits after it is not, nor are music's picks next.
        assert_eq!(next(&s), ["x", "w"]);
    }

    #[test]
    fn what_is_added_at_the_end_goes_ahead_of_what_the_queue_plays_from() {
        assert_eq!(next(&added_last(&playing(), vec![song("x"), song("y")])), ["b", "c", "d", "x", "y", "p"]);
        let mut s = playing();
        let items = s.queues.music.user.split_off(1);
        s.queues.music.context = Some(Context { from: Value::Null, items });
        assert_eq!(next(&added_last(&s, vec![song("x")])), ["b", "x", "c", "d", "p"]);
        assert_eq!(next(&added_next(&s, vec![song("x")])), ["x", "b", "c", "d", "p"]);
        // Added where nothing leads, it changes nothing of what plays next.
        assert_eq!(next(&added_last(&playing(), vec![spoken("x")])), next(&playing()));
    }

    #[test]
    fn a_switch_pauses_one_queue_and_goes_on_in_the_other() {
        let s = switched(&with_spoken(playing(), Some(spoken("w")), vec![]), QueueType::Spoken);
        assert_eq!((s.active, now(&s)), (QueueType::Spoken, "w"));
        assert_eq!(s.queues.music.current.as_ref().unwrap().id(), "a");
        assert_eq!(next(&s), [""; 0]);
        assert_eq!(played(&s), []);
        let back = switched(&s, QueueType::Music);
        assert_eq!((now(&back), back.currents.music.clone()), ("a", Some(song("a"))));
        // With nothing current there, its next one starts.
        let s = switched(&with_spoken(playing(), None, vec![spoken("w"), spoken("v")]), QueueType::Spoken);
        assert_eq!((now(&s), queued(&s, QueueType::Spoken)), ("w", ids(&["v"])));
        assert_eq!(switched(&playing(), QueueType::Music), playing());
        assert_eq!(now(&switched(&playing(), QueueType::Spoken)), "nothing");
    }

    #[test]
    fn a_jump_reaches_an_entry_further_on_than_is_listed() {
        let mut s = playing();
        s.upcoming.truncate(1);
        let s = jumped(&s, "d", None, 5).unwrap();
        assert_eq!(now(&s), "d");
        assert_eq!(played(&s), [("a", 0, false), ("b", 1, true), ("c", 2, true)]);
        assert_eq!((music(&s), next(&s)), (vec![], vec![]));
        assert_eq!(jumped(&playing(), "x", None, 5), None);
    }

    #[test]
    fn a_jump_into_the_paused_queue_leaves_what_plays_paused() {
        let s = with_spoken(playing(), Some(spoken("w")), vec![spoken("v"), spoken("x")]);
        let there = jumped(&s, "x", None, 5).unwrap();
        assert_eq!((there.active, now(&there)), (QueueType::Spoken, "x"));
        assert_eq!(played(&there), [("w", 0, false), ("v", 1, true)]);
        assert_eq!(there.currents.music, Some(song("a")));
        assert_eq!(music(&there), ["b", "c", "d"]);
        assert_eq!(jumped(&s, "w", None, 5).unwrap(), switched(&s, QueueType::Spoken));
    }

    #[test]
    fn a_jump_to_what_plays_changes_nothing_unless_its_next_round_is_meant() {
        assert_eq!(jumped(&playing(), "a", None, 5).unwrap(), playing());
        let s = repeated(&playing(), Repeat::Queue);
        assert_eq!(jumped(&s, "a", None, 5).unwrap(), s);
        let round = jumped(&s, "a", Some(1), 5).unwrap();
        assert_eq!(round.current().unwrap().named.again, Some(1));
        assert_eq!(next(&round), ["b1", "c1", "d1", "a2"]);
    }

    #[test]
    fn a_seek_back_over_chapters_queues_them_again_and_is_no_play() {
        let mut s = with_spoken(session_of(None, vec![], vec![chapter("4", 4)]), Some(chapter("3", 3)), vec![chapter("4", 4)]);
        s.active = QueueType::Spoken;
        let back = chapter_back(&s, chapter("1'", 1), vec![chapter("2'", 2), chapter("3", 3)], 65_000, 7);
        assert_eq!(now(&back), "1'");
        assert_eq!(queued(&back, QueueType::Spoken), ["2'", "3", "4"]);
        assert_eq!(next(&back), ["2'", "3", "4"]);
        assert_eq!(back.queues.spoken.position, Some(Position { ms: 65_000, taken_at: 7 }));
        assert_eq!(back.currents.spoken.as_ref().unwrap().start_at, 65.0);
        assert_eq!(played(&back), []);
        // An episode put next plays after them.
        let s = added_next(&s, vec![spoken("x")]);
        let back = chapter_back(&s, chapter("2'", 2), vec![chapter("3", 3)], 125_000, 7);
        assert_eq!(next(&back), ["3", "x", "4"]);
        // Within the chapter only the id is new.
        let same = chapter_back(&s, chapter("3'", 3), vec![], 185_000, 7);
        assert_eq!((now(&same), next(&same)), ("3'", ids(&["x", "4"])));
    }

    #[test]
    fn entries_take_the_ids_the_server_gave_them() {
        let given = HashMap::from([("b".into(), "new-b".into()), ("a".into(), "new-a".into())]);
        let s = renamed(&playing(), &given);
        assert_eq!(now(&s), "new-a");
        assert_eq!(s.currents.music.as_ref().unwrap().id(), "new-a");
        assert_eq!(music(&s)[0], "new-b");
        assert_eq!(next(&s)[0], "new-b");
    }

    // ── The rules, beside what the server really did ────────────────────────

    /// `fixtures/story.json` is an hour of use recorded from Auralis's test server: each command sent, and how the
    /// session then was, in both queue styles.
    struct Story {
        entries: HashMap<String, Value>,
    }

    impl Story {
        fn entry(&self, id: &str, again: &Value, start_at: f64) -> Entry {
            let mut entry = self.entries[id].clone();
            if again.as_u64() != Some(0) {
                entry["again"] = again.clone();
            }
            entry["autoplay"] = json!(false);
            entry["startAt"] = json!(start_at);
            serde_json::from_value(entry).unwrap()
        }

        fn items(&self, list: &Value) -> Vec<Item> {
            let list = list.as_array().into_iter().flatten();
            list.map(|e| self.entry(e[0].as_str().unwrap(), &e[1], 0.0).item).collect()
        }

        fn session(&self, then: &Value) -> Session {
            let played = then["played"].as_array().unwrap().iter().enumerate();
            let played: Vec<Value> = played
                .map(|(seq, p)| {
                    json!({
                        "seq": seq, "queue": p[0], "ref": p[1], "chapter": p[2], "skipped": p[3],
                        "playedAt": 0, "title": "", "sub": null, "duration": null,
                    })
                })
                .collect();
            let current = |queue: &str| {
                let q = &then[queue];
                let at = q["at"].as_f64().unwrap_or(0.0) / 1000.0;
                q["current"].as_array().map(|e| self.entry(e[0].as_str().unwrap(), &e[1], at))
            };
            let queue = |queue: &str| {
                let q = &then[queue];
                json!({
                    "current": current(queue).map(|e| e.item),
                    "position": q["at"].as_u64().map(|ms| json!({ "ms": ms, "takenAt": 0 })),
                    "user": self.items(&q["user"]),
                    "context": q["context"].is_array().then(|| json!({ "from": {}, "items": self.items(&q["context"]) })),
                    "played": played,
                })
            };
            let upcoming = then["upcoming"].as_array().unwrap().iter();
            let upcoming: Vec<Entry> =
                upcoming.map(|e| self.entry(e[0].as_str().unwrap(), &e[1], e[2].as_f64().unwrap())).collect();
            serde_json::from_value(json!({
                "person": "kara", "rev": 1, "active": then["active"], "shuffle": then["shuffle"],
                "switchAfterCurrent": then["switchAfterCurrent"], "repeat": then["repeat"],
                "queues": { "music": queue("music"), "spoken": queue("spoken") },
                "currents": { "music": current("music"), "spoken": current("spoken") },
                "upcoming": upcoming,
            }))
            .unwrap()
        }

        /// `s` as the player has it once it did what `command` tells. `then` gives only the entries that are new.
        fn after(&self, s: &Session, command: &Command, then: &Session) -> Session {
            let given = |id: &str| {
                let all = then.currents.music.iter().chain(&then.currents.spoken).chain(&then.upcoming);
                let known = all.into_iter().find(|entry| entry.id() == id).cloned();
                Entry { start_at: 0.0, ..known.unwrap_or_else(|| self.entry(id, &json!(0), 0.0)) }
            };
            match &command.told {
                Told::Add { refs, how, .. } => {
                    let new = refs.iter().map(|add| given(add.item_id.as_ref().unwrap())).collect();
                    if *how == How::Next { added_next(s, new) } else { added_last(s, new) }
                }
                Told::Back => s.clone(),
                Told::Started(named) if !s.queues.of(s.active).holds(&named.item_id) && !s.lists(&named.item_id) => {
                    moved_back(s, given(&named.item_id))
                }
                Told::Started(named) => jumped(s, &named.item_id, named.again, command.at).unwrap(),
                Told::Jump { item_id, again } => jumped(s, item_id, *again, command.at).unwrap(),
                Told::Position { ms, back_to: Some(id), .. } => {
                    let left = s.current().unwrap();
                    let to = given(id);
                    let over = then.upcoming.iter();
                    let over = over
                        .filter(|e| e.item.named.chapter > to.item.named.chapter)
                        .filter(|e| e.item.named.chapter <= left.named.chapter);
                    chapter_back(s, to.clone(), over.cloned().collect(), *ms, command.at)
                }
                Told::Position { ms, .. } => {
                    let mut s = s.clone();
                    s.queues.of_mut(s.active).position = Some(Position { ms: *ms, taken_at: command.at });
                    s
                }
                Told::Remove { item_ids } => removed(s, item_ids),
                Told::Move { item_id, before } => moved(s, item_id, before.as_deref()).unwrap(),
                Told::Clear { queue } => cleared(s, *queue),
                Told::Switch { queue } => switched(s, *queue),
                Told::Shuffle { on, order } => shuffled(s, *on, order.as_ref().unwrap()),
                Told::Repeat { mode } => repeated(s, *mode),
                Told::Next => unreachable!(),
            }
        }
    }

    /// What a person could tell apart of a session.
    fn seen(s: &Session) -> Value {
        let queue = |queue| {
            let q = s.queues.of(queue);
            let context = q.context.as_ref().map(|c| c.items.iter().map(|i| &i.named).collect::<Vec<_>>());
            // A song gone on with says where in its entry, until the server has it as a position. In a book the server
            // also reckons with the person's place on other devices.
            let ready = s.currents.of(queue).as_ref().filter(|e| e.start_at > 0.0);
            let at = q.position.map(|p| p.ms).or(ready.map(|e| (e.start_at * 1000.0) as u64));
            let at = at.filter(|_| queue == QueueType::Music);
            json!({
                "current": q.current.as_ref().map(|i| &i.named), "at": at,
                "user": q.user.iter().map(|i| &i.named).collect::<Vec<_>>(), "context": context.unwrap_or_default(),
            })
        };
        let played = s.queues.music.played.iter().rev().take(3);
        json!({
            "active": s.active, "then": s.switch_after_current, "shuffle": s.shuffle, "repeat": s.repeat,
            "music": queue(QueueType::Music), "spoken": queue(QueueType::Spoken),
            "upcoming": s.upcoming.iter().map(|e| json!([e.item.named, e.start_at])).collect::<Vec<_>>(),
            "played": played.map(|p| json!([p.queue, p.media, p.chapter, p.skipped])).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn each_rule_does_as_the_server_did() {
        let recorded = text(include_str!("fixtures/story.json"));
        let entries = recorded["entries"].as_array().unwrap().iter();
        let story = Story { entries: entries.map(|e| (e["itemId"].as_str().unwrap().into(), e.clone())).collect() };
        let mut tried = 0;
        for pair in recorded["steps"].as_array().unwrap().windows(2) {
            let name = pair[1]["name"].as_str().unwrap();
            // These two begin again with another album or book, which the server alone does.
            if ["only a few songs", "plays a book"].contains(&name) {
                continue;
            }
            let then = story.session(&pair[1]["then"]);
            let commands: Vec<Command> = serde_json::from_value(pair[1]["commands"].clone()).unwrap();
            let before = story.session(&pair[0]["then"]);
            let after = commands.iter().fold(before, |s, command| story.after(&s, command, &then));
            let (mine, server) = (seen(&after), seen(&then));
            for part in server.as_object().unwrap().keys() {
                // Only the server knows that this ends what a Back brought back, which has been counted.
                if part == "played" && ["moves on again", "moves on in the round again"].contains(&name) {
                    continue;
                }
                // Gone over to the other queue, only what was listed before is known to play.
                let went_over = ["active", "switchAfterCurrent"].iter().any(|q| pair[0]["then"][q] != pair[1]["then"][q]);
                if part == "upcoming" && went_over {
                    let (mine, server) = (mine[part].as_array().unwrap(), server[part].as_array().unwrap());
                    assert!(server.starts_with(mine), "{name}, step {tried}: {mine:?} is not how {server:?} begins");
                    continue;
                }
                assert_eq!(mine[part], server[part], "{name}, step {tried}: {part}");
            }
            tried += 1;
        }
        assert_eq!(tried, 54);
    }

    #[test]
    fn a_command_is_written_as_the_server_reads_it() {
        let recorded = text(include_str!("fixtures/story.json"));
        for step in recorded["steps"].as_array().unwrap() {
            for sent in step["commands"].as_array().unwrap() {
                let command: Command = serde_json::from_value(sent.clone()).unwrap();
                let mut written = serde_json::to_value(command).unwrap();
                // Seconds are written with a point.
                if let Some(listened) = written.get("listened").and_then(Value::as_f64) {
                    written["listened"] = json!(listened as u64);
                }
                assert_eq!(&written, sent);
            }
        }
    }
}
