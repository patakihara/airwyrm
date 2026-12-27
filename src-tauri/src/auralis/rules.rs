//! What each of the player's own commands makes of the session, so that it plays on before the server has answered, or
//! without it. The next answer then stands in the place of what was worked out here. Each rule takes a session and
//! gives a new one, or None when the server would drop the command.
//!
//! They are Auralis's own, `server/src/queues/engine.ts` and `commands.ts`, for what a player can know, and are held
//! to the cases recorded there (`fixtures/queue-cases.json`). Auralis's `schema/README.md` says what a player is to
//! do. What no session says stays the server's to know, and the answer sets it right: what Repeat puts back of what
//! played before it was turned on, what an album holds that is not on this device, and all that lies past the entries
//! shown of a long list.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde::Serialize;

use super::line::{Context, Entry, Group, How, Item, Known, Media, More, Named, Origin, OriginKind, Position, Put};
use super::line::{QUEUES, Queue, QueueType, Repeat, Session, Speed, Style};

/// Chance, and ids where the one worked out is taken.
pub trait Luck {
    /// A new UUID.
    fn new_id(&mut self) -> String;
    /// A number by chance, from 0 up to but not including `n`.
    fn below(&mut self, n: usize) -> usize;
}

/// What an `add` puts in its queue.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub things: Vec<Thing>,
    /// What playing it plays from: an album, a list, a book, or an episode's show. None for a song, or several items.
    pub from: Option<Origin>,
    /// Which of its entries plays first.
    pub start: Start,
    /// Where a lone book or episode starts, in milliseconds. None starts it where the person is in it.
    pub at: Option<u64>,
    /// Whether an episode is played from its show's own page.
    pub on_page: bool,
}

/// Entries that go in together.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub entries: Vec<Entry>,
    /// The album, list or book they are all of. None for a song or an episode by itself.
    pub whole: Option<Origin>,
    pub shuffled: bool,
}

/// What the plain button of what is added takes it for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Song,
    /// A list of songs too.
    Album,
    Episode,
    Book,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The first, or of what is shuffled any.
    Any,
    /// The one with this index. Those before it are passed over.
    At(usize),
    /// The one with this index was tapped inside the whole thing. Those before it are left out.
    Tapped(usize),
}

impl Block {
    /// A song or an episode by itself, or several, which go in as one whole thing with no name.
    pub fn loose(kind: Kind, entries: Vec<Entry>) -> Block {
        let things = entries.into_iter().map(|entry| Thing { entries: vec![entry], whole: None, shuffled: false });
        Block { kind, things: things.collect(), from: None, start: Start::Any, at: None, on_page: false }
    }

    /// An album, a list or a book, whole.
    pub fn whole(kind: Kind, from: Origin, entries: Vec<Entry>, shuffled: bool) -> Block {
        let things = vec![Thing { entries, whole: Some(from.clone()), shuffled }];
        Block { kind, things, from: Some(from), start: Start::Any, at: None, on_page: false }
    }
}

// ── The ids of what is added ────────────────────────────────────────────────

/// The ids that the entries of the command `id` go under, in their order. They come from what an entry is, so a list
/// edited meanwhile never has one name another song.
pub fn entry_ids<'a>(id: &str, entries: impl IntoIterator<Item = &'a Named>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let ids = entries.into_iter().map(|named| {
        let chapter = named.chapter.map(|chapter| chapter.to_string()).unwrap_or_default();
        let what = format!("{}:{chapter}", named.media.key());
        let before = seen.entry(what.clone()).or_default();
        *before += 1;
        changed_by(id, &format!("{what}:{}", *before - 1))
    });
    ids.collect()
}

/// The id of the `n`th whole thing that the command `id` brings, from 0.
pub fn group_id(id: &str, n: usize) -> String {
    if n == 0 { id.to_lowercase() } else { changed_by(id, &format!("group:{n}")) }
}

/// `id` with its last 48 bits changed by a hash of `text`.
fn changed_by(id: &str, text: &str) -> String {
    let id = id.to_lowercase();
    let (Some(start), Some(tail)) = (id.get(..24), id.get(24..)) else { return format!("{id}/{text}") };
    let Ok(tail) = u64::from_str_radix(tail, 16) else { return format!("{id}/{text}") };
    format!("{start}{:012x}", tail ^ hash(text))
}

/// 48 bits of a text: two 32-bit multiply-and-xor hashes, mixed.
fn hash(text: &str) -> u64 {
    let (mut a, mut b) = (0x811c_9dc5_u32, 0x41c6_ce57_u32);
    for unit in text.encode_utf16() {
        a = (a ^ u32::from(unit)).wrapping_mul(0x9e37_79b1);
        b = (b ^ u32::from(unit)).wrapping_mul(0x5f35_6495);
    }
    a = (a ^ (a >> 16)).wrapping_mul(0x85eb_ca6b) ^ (b ^ (b >> 13)).wrapping_mul(0xc2b2_ae35);
    b = (b ^ (b >> 16)).wrapping_mul(0x85eb_ca6b) ^ (a ^ (a >> 13)).wrapping_mul(0xc2b2_ae35);
    (u64::from(b >> 16) << 32) | u64::from(a)
}

// ── Where things land ───────────────────────────────────────────────────────

/// A queue's lists, in the order they play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum List {
    User,
    Context,
    Line,
}

/// How near its end, in seconds, a chapter or an episode is as good as over.
const NEARLY_OVER: f64 = 30.0;

const LISTS: [List; 3] = [List::User, List::Context, List::Line];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    First,
    /// Behind what was put next there before, as far as the list begins with that.
    AfterNext,
    End,
}

/// Played, put next or put last, once it is known which a plain button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Now,
    Next,
    End,
}

/// Where what is added lands. What is played now has its first entry current, and this is where the rest goes.
fn placement(style: Style, action: Action, whole: bool) -> (List, Spot) {
    match (style, action) {
        (Style::Spotify | Style::Auralis, Action::Now) if whole => (List::Context, Spot::First),
        (_, Action::Now) => (List::User, Spot::First),
        (Style::Auralis, Action::Next) if whole => (List::Line, Spot::AfterNext),
        (Style::Auralis, Action::Next) => (List::User, Spot::AfterNext),
        (_, Action::Next) => (List::User, Spot::First),
        (Style::Auralis, Action::End) => (List::Line, Spot::End),
        (_, Action::End) => (List::User, Spot::End),
    }
}

/// What the button does. With nothing playing, any of them plays.
fn action_of(s: &Session, how: How, kind: Kind) -> Action {
    let Some(_) = s.current() else { return Action::Now };
    match (how, kind) {
        (How::Now, _) => Action::Now,
        (How::Next, _) => Action::Next,
        (How::End, _) => Action::End,
        (How::Default, Kind::Episode | Kind::Book) => Action::Next,
        (How::Default, _) if s.active == QueueType::Spoken => Action::Now,
        (How::Default, Kind::Song) => Action::Next,
        (How::Default, Kind::Album) => Action::End,
    }
}

// ── A queue's lists ─────────────────────────────────────────────────────────

impl More {
    fn of(&mut self, list: List) -> &mut usize {
        match list {
            List::User => &mut self.user,
            List::Context => &mut self.context,
            List::Line => &mut self.line,
        }
    }
}

/// Which of its queue's lists each entry waits in, by its id.
pub fn lists_of(session: &Session) -> HashMap<&str, List> {
    let both = QUEUES.into_iter().map(|queue| session.queues.of(queue));
    both.flat_map(|q| q.lists().flat_map(|list| q.list(list).iter().map(move |item| (item.id(), list)))).collect()
}

impl Queue {
    /// With nothing to play from, the person's own list stands in for that.
    fn list(&self, list: List) -> &[Item] {
        match (list, &self.context) {
            (List::Context, Some(context)) => &context.items,
            (List::Line, _) => &self.line,
            _ => &self.user,
        }
    }

    fn list_mut(&mut self, list: List) -> &mut Vec<Item> {
        match (list, &mut self.context) {
            (List::Context, Some(context)) => &mut context.items,
            (List::Line, _) => &mut self.line,
            _ => &mut self.user,
        }
    }

    /// The lists there are.
    fn lists(&self) -> impl DoubleEndedIterator<Item = List> + use<> {
        let has_context = self.context.is_some();
        LISTS.into_iter().filter(move |list| *list != List::Context || has_context)
    }

    fn rest_mut(&mut self) -> impl Iterator<Item = &mut Item> {
        let context = self.context.iter_mut().flat_map(|context| &mut context.items);
        self.user.iter_mut().chain(context).chain(&mut self.line)
    }

    fn retain(&mut self, stays: impl Fn(&Item) -> bool) {
        self.user.retain(&stays);
        self.context.iter_mut().for_each(|context| context.items.retain(&stays));
        self.line.retain(&stays);
    }

    /// How many entries of `list` are not shown.
    fn hidden(&self, list: List) -> usize {
        *self.more.clone().of(if list == List::Context && self.context.is_none() { List::User } else { list })
    }

    fn more_of(&mut self, list: List) -> &mut usize {
        let own = if list == List::Context && self.context.is_none() { List::User } else { list };
        self.more.of(own)
    }

    /// The group that `item` came with.
    fn group_of(&self, item: &Item) -> Option<&Group> {
        self.groups.iter().find(|group| Some(&group.id) == item.group.as_ref())
    }

    fn from(&self) -> Option<&String> {
        self.context.as_ref().map(|context| &context.group)
    }

    /// Whether anything it plays or holds came with `group`, as far as it is shown.
    fn has_of(&self, group: Option<&String>) -> bool {
        group.is_some() && self.current.iter().chain(self.rest()).any(|item| item.group.as_ref() == group)
    }

    /// Puts `items` in `list` before its entry `at`. Their places come after those before them, so that they stay
    /// where they are put once shuffle is off.
    fn put_in(&mut self, list: List, at: usize, mut items: Vec<Item>) {
        let into = self.list_mut(list);
        let (first, span) = (places_of(&into[..at]), places_of(&items));
        into.iter_mut().filter_map(|item| item.known.place.as_mut()).filter(|p| **p >= first).for_each(|p| *p += span);
        items.iter_mut().filter_map(|item| item.known.place.as_mut()).for_each(|place| *place += first);
        into.splice(at..at, items);
    }

    /// Puts them behind the entry `last` of `list`, or behind all of it with None. Past what is shown of a list they
    /// are only counted.
    fn put_behind(&mut self, list: List, last: Option<usize>, items: Vec<Item>) {
        let shown = self.list(list).len();
        let at = last.map_or(shown, |last| last + 1);
        if at == shown && self.hidden(list) > 0 {
            *self.more_of(list) += items.len();
        } else {
            self.put_in(list, at, items);
        }
    }

    fn put_at(&mut self, list: List, at: Spot, items: Vec<Item>) {
        let first = self.list(list).iter().position(|item| item.asked != Some(Put::Next));
        match (at, first) {
            (Spot::First, _) => self.put_in(list, 0, items),
            (Spot::AfterNext, Some(at)) => self.put_in(list, at, items),
            (Spot::AfterNext, None) | (Spot::End, _) => self.put_behind(list, None, items),
        }
    }

    /// Takes the current item out, with where it is, to wait.
    fn parked(&mut self) -> Option<Item> {
        let mut item = self.current.take()?;
        item.known.position = self.position.take();
        Some(item)
    }

    /// What it was paused on, waiting behind what was put next there, is its current item again.
    fn resume_paused(&mut self) {
        let waits = self.rest().find(|item| item.paused).filter(|_| self.current.is_none()).cloned();
        if let Some(on) = waits {
            self.retain(|item| item.id() != on.id());
            self.start(on);
        }
    }

    /// Something is played or added there: after a Clear it goes on as any other, without what kept it going.
    fn goes_on_again(&mut self) {
        if std::mem::take(&mut self.cleared) {
            self.going = None;
        }
    }

    /// Whether it plays a mix's turn, which came by itself: nothing of its book is behind it.
    fn is_on_turn(&self) -> bool {
        let is_mix = self.going.as_ref().is_some_and(|going| going.kind == OriginKind::Playlist);
        is_mix && self.current.as_ref().is_some_and(|item| item.group.is_none())
    }

    /// Makes `item` current. Neither it nor the rest of what it came with waits any longer, so that nothing put next
    /// lines up behind it.
    fn start(&mut self, item: Item) {
        if item.group.is_some() {
            self.rest_mut().filter(|other| other.group == item.group).for_each(|other| other.asked = None);
        }
        self.position = item.known.position;
        let known = Known { replay: item.known.replay, ..Known::default() };
        self.current = Some(Item { asked: None, called: false, paused: false, back: false, known, ..item });
    }

    /// Takes out what came with the groups `gone`, wherever in the queue it waits. What a person moved in among what
    /// it plays from plays right after.
    fn give_way(&mut self, gone: &HashSet<String>) {
        let stays = |item: &Item| item.group.as_ref().is_none_or(|group| !gone.contains(group));
        self.user.retain(stays);
        let Some(context) = &mut self.context else { return };
        let mut added = std::mem::take(&mut context.items);
        added.retain(stays);
        self.more.context = 0;
        join(&mut self.user, added);
    }

    /// The groups it was playing from, which give way to a new one: what it plays from, and in YouTube Music style that
    /// of its last item, `plays`, and any other it has reached, none of whose entries waits as asked for.
    fn played_from(&self, style: Style, plays: Option<String>) -> HashSet<String> {
        let mut from: HashSet<String> = self.from().cloned().into_iter().collect();
        if style == Style::Youtube {
            let waits: HashSet<&String> =
                self.user.iter().filter(|item| item.asked.is_some()).filter_map(|item| item.group.as_ref()).collect();
            let reached = self.user.iter().filter_map(|item| item.group.as_ref()).filter(|group| !waits.contains(group));
            from.extend(reached.cloned().chain(plays));
        }
        from
    }
}

/// Whether it was heard as good as to its end by `at`.
fn is_nearly_over(entry: Option<&Entry>, at: Position) -> bool {
    let end = entry.and_then(Entry::ends);
    end.is_some_and(|end| at.ms as f64 >= (end - NEARLY_OVER) * 1000.0)
}

/// Puts each of `items` whose thing has more in `q` back in front of that.
fn come_back(q: &mut Queue, items: Vec<Item>) {
    for item in items.into_iter().rev() {
        let first = |list: &[Item]| list.iter().position(|one| one.is_with(&item));
        let rest = q.lists().find_map(|list| Some((list, first(q.list(list))?)));
        if let Some((list, at)) = rest {
            q.put_in(list, at, vec![item]);
        }
    }
}

/// Puts `rest`, of the thing `left` came with, back in front of what is queued of it: in what the queue plays from
/// when that is it, else in the person's own list, behind a walk. With nothing of it there it follows what was put next.
fn put_rest(q: &mut Queue, style: Style, left: &Item, rest: Vec<Item>) {
    if rest.is_empty() {
        return;
    }
    let is_youtube = style == Style::Youtube;
    // Emptied, it plays from nothing till there is more of the book again.
    let whole = q.group_of(left).cloned();
    if let Some(Group { id: group, from, .. }) = whole.filter(|_| q.context.is_none() && !is_youtube) {
        q.context = Some(Context { group, from, items: vec![] });
    }
    let is_from = |context: &Context| match &left.group {
        Some(group) => *group == context.group,
        None => context.items.iter().any(|item| item.is_with(left)),
    };
    if !is_youtube && q.context.as_ref().is_some_and(is_from) {
        return q.put_in(List::Context, 0, rest);
    }
    let waits = |item: &Item| item.known.walk.is_none();
    let first = q.user.iter().position(|item| waits(item) && item.is_with(left));
    let behind = || q.user.iter().position(|item| waits(item) && item.asked != Some(Put::Next));
    let at = first.or_else(behind).unwrap_or(q.user.len());
    q.put_in(List::User, at, rest);
}

/// Whether `q` holds the chapter `item` of the book that `left` came with still.
fn is_queued(q: &Queue, left: &Item, item: &Item) -> bool {
    let its = |one: &Item| one.group.is_none() || one.group == left.group;
    q.group_of(left).is_some() && q.rest().any(|one| its(one) && one.named.again.is_none() && one.is_same(item))
}

/// One more than the last place an entry of `list` notes.
fn places_of(list: &[Item]) -> usize {
    list.iter().filter_map(|item| item.known.place).max().map_or(0, |place| place + 1)
}

/// Puts `items` at the end of `list`. Shuffled each within itself, the two keep their order once that is off too.
fn join(list: &mut Vec<Item>, mut items: Vec<Item>) {
    let places = places_of(list);
    items.iter_mut().filter_map(|item| item.known.place.as_mut()).for_each(|place| *place += places);
    list.append(&mut items);
}

/// Takes the entries of `group` that `list` begins with, as far as they are unbroken, out of it.
fn stretch_of(list: &mut Vec<Item>, group: &str) -> Vec<Item> {
    let its = list.iter().position(|item| item.group.as_deref() != Some(group)).unwrap_or(list.len());
    list.drain(..its).collect()
}

/// Several shuffled among themselves, or as they are, the shuffled ones each noting where it stood.
struct Laid {
    items: Vec<Item>,
    mixed: bool,
}

fn laid_out(things: Vec<Laid>, luck: &mut dyn Luck) -> Vec<Item> {
    let mut places = 0..;
    let mut out = Vec::new();
    for Laid { mut items, mixed } in things {
        if mixed {
            items.iter_mut().for_each(|item| item.known.place = places.next());
            by_chance(&mut items, luck);
        }
        out.append(&mut items);
    }
    out
}

fn by_chance<T>(all: &mut [T], luck: &mut dyn Luck) {
    for at in (1..all.len()).rev() {
        all.swap(at, luck.below(at + 1));
    }
}

/// The item that the first Back left. It was playing, and only now goes on to its end.
fn is_first_left(item: &Item) -> bool {
    item.known.walk == Some(0) && !item.known.replay
}

fn is_walked(item: &Item) -> bool {
    is_first_left(item) || (item.known.walk.is_some() && item.known.replay)
}

/// `items` as they play before a walk whose lowest place is `lowest`.
fn ahead_of_walk(mut items: Vec<Item>, lowest: i64) -> Vec<Item> {
    let first = lowest - items.len() as i64;
    items.iter_mut().zip(first..).for_each(|(item, walk)| item.known.walk = Some(walk));
    items
}

/// What went on once the current item was over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Went {
    /// Something plays, that `begun` before or not.
    On { begun: bool },
    /// Nothing is queued.
    Nowhere,
    /// To what lies past the entries shown, which only the server knows.
    Unknown,
}

// ── A session's queues together ─────────────────────────────────────────────

/// A session while one change is made to it.
struct Turn {
    s: Session,
    /// Autoplay's, for each queue that has some.
    picks: Vec<Entry>,
    /// How each entry plays, by its id.
    known: HashMap<String, Entry>,
}

impl Turn {
    fn of(session: &Session) -> Turn {
        let currents = QUEUES.into_iter().filter_map(|queue| session.current_entry(queue));
        let mut known: HashMap<String, Entry> = currents.map(|entry| (entry.id().to_string(), entry)).collect();
        for entry in &session.upcoming {
            known.entry(entry.id().to_string()).or_insert_with(|| entry.clone());
        }
        let picks = session.upcoming.iter().filter(|entry| entry.autoplay).cloned().collect();
        Turn { s: session.clone(), picks, known }
    }

    /// The session once the change is made: with what follows now, and all that comes from what its queues hold.
    fn done(self) -> Session {
        let Turn { mut s, picks, known } = self;
        for queue in QUEUES {
            let q = s.queues.of_mut(queue);
            let from = q.from().cloned();
            let groups = std::mem::take(&mut q.groups);
            q.groups = groups.into_iter().filter(|g| from.as_ref() == Some(&g.id) || q.has_of(Some(&g.id))).collect();
            q.rest_mut().for_each(|item| item.back = is_walked(item));
        }
        let other = s.active.other();
        let calls = s.queues.of(other).rest().any(|item| item.called);
        let may_call = s.switch_at_end == Some(other) && s.queues.of(other).more.all() > 0;
        s.switch_at_end = (calls || may_call).then_some(other);
        s.shuffle = is_shuffled(&s);
        s.upcoming = upcoming(&s, &picks, &known);
        for queue in QUEUES {
            let was = s.currents.of_mut(queue).take();
            let ready = was.filter(|was| s.queues.of(queue).current.as_ref().is_some_and(|c| c.id() == was.id()));
            let q = s.queues.of(queue);
            let item = q.current.as_ref().or_else(|| q.rest().find(|item| item.paused)).cloned();
            *s.currents.of_mut(queue) = item.map(|item| {
                let again = item.named.again;
                let entry = ready.or_else(|| known.get(item.id()).cloned());
                let Some(entry) = entry else { return Entry::bare(item, queue) };
                let anew = entry.item.named.again != again && again.is_some();
                let start_at = if anew { 0.0 } else { entry.start_at };
                Entry { item, autoplay: false, start_at, ..entry }
            });
        }
        s
    }

    /// What a play now cuts short in the spoken queue, as it is to wait: its current item, and after a Back all that
    /// was gone back past, in the order they play; none that is as good as over.
    fn cut_short(&self) -> Vec<Item> {
        let q = &self.s.queues.spoken;
        let on = q.current.clone().map(|mut item| {
            item.known.position = q.position;
            item
        });
        let cut = on.into_iter().chain(q.user.iter().filter(|item| is_walked(item)).cloned());
        let is_over = |item: &Item| item.known.position.is_some_and(|at| is_nearly_over(self.known.get(item.id()), at));
        cut.filter(|item| !is_over(item))
            .map(|item| Item { known: Known { walk: None, replay: false, ..item.known }, ..item })
            .collect()
    }

    fn q(&mut self, queue: QueueType) -> &mut Queue {
        self.s.queues.of_mut(queue)
    }
}

/// All that is known to play after the current item, in order, then the picks that follow it.
fn upcoming(s: &Session, picks: &[Entry], known: &HashMap<String, Entry>) -> Vec<Entry> {
    let mut on = Session { upcoming: vec![], ..s.clone() };
    let mut seen: HashSet<String> = HashSet::new();
    let mut follows = Vec::new();
    loop {
        match go_next(&mut on, &mut vec![]) {
            Went::Unknown => return follows,
            Went::Nowhere => {
                let ends = on.active;
                follows.extend(picks.iter().filter(|pick| pick.queue == ends && has_picks(s, ends)).cloned());
                return follows;
            }
            Went::On { .. } => {}
        }
        let queue = on.queues.of(on.active);
        let Some(item) = queue.current.clone() else { return follows };
        if !seen.insert(item.id().to_string()) {
            return follows;
        }
        let entry = known.get(item.id()).cloned().unwrap_or_else(|| Entry::bare(item.clone(), on.active));
        let left = queue.position.map(|position| position.ms as f64 / 1000.0);
        let comes_round = item.named.again.is_some() && item.named.again != entry.item.named.again;
        // It is listed as it waits.
        let item = s.queues.of(on.active).rest().find(|i| i.id() == item.id()).cloned().unwrap_or(item);
        let start_at = left.unwrap_or(if comes_round { 0.0 } else { entry.start_at });
        follows.push(Entry { item, autoplay: false, start_at, ..entry });
    }
}

/// Whether `queue` is music with all of it repeating. After a Clear there is none to repeat.
fn repeats(s: &Session, queue: QueueType) -> bool {
    queue == QueueType::Music && s.repeat == Repeat::Queue && !s.queues.music.cleared
}

/// Whether `queue` goes on into Autoplay's picks.
fn has_picks(s: &Session, queue: QueueType) -> bool {
    !repeats(s, queue) && !s.queues.of(queue).cleared
}

/// The whole thing music plays from: what its current item came with, else its playing-from one.
fn music_group(s: &Session) -> Option<&Group> {
    let music = &s.queues.music;
    let id = music.current.as_ref().and_then(|item| item.group.as_ref()).or(music.from())?;
    music.groups.iter().find(|group| group.id == *id)
}

fn is_shuffled(s: &Session) -> bool {
    music_group(s).map_or(s.own_shuffle, |group| group.shuffled)
}

/// Whether several loose songs go in shuffled: by the session's own switch, but for those put next, or in Auralis style
/// last, which keep the order a person gave them.
fn mixes_loose(s: &Session, action: Action) -> bool {
    s.own_shuffle && (action == Action::Now || (action == Action::End && s.style != Style::Auralis))
}

/// The lowest place of the way forward after a Back. None when nobody went back.
fn lowest_walk(s: &Session) -> Option<i64> {
    QUEUES.iter().flat_map(|queue| &s.queues.of(*queue).user).filter_map(|item| item.known.walk).min()
}

/// The queue whose item the first Back left, where the way forward leads.
fn walk_home(s: &Session) -> Option<QueueType> {
    QUEUES.into_iter().find(|queue| s.queues.of(*queue).user.iter().any(|item| item.known.walk == Some(0)))
}

/// Nothing in `queue` waits to be called over any more: each entry plays where it stands.
fn uncall(s: &mut Session, queue: QueueType) {
    s.queues.of_mut(queue).rest_mut().for_each(|item| item.called = false);
    s.switch_at_end.take_if(|calls| *calls == queue);
}

/// Plays what follows. `picks` are Autoplay's, of which one that plays is taken with those before it.
fn go_next(s: &mut Session, picks: &mut Vec<Entry>) -> Went {
    retire(s, s.active);
    let went = advance(s, picks);
    settle(s);
    went
}

/// Plays what follows once the active queue's current item is gone.
fn advance(s: &mut Session, picks: &mut Vec<Entry>) -> Went {
    let heads = QUEUES.into_iter().filter_map(|q| s.queues.of(q).user.first()?.known.walk.map(|walk| (walk, q)));
    if let Some((_, queue)) = heads.min_by_key(|(walk, _)| *walk) {
        let item = s.queues.of_mut(queue).user.remove(0);
        // Back where it began, what was put last there meanwhile plays in its place.
        if item.known.walk == Some(0) {
            uncall(s, queue);
        }
        let begun = is_first_left(&item);
        land(s, queue, item);
        return Went::On { begun };
    }
    let calling = calls_over(s);
    if let Some(queue) = calling {
        call_over(s, queue);
    }
    let target = s.switch_after_current.take().or(calling).unwrap_or(s.active);
    play(s, target, picks)
}

/// The queue that what was put last in it has the player go over to now, with nothing left in the one that plays.
fn calls_over(s: &Session) -> Option<QueueType> {
    let runs_out = s.switch_after_current.is_none() && lowest_walk(s).is_none() && s.queues.of(s.active).is_over();
    let other = s.active.other();
    (runs_out && s.queues.of(other).rest().any(|item| item.called)).then_some(other)
}

/// Brings what waits to be called over to the front of `queue`, its paused item right behind.
fn call_over(s: &mut Session, queue: QueueType) {
    let q = s.queues.of_mut(queue);
    let waiting: Vec<Item> = q.rest().filter(|item| item.called).cloned().collect();
    if let Some(item) = q.parked() {
        q.user.insert(0, Item { paused: true, ..item });
    }
    q.retain(|item| !item.called);
    let over = waiting.into_iter().map(|item| Item { called: false, ..item }).collect();
    q.put_in(List::User, 0, over);
}

/// The item the paused queue was paused on is its current one again, once nothing plays ahead of it there.
fn settle(s: &mut Session) {
    let queue = s.queues.of_mut(s.active.other());
    if queue.current.is_some() || !queue.rest().next().is_some_and(|item| item.paused) {
        return;
    }
    let first = queue.lists().find(|list| !queue.list(*list).is_empty());
    if let Some(list) = first {
        let item = queue.list_mut(list).remove(0);
        queue.start(item);
    }
}

/// Makes `queue` active and plays it: its paused item, else its next one, else Autoplay's.
fn play(s: &mut Session, queue: QueueType, picks: &mut Vec<Entry>) -> Went {
    s.active = queue;
    uncall(s, queue);
    if s.queues.of(queue).current.is_some() {
        return Went::On { begun: true };
    }
    match take_next(s, queue) {
        Ok(Some(item)) => {
            let begun = is_first_left(&item);
            s.queues.of_mut(queue).start(item);
            Went::On { begun }
        }
        Err(()) => Went::Unknown,
        Ok(None) if !has_picks(s, queue) => Went::Nowhere,
        Ok(None) => {
            let Some(at) = picks.iter().position(|pick| pick.queue == queue) else { return Went::Nowhere };
            let pick = picks.remove(at);
            s.queues.of_mut(queue).start(pick.item);
            Went::On { begun: false }
        }
    }
}

/// Makes `item` current in `queue`, which becomes active. What that was paused on waits behind the way forward there.
fn land(s: &mut Session, queue: QueueType, item: Item) {
    let q = s.queues.of_mut(queue);
    if let Some(waits) = q.parked() {
        let at = q.user.iter().position(|item| item.known.walk.is_none()).unwrap_or(q.user.len());
        q.user.insert(at, Item { paused: true, ..waits });
    }
    q.start(item);
    s.active = queue;
}

/// Takes a queue's next entry out of it. An error when that lies past what is shown.
fn take_next(s: &mut Session, queue: QueueType) -> Result<Option<Item>, ()> {
    let style = s.style;
    let q = s.queues.of_mut(queue);
    for list in LISTS {
        if list == List::Context && q.context.is_none() {
            continue;
        }
        if q.list(list).is_empty() {
            if q.hidden(list) > 0 {
                return Err(());
            }
            continue;
        }
        let item = q.list_mut(list).remove(0);
        match list {
            List::User => play_from_user(style, q, &item),
            List::Context => {}
            List::Line => play_from_lined(q, &item),
        }
        return Ok(Some(item));
    }
    Ok(None)
}

/// `item`, taken out of the front of the person's own list, is reached. In Auralis style, when it came with a whole
/// thing put next from the other queue, its queue plays from that now, and all it held behind that waits lined up. In
/// Spotify style the queue plays from it once nothing is left of what it played from.
fn play_from_user(style: Style, q: &mut Queue, item: &Item) {
    if style == Style::Youtube || item.group.as_ref() == q.from() {
        return;
    }
    let Some(Group { id: group, from, .. }) = q.group_of(item).cloned() else { return };
    if style == Style::Spotify {
        let last = q.from().cloned();
        if !q.rest().any(|other| last.is_some() && other.group == last) {
            let items = q.context.take().map(|context| context.items).unwrap_or_default();
            q.context = Some(Context { group, from, items });
        }
        return;
    }
    let items = stretch_of(&mut q.user, &group);
    if items.is_empty() {
        return;
    }
    let mut behind = Vec::new();
    // Behind entries that are not shown, nothing says where those that are would stand.
    let mut hidden = 0;
    for list in q.lists().collect::<Vec<_>>() {
        let its = std::mem::take(q.list_mut(list));
        if hidden > 0 { hidden += its.len() } else { join(&mut behind, its) }
        hidden += std::mem::take(q.more_of(list));
    }
    q.line = behind;
    q.more.line = hidden;
    q.context = Some(Context { group, from, items });
}

/// `item`, taken out of the front of what is lined up, is reached. When it came with a whole thing, the queue plays
/// from that now, and the rest of it goes there, with what a person moved in among it. One nobody lined up was paused
/// for something put ahead of it: what stands between it and the rest of its own is right after it again.
fn play_from_lined(q: &mut Queue, item: &Item) {
    let Some(Group { id: group, from, .. }) = q.group_of(item).cloned() else { return };
    let its = |item: &Item| item.group.as_ref() == Some(&group);
    let items = if item.asked.is_none() {
        if let Some(rest) = q.line.iter().position(its) {
            q.user = q.line.drain(..rest).collect();
        }
        stretch_of(&mut q.line, &group)
    } else {
        let end = q.line.iter().rposition(its).map_or(0, |last| last + 1);
        q.line.drain(..end).collect()
    };
    // All that is shown is of it, so what follows that may be too.
    q.more.context = if q.line.is_empty() { std::mem::take(&mut q.more.line) } else { 0 };
    q.context = Some(Context { group, from, items });
}

/// Ends `queue`'s current item. While music repeats, it comes round again.
fn retire(s: &mut Session, queue: QueueType) {
    let q = s.queues.of_mut(queue);
    q.position = None;
    let Some(item) = q.current.take() else { return };
    // What its first play put back may be there still, or where the way forward leads.
    let is_there = item.known.replay
        && q.rest().any(|i| i.is_same(&item) && (i.named.again.is_some() || i.known.walk.is_some()));
    if !is_there {
        join_again(s, queue, &item);
    }
}

/// Puts an entry that ended in its queue again, a round further on, if that repeats: behind the rest of what the queue
/// plays from when it came with that, and not at all when it only played in between. With nothing to play from, and in
/// YouTube Music style, it goes to the end.
fn join_again(s: &mut Session, queue: QueueType, item: &Item) {
    if !repeats(s, queue) {
        return;
    }
    let style = s.style;
    let q = s.queues.of_mut(queue);
    let named = Named { again: Some(item.named.again.unwrap_or(0) + 1), ..item.named.clone() };
    let mut back = Item::new(named, item.title.clone(), item.sub.clone(), item.duration, item.youtube);
    back.group = item.group.clone();
    let from = q.from().filter(|_| style != Style::Youtube).cloned();
    if from.is_some() && item.group == from {
        match q.list(List::Context).iter().rposition(|one| one.group == from) {
            None if q.hidden(List::Context) == 0 => q.put_in(List::Context, 0, vec![back]),
            last => q.put_behind(List::Context, last, vec![back]),
        }
    } else if !q.has_of(from.as_ref()) {
        q.put_behind(List::User, None, vec![back]);
    }
}

/// Ends the way forward after a Back. In `into`, where something new plays, what is only there by it goes. Elsewhere
/// it stays queued, what was put next meanwhile to play once the new item ends.
fn end_walk(s: &mut Session, into: Option<QueueType>) {
    let mut left = None;
    for queue in QUEUES {
        let style = s.style;
        let q = s.queues.of_mut(queue);
        let next: HashSet<String> = (q.user.iter())
            .filter(|item| item.known.walk.is_some() && item.asked == Some(Put::Next))
            .map(|item| item.id().to_string())
            .collect();
        for mut item in std::mem::take(&mut q.user) {
            if item.known.walk.is_some() && into == Some(queue) {
                if item.known.replay {
                    continue;
                }
                if is_first_left(&item) {
                    left = Some(item);
                    continue;
                }
            }
            item.known.walk = None;
            q.user.push(item);
        }
        q.rest_mut().for_each(|item| item.known.replay = false);
        if into == Some(queue) {
            continue;
        }
        if into.is_some() && !next.is_empty() {
            let (first, mut rest): (Vec<Item>, Vec<Item>) =
                std::mem::take(&mut q.user).into_iter().partition(|item| next.contains(item.id()));
            if let Some(item) = q.parked() {
                rest.insert(0, Item { paused: true, ..item });
            }
            q.user = [first, rest].concat();
            s.switch_after_current = Some(queue);
        }
        if style == Style::Youtube || q.more.user > 0 {
            continue;
        }
        // What the queue plays from goes back to that list.
        while let Some(context) = &mut q.context {
            let is_its = |item: &Item| item.group.as_ref() == Some(&context.group) && !item.paused;
            if !q.user.last().is_some_and(is_its) {
                break;
            }
            context.items.splice(0..0, q.user.pop());
        }
    }
    if let (Some(left), Some(into)) = (left, into) {
        join_again(s, into, &left);
    }
}

// ── The commands ────────────────────────────────────────────────────────────

/// What an answer says, as it is held here: with the way forward after a Back as far as it can be told, and all that
/// is known to follow. `before` is what was held until now.
pub fn received(mut session: Session, before: Option<&Session>) -> Session {
    let order: HashMap<&str, usize> = session.upcoming.iter().enumerate().map(|(at, e)| (e.id(), at)).collect();
    let listed = |item: &Item| order.get(item.id()).copied().unwrap_or(usize::MAX);
    // Up to the last of what Back went past, all plays before the rest, across the two queues in the order it is listed
    // in: what was put next meanwhile too.
    let went_past = QUEUES.iter().flat_map(|queue| &session.queues.of(*queue).user).filter(|item| item.back);
    if let Some(last) = went_past.map(listed).max() {
        let mut walk: Vec<(usize, QueueType, usize)> = Vec::new();
        for queue in QUEUES {
            let its = session.queues.of(queue).user.iter().take_while(|item| item.back || listed(item) < last);
            walk.extend(its.enumerate().map(|(at, item)| (listed(item), queue, at)));
        }
        walk.sort_by_key(|(listed, _, at)| (*listed, *at));
        let first = 1 - walk.len() as i64;
        for ((_, queue, at), turn) in walk.into_iter().zip(first..) {
            let item = &mut session.queues.of_mut(queue).user[at];
            (item.known.walk, item.known.replay) = (Some(turn), item.back && turn != 0);
        }
        // What plays is what Back brought back last, or what was put next since, which makes little difference.
        session.queues.of_mut(session.active).current.iter_mut().for_each(|item| item.known.replay = true);
    }
    session.own_shuffle = match (music_group(&session), before) {
        (None | Some(Group { from: None, .. }), _) => session.shuffle,
        (Some(_), before) => before.is_some_and(|before| before.own_shuffle),
    };
    // Where each stood before it was shuffled here, no answer says.
    if let Some(before) = before.filter(|_| session.shuffle) {
        let places: HashMap<&str, usize> =
            before.queues.music.rest().filter_map(|item| Some((item.id(), item.known.place?))).collect();
        session.queues.music.rest_mut().for_each(|item| item.known.place = places.get(item.id()).copied());
    }
    Turn::of(&session).done()
}

/// The entry `id` plays, and those a Next would have played on the way are passed over. The current item's own coming
/// round is named by its `again`, and without that nothing changes.
pub fn jumped(s: &Session, id: &str, again: Option<u32>) -> Option<Session> {
    if let Some(current) = s.current().filter(|item| item.id() == id) {
        let is_later = repeats(s, s.active) && again.unwrap_or(0) > current.named.again.unwrap_or(0);
        return Some(is_later.then(|| forward_to(s, id, false)).flatten().unwrap_or_else(|| s.clone()));
    }
    if let Some(ahead) = forward_to(s, id, false) {
        return Some(ahead);
    }
    if let Some(queue) = QUEUES.into_iter().find(|queue| s.queues.of(*queue).is_current(id)) {
        return Some(switched(s, queue));
    }
    if let Some(queue) = QUEUES.into_iter().find(|queue| s.queues.of(*queue).holds(id)) {
        return Some(jumped_within(s, queue, id));
    }
    forward_to(s, id, true)
}

/// What follows the current item plays. None when nothing is known to.
pub fn gone_on(s: &Session) -> Option<Session> {
    let first = s.upcoming.first()?;
    jumped(s, first.id(), first.item.named.again)
}

/// The session stepped on to `id`. Unless `over`, that ends where this queue runs out with entries passed over and the
/// other is called.
fn forward_to(session: &Session, id: &str, over: bool) -> Option<Session> {
    let mut turn = Turn::of(session);
    let held = QUEUES.iter().map(|queue| 1 + session.queues.of(*queue).rest().count()).sum::<usize>();
    let most = held + turn.picks.len();
    let Turn { s, picks, .. } = &mut turn;
    retire(s, s.active);
    for step in 0..most {
        if !over && step > 0 && calls_over(s).is_some() {
            return None;
        }
        let Went::On { .. } = advance(s, picks) else { return None };
        let queue = s.queues.of_mut(s.active);
        if queue.is_current(id) {
            settle(s);
            return Some(turn.done());
        }
        queue.position = None;
        let passed = queue.current.take()?;
        if !passed.known.replay {
            join_again(s, s.active, &passed);
        }
    }
    None
}

/// Goes to an entry of `queue` within that queue alone.
fn jumped_within(session: &Session, queue: QueueType, id: &str) -> Session {
    let mut turn = Turn::of(session);
    let s = &mut turn.s;
    let style = s.style;
    if queue != s.active {
        end_walk(s, None);
        s.switch_after_current = None;
        // One put last from the other queue comes over as it would have, ahead of the paused item.
        if s.queues.of(queue).rest().any(|item| item.id() == id && item.called) {
            call_over(s, queue);
        }
        uncall(s, queue);
    }
    let q = s.queues.of_mut(queue);
    let Some(from) = q.lists().find(|list| q.list(*list).iter().any(|item| item.id() == id)) else { return turn.done() };
    let mut passed = Vec::new();
    for list in q.lists().collect::<Vec<_>>() {
        if list == from {
            break;
        }
        passed.append(q.list_mut(list));
        *q.more_of(list) = 0;
    }
    let at = q.list(from).iter().position(|item| item.id() == id).unwrap_or(0);
    passed.extend(q.list_mut(from).drain(..at));
    let target = q.list_mut(from).remove(0);
    match from {
        List::User => play_from_user(style, q, &target),
        List::Line => play_from_lined(q, &target),
        List::Context => {}
    }
    // What it leaves comes round again only while the queue plays from it still, the target being next.
    q.user.insert(0, target);
    retire(s, queue);
    let q = s.queues.of_mut(queue);
    let target = q.user.remove(0);
    q.current = Some(target.clone());
    for item in passed.iter().filter(|item| !item.known.replay) {
        join_again(s, queue, item);
    }
    end_walk(s, None);
    s.active = queue;
    s.queues.of_mut(queue).start(target);
    turn.done()
}

/// `entry`, which played before and has a new id, plays again. What it leaves waits for the way forward. Cut short, it
/// waits with the rest of what it came with, and goes on where it was left.
pub fn gone_back(session: &Session, entry: Entry) -> Session {
    let mut turn = Turn::of(session);
    turn.known.insert(entry.id().to_string(), entry.clone());
    let s = &mut turn.s;
    let home = s.queues.of_mut(entry.queue);
    let waits = home.rest().find(|item| {
        // Of a play that only an answer listed, nobody says what it came with.
        let is_its = entry.item.group.is_none() || item.is_with(&entry.item);
        let is_part = item.named.chapter.is_some() || item.known.position.is_some();
        item.known.walk.is_none() && !item.paused && is_part && is_its && item.is_same(&entry.item)
    });
    let waits = waits.cloned();
    if let Some(waits) = &waits {
        home.retain(|item| item.id() != waits.id());
    }
    let lowest = lowest_walk(s);
    let left = s.queues.of_mut(s.active);
    if let Some(mut item) = left.parked() {
        // It no longer waits only by Repeat.
        item.named.again = None;
        item.known.walk = Some(lowest.map_or(0, |lowest| lowest - 1));
        left.user.insert(0, item);
    }
    let mut item = entry.item;
    let q = s.queues.of(entry.queue);
    // It is one of what it came with for as long as the queue has more of that.
    let group = item.group.take().filter(|group| q.from() == Some(group) || q.has_of(Some(group)));
    let named = Named { again: None, ..item.named };
    let position = waits.and_then(|waits| waits.known.position);
    item = Item { group, known: Known { replay: true, position, ..Known::default() }, named, ..item };
    land(s, entry.queue, item);
    settle(s);
    turn.done()
}

/// The book that plays gone back to an earlier chapter, `ms` from the book's start. `chapters` are that one, under its
/// new id, and all after it up to the one it leaves. Those wait after it again, behind what was put next, but for one
/// that is queued still. After a Clear none of them waits. A seek is no play, so nothing is heard or passed over by it.
/// None when no such chapter plays.
pub fn went_back(session: &Session, mut chapters: Vec<Entry>, ms: u64, now: i64) -> Option<Session> {
    let mut turn = Turn::of(session);
    let style = turn.s.style;
    let lowest = lowest_walk(&turn.s);
    let queue = turn.s.active;
    let left = turn.q(queue).current.clone()?;
    let last = chapters.pop().filter(|last| last.item.is_same(&left) && !chapters.is_empty())?;
    let target = chapters.remove(0);
    let q = turn.q(queue);
    chapters.retain(|entry| !is_queued(q, &left, &entry.item));
    let of_it = |item: &Item| Item { group: left.group.clone(), ..item.clone() };
    let mut waiting: Vec<Item> = chapters.iter().map(|entry| of_it(&entry.item)).collect();
    let named = Named { again: None, ..left.named.clone() };
    waiting.push(Item { asked: None, called: false, paused: false, back: false, known: Known::default(), named, ..left.clone() });
    if q.cleared {
        waiting.clear();
    }
    if let Some(lowest) = lowest {
        // What was put next since the Back stays right after what plays.
        let is_next = |item: &&Item| item.known.walk.is_some() && item.asked == Some(Put::Next);
        let next = q.user.iter().take_while(is_next).count();
        let mut before: Vec<Item> = q.user.drain(..next).collect();
        before.append(&mut waiting);
        q.put_in(List::User, 0, ahead_of_walk(before, lowest));
    } else {
        put_rest(q, style, &left, waiting);
    }
    q.current = Some(of_it(&target.item));
    q.position = Some(Position { ms, taken_at: now });
    for entry in chapters.into_iter().chain([target]) {
        turn.known.insert(entry.id().to_string(), entry);
    }
    // It was in the middle of the one it left, which plays from its start when its turn comes.
    turn.known.insert(left.id().to_string(), last);
    Some(turn.done())
}

/// The book that plays, all of whose chapters are `chapters`, gone on to the one with index `to`, at its start. A seek is
/// no play: those passed over neither play nor count as passed over, and nothing put next or added moves. With nothing
/// of the book queued any more, what follows in it is queued again, but in a mix's turn, which is the one chapter, or
/// after a Clear. A chapter that is queued keeps its id. None when no earlier chapter plays.
pub fn went_on(session: &Session, chapters: Vec<Entry>, to: usize) -> Option<Session> {
    let left = session.queues.spoken.current.clone().filter(|_| session.active == QueueType::Spoken)?;
    let from = chapters.iter().position(|entry| entry.item.is_same(&left)).filter(|from| *from < to)?;
    let target = chapters.get(to)?;
    let plays_alone = session.queues.spoken.cleared || session.queues.spoken.is_on_turn();
    let mut turn = Turn::of(session);
    let style = turn.s.style;
    retire(&mut turn.s, QueueType::Spoken);
    let q = turn.q(QueueType::Spoken);
    let is_its = |item: &Item| item.is_with(&left) && item.named.media == left.named.media;
    let is_passed = |item: &Item| is_its(item) && chapters[from + 1..=to].iter().any(|entry| entry.item.is_same(item));
    // What is not shown may be of it.
    let has_more = q.more.all() > 0 || q.rest().any(is_its);
    let found = q.rest().find(|item| is_passed(item) && item.is_same(&target.item)).cloned();
    let of_it = |item: &Item| Item { group: left.group.clone(), ..item.clone() };
    let mut on = found.unwrap_or_else(|| of_it(&target.item));
    on.known.position = None;
    take_out(&mut turn.s, QueueType::Spoken, is_passed);
    let q = turn.q(QueueType::Spoken);
    q.start(on);
    if !has_more && !plays_alone {
        let rest: Vec<Item> = chapters[to + 1..].iter().map(|entry| of_it(&entry.item)).collect();
        let rest = rest.into_iter().filter(|item| !is_queued(q, &left, item)).collect();
        put_rest(q, style, &left, rest);
    }
    for entry in chapters {
        turn.known.entry(entry.id().to_string()).or_insert(entry);
    }
    settle(&mut turn.s);
    Some(turn.done())
}

/// Takes out the entries `ids`. A current item stays. None when no queue shows any of them.
pub fn removed(session: &Session, ids: &[String]) -> Option<Session> {
    let gone: HashSet<&str> = ids.iter().map(String::as_str).collect();
    if !QUEUES.iter().any(|queue| session.queues.of(*queue).rest().any(|item| gone.contains(item.id()))) {
        return None;
    }
    let mut turn = Turn::of(session);
    for queue in QUEUES {
        take_out(&mut turn.s, queue, |item| gone.contains(item.id()));
    }
    settle(&mut turn.s);
    Some(turn.done())
}

/// Empties what follows `queue`'s current item, and what would follow by itself. The one it was paused on, waiting
/// behind what was put next there, is its current one again. With the queue that plays, what was to play after it in the
/// other one waits there, behind what that was paused on.
pub fn cleared(session: &Session, queue: QueueType) -> Session {
    let mut turn = Turn::of(session);
    let is_paused = turn.s.active != queue;
    let q = turn.q(queue);
    let waits = q.rest().find(|item| item.paused).filter(|_| q.current.is_none() && is_paused).cloned();
    q.more = More::default();
    take_out(&mut turn.s, queue, |_| true);
    let q = turn.q(queue);
    q.context = None;
    q.user.extend(waits);
    (q.cleared, q.going) = (true, None);
    turn.picks.retain(|pick| pick.queue != queue);
    let s = &mut turn.s;
    if !is_paused {
        end_walk(s, None);
        s.switch_after_current = None;
        uncall(s, queue.other());
        s.queues.of_mut(queue.other()).resume_paused();
    }
    settle(s);
    turn.done()
}

/// What the spoken queue is on is played there. After a Clear the rest of its book, all of whose chapters are
/// `chapters`, is queued again.
pub fn played_on(session: &Session, mut chapters: Vec<Entry>) -> Session {
    if !session.queues.spoken.cleared {
        return session.clone();
    }
    let mut turn = Turn::of(session);
    let style = turn.s.style;
    let q = turn.q(QueueType::Spoken);
    q.goes_on_again();
    if let Some(on) = q.current.clone().filter(|on| on.named.chapter.is_some()) {
        let at = chapters.iter().position(|entry| entry.item.is_same(&on));
        let mut rest = at.map(|at| chapters.split_off(at + 1)).unwrap_or_default();
        rest.retain(|entry| !is_queued(q, &on, &entry.item));
        let of_it = |entry: &Entry| Item { group: on.group.clone(), ..entry.item.clone() };
        put_rest(q, style, &on, rest.iter().map(of_it).collect());
        turn.known.extend(rest.into_iter().map(|entry| (entry.id().to_string(), entry)));
    }
    turn.done()
}

fn take_out(s: &mut Session, queue: QueueType, gone: impl Fn(&Item) -> bool) {
    let put_next = |q: &Queue| q.user.first().is_some_and(|item| item.asked == Some(Put::Next));
    let q = s.queues.of_mut(queue);
    let had_next = put_next(q);
    q.retain(|item| !gone(item));
    let is_empty = q.current.is_none() && q.is_over();
    // With all that was put next there gone, only what it was paused on is left in front.
    let none_next = had_next && !put_next(q);
    s.switch_after_current.take_if(|to| *to == queue && (is_empty || none_next));
}

/// The entry `id` right before `before` in its queue, or last with none. It is asked for as what it stands before was,
/// or as it was while it is among what it came with, outside which it is a single one from then on. None when its queue
/// does not show both.
pub fn moved(session: &Session, id: &str, before: Option<&str>) -> Option<Session> {
    let mut turn = Turn::of(session);
    let style = turn.s.style;
    let queue = QUEUES.into_iter().find(|queue| session.queues.of(*queue).holds(id))?;
    if before == Some(id) {
        return Some(session.clone());
    }
    let q = turn.q(queue);
    let holding = |q: &Queue, id: &str| q.lists().find(|list| q.list(*list).iter().any(|item| item.id() == id));
    let into = match before {
        Some(before) => holding(q, before)?,
        None => q.lists().rfind(|list| !q.list(*list).is_empty() || q.hidden(*list) > 0)?,
    };
    let from = q.list_mut(holding(q, id)?);
    let mut item = from.remove(from.iter().position(|item| item.id() == id)?);
    item.known.place = None;
    let list = q.list(into);
    let at = before.map_or(list.len(), |before| list.iter().position(|item| item.id() == before).unwrap_or(list.len()));
    let beside = if before.is_some() { list.get(at) } else { list.last() }.cloned();
    let asked = beside.as_ref().and_then(|beside| beside.asked);
    // Among what waits to be called over, it is called over with it.
    item.called |= before.is_some() && beside.as_ref().is_some_and(|beside| beside.called);
    // The way forward is at the front: one moved on past the rest has left it.
    if into != List::User || !list[..at].iter().all(|item| item.known.walk.is_some()) {
        item.known.walk = None;
    } else if let Some(next) = beside.and_then(|beside| beside.known.walk).filter(|_| before.is_some()) {
        if item.known.walk != Some(0) {
            // It plays right before that one, after all that goes before that in either queue.
            for queue in QUEUES {
                let walks = turn.s.queues.of_mut(queue).user.iter_mut().filter_map(|item| item.known.walk.as_mut());
                walks.filter(|walk| **walk < next).for_each(|walk| *walk -= 1);
            }
            item.known.walk = Some(next - 1);
        }
    }
    let q = turn.q(queue);
    if !is_among_its_own(style, q, into, at, item.group.as_ref()) {
        item.group = None;
    }
    if asked.is_some() || item.group.is_none() {
        item.asked = asked;
    }
    match before {
        Some(_) => q.put_in(into, at, vec![item]),
        None => q.put_behind(into, None, vec![item]),
    }
    settle(&mut turn.s);
    Some(turn.done())
}

/// Whether an entry put in `list` at `at` is still among the rest of `group`, the thing it came with.
fn is_among_its_own(style: Style, q: &Queue, list: List, at: usize, group: Option<&String>) -> bool {
    if group.is_none() {
        return false;
    }
    let own = if group == q.from() && style != Style::Youtube { List::Context } else { List::User };
    if list == List::Context && own == List::Context {
        return true;
    }
    let its = |item: &Item| item.group.as_ref() == group;
    let all = q.list(list);
    let before = match at {
        0 => list == own && q.current.as_ref().is_some_and(its),
        _ => all.get(at - 1).is_some_and(its),
    };
    before || all.get(at).is_some_and(its) || (all[..at].iter().any(its) && all[at..].iter().any(its))
}

/// Music's shuffle turned on. What follows its current item is put in the order `order` has, or one by chance, but for
/// the way forward after a Back and, in Auralis style, for what a person added.
pub fn shuffled(session: &Session, order: Option<&[String]>, luck: &mut dyn Luck) -> Session {
    if is_shuffled(session) && order.is_none() {
        return session.clone();
    }
    rearranged(session, Some((order, luck)))
}

/// Music's shuffle turned off. What was shuffled here is in its order again, in the slots it holds.
pub fn in_order(session: &Session) -> Session {
    if !is_shuffled(session) {
        return session.clone();
    }
    rearranged(session, None)
}

fn rearranged(session: &Session, mut mix: Option<(Option<&[String]>, &mut dyn Luck)>) -> Session {
    let on = mix.is_some();
    let mut turn = Turn::of(session);
    let from = music_group(session).map(|group| group.id.clone());
    let is_own = music_group(session).is_none_or(|group| group.from.is_none());
    let is_auralis = turn.s.style == Style::Auralis;
    let mut groups: HashSet<Option<String>> = HashSet::from([from.clone()]);
    let music = turn.q(QueueType::Music);
    for list in music.lists().collect::<Vec<_>>() {
        let moves = |item: &Item| match (is_auralis, on) {
            (false, _) => true,
            // Only what came with Play is shuffled.
            (true, true) if list == List::Context => item.group == from,
            (true, true) => {
                list == List::User && item.group.is_none() && item.asked.is_none() && item.known.position.is_none()
            }
            // A shuffled album lined up keeps its order till it is played from.
            (true, false) => list != List::Line || item.group.is_none(),
        };
        let list = music.list_mut(list);
        groups.extend(list.iter().filter(|item| moves(item)).map(|item| item.group.clone()));
        in_place(list, moves);
        if let Some((order, luck)) = &mut mix {
            out_of_place(list, moves, *order, *luck);
        }
    }
    music.groups.iter_mut().filter(|group| groups.contains(&Some(group.id.clone()))).for_each(|g| g.shuffled = on);
    if is_own {
        turn.s.own_shuffle = on;
    }
    turn.done()
}

/// Puts the entries a shuffle moved, of those that `moves`, back in their order, in the slots they hold.
fn in_place(list: &mut [Item], moves: impl Fn(&Item) -> bool) {
    let slots: Vec<usize> = (0..list.len()).filter(|at| list[*at].known.place.is_some() && moves(&list[*at])).collect();
    let mut back: Vec<Item> = slots.iter().map(|at| list[*at].clone()).collect();
    back.sort_by_key(|item| item.known.place);
    for (at, mut item) in slots.into_iter().zip(back) {
        // A turn on the way forward goes with where an entry stands.
        (item.known.place, item.known.walk) = (None, list[at].known.walk);
        list[at] = item;
    }
}

fn out_of_place(list: &mut [Item], moves: impl Fn(&Item) -> bool, order: Option<&[String]>, luck: &mut dyn Luck) {
    let slots: Vec<usize> = (0..list.len()).filter(|at| list[*at].known.walk.is_none() && moves(&list[*at])).collect();
    let mut mixed: Vec<Item> = slots.iter().map(|at| list[*at].clone()).collect();
    mixed.iter_mut().zip(0..).for_each(|(item, place)| item.known.place = Some(place));
    by_chance(&mut mixed, luck);
    if let Some(order) = order {
        let at: HashMap<&str, usize> = order.iter().enumerate().map(|(at, id)| (id.as_str(), at)).collect();
        mixed.sort_by_key(|item| at.get(item.id()).copied().unwrap_or(order.len()));
    }
    for (at, item) in slots.into_iter().zip(mixed) {
        list[at] = item;
    }
}

/// `speed` kept for all that is known of its book or show.
pub fn at_speed(session: &Session, speed: &Speed) -> Session {
    let mut to = session.clone();
    let currents = [&mut to.currents.music, &mut to.currents.spoken].into_iter().flatten();
    currents.chain(&mut to.upcoming).for_each(|entry| set_speed(&mut entry.speed, speed));
    to
}

/// Makes `now` the new `speed` where that is of the same book or show.
pub fn set_speed(now: &mut Option<Speed>, speed: &Speed) {
    now.iter_mut().filter(|now| now.of == speed.of).for_each(|now| now.rate = speed.rate);
}

/// Music's repeat set. A queue that stops going round loses what waits there only by it.
pub fn repeated(session: &Session, mode: Repeat) -> Session {
    if mode == session.repeat {
        return session.clone();
    }
    let mut turn = Turn::of(session);
    if session.repeat == Repeat::Queue {
        let music = turn.q(QueueType::Music);
        music.retain(|item| item.named.again.is_none());
        music.current.iter_mut().for_each(|item| item.named.again = None);
    }
    turn.s.repeat = mode;
    turn.done()
}

/// Music plays the song of `radio`, which keeps it going from then on, as the server has it: what it played from gives
/// way, but for Spotify style, where the rest of that plays first. While all of it repeated, nothing else would follow.
pub fn on_radio(session: &Session, radio: Origin) -> Session {
    let once = if session.repeat == Repeat::Queue { repeated(session, Repeat::Off) } else { session.clone() };
    let mut turn = Turn::of(&once);
    let style = turn.s.style;
    let q = turn.q(QueueType::Music);
    q.goes_on_again();
    q.going = Some(radio);
    if style != Style::Spotify {
        let plays = q.current.as_ref().and_then(|item| item.group.clone());
        q.give_way(&q.played_from(style, plays));
        q.context = None;
    }
    turn.picks.clear();
    turn.done()
}

/// The controls drive `queue` from now on. The other is paused and keeps its current item. A queue without one starts
/// on its next, and with nothing left on a pick.
pub fn switched(session: &Session, queue: QueueType) -> Session {
    if queue == session.active {
        return session.clone();
    }
    let mut turn = Turn::of(session);
    let Turn { s, picks, .. } = &mut turn;
    end_walk(s, None);
    s.switch_after_current = None;
    // It comes back as it was left: what was put next there since plays after the item it was paused on.
    s.queues.of_mut(queue).resume_paused();
    play(s, queue, picks);
    turn.done()
}

/// The entry `id` right after `after`, in the list that is in, though another begins there. Answers what is moved right
/// before what, one after the other, and the session that makes.
pub fn moved_behind(session: &Session, id: &str, after: &str) -> Option<([(String, String); 2], Session)> {
    if id == after {
        return None;
    }
    let to = moved(&moved(session, id, Some(after))?, after, Some(id))?;
    Some(([(id.into(), after.into()), (after.into(), id.into())], to))
}

/// `block` put in by the command `id`, made at `now`. Its entries have the ids they go under, but for one that another
/// entry has already.
pub fn added(session: &Session, how: How, id: &str, block: Block, now: i64, luck: &mut dyn Luck) -> Session {
    let Some(first) = block.things.iter().find_map(|thing| thing.entries.first()) else { return session.clone() };
    let queue = first.queue;
    // The plain button of a song on its album's page is the song's.
    let button = match block.start {
        Start::Tapped(_) if queue == QueueType::Music => Kind::Song,
        Start::Tapped(_) => Kind::Episode,
        _ => block.kind,
    };
    let action = action_of(session, how, button);
    let is_lone = matches!(&block.things[..], [thing] if thing.whole.is_none() || block.kind == Kind::Book);
    if queue == QueueType::Spoken && action == Action::Now && is_lone && !matches!(block.start, Start::Tapped(_)) {
        return played_alone(session, how, id, block, now, luck);
    }
    enter(session, how, action, id, block, luck)
}

/// A lone book or episode played now, from its place in it. The entry its queue is on already plays on, and another
/// chapter of that book is a seek. Else its chapters queued before give way to those played now.
fn played_alone(
    session: &Session,
    how: How,
    id: &str,
    mut block: Block,
    now: i64,
    luck: &mut dyn Luck,
) -> Session {
    let entries = &block.things[0].entries;
    let media: Media = entries[0].item.named.media.clone();
    let on = session.queues.spoken.current.as_ref();
    let on = on.and_then(|current| entries.iter().position(|entry| entry.item.is_same(current)));
    // Each chapter starts at its own place in the book.
    let at = block.at.map(|at| entries.iter().rposition(|e| e.start_at * 1000.0 <= at as f64).unwrap_or(0));
    let index = at.or(on).unwrap_or(0);
    let (from, on_page, place) = (block.from.clone(), block.on_page, block.at);
    let played = if let Some(on) = on {
        let there = played_on(&switched(session, QueueType::Spoken), entries.clone());
        let mut chapters = entries.clone();
        let sought = match index.cmp(&on) {
            Ordering::Less => {
                let ms = place.unwrap_or(0);
                went_back(&there, chapters.drain(index..=on).collect(), ms, now)
            }
            Ordering::Equal => None,
            Ordering::Greater => went_on(&there, chapters, index),
        };
        sought.unwrap_or(there)
    } else {
        let is_chapter = |item: &&Item| item.named.media == media && item.named.chapter.is_some();
        let gone: Vec<String> =
            session.queues.spoken.rest().filter(is_chapter).map(|item| item.id().to_string()).collect();
        let without = removed(session, &gone);
        block.start = Start::Tapped(index);
        enter(without.as_ref().unwrap_or(session), how, Action::Now, id, block, luck)
    };
    let mut turn = Turn::of(&played);
    if let Some(show) = from.filter(|from| from.kind == OriginKind::Show) {
        go_on_with(&mut turn.s, show, on_page, how);
    }
    if let Some(ms) = place {
        turn.q(QueueType::Spoken).position = Some(Position { ms, taken_at: now });
    }
    turn.done()
}

/// An episode of `show` was played now. From its page, the show keeps the queue going from then on, and what it played
/// from gives way, as `enter` has it, also when the episode played already. From elsewhere, only where nothing keeps it
/// going yet. The two older styles have no such layer.
fn go_on_with(s: &mut Session, show: Origin, on_page: bool, how: How) {
    let style = s.style;
    let is_auralis = style == Style::Auralis;
    let queue = &mut s.queues.spoken;
    if !is_auralis {
        queue.going = None;
    } else if on_page || queue.going.is_none() {
        queue.going = Some(show);
    }
    if on_page && replaces(style, how) {
        let plays = queue.current.as_ref().and_then(|item| item.group.clone());
        queue.give_way(&queue.played_from(style, plays));
        queue.context.take_if(|_| is_auralis);
    }
}

/// Whether a whole thing that plays now by the button `how` takes the place of what its queue played from. What is put
/// next or last, and plays now as nothing else did, does so only in Auralis style.
fn replaces(style: Style, how: How) -> bool {
    match style {
        Style::Youtube => how == How::Now,
        Style::Spotify => false,
        Style::Auralis => true,
    }
}

/// `how` is the button, and `action` what it comes to.
fn enter(session: &Session, how: How, action: Action, id: &str, block: Block, luck: &mut dyn Luck) -> Session {
    let mut turn = Turn::of(session);
    let Block { mut things, mut from, start, .. } = block;
    if let (Start::Tapped(at), true) = (start, action != Action::Now) {
        // Put next or last, it is a single one, wherever it was tapped.
        let tapped = things.into_iter().flat_map(|thing| thing.entries).nth(at);
        things = tapped.into_iter().map(|e| Thing { entries: vec![e], whole: None, shuffled: false }).collect();
        from = None;
    }
    let Some(queue) = things.iter().find_map(|thing| thing.entries.first()).map(|first| first.queue) else {
        return session.clone();
    };
    let style = turn.s.style;
    let count: usize = things.iter().map(|thing| thing.entries.len()).sum();
    // Several loose ones at once are one whole thing, with no name.
    let is_unnamed = count > 1 && things.iter().all(|thing| thing.whole.is_none());
    let things: Vec<(Vec<Entry>, Option<Group>)> = if is_unnamed {
        let shuffled = queue == QueueType::Music && mixes_loose(&turn.s, action);
        let entries = things.into_iter().flat_map(|thing| thing.entries).collect();
        vec![(entries, Some(Group { id: group_id(id, 0), from: None, shuffled }))]
    } else {
        let mut brought = 0..;
        let its = |Thing { entries, whole, shuffled }| {
            let group = whole.map(|from| Group { id: group_id(id, brought.next().unwrap_or(0)), from: Some(from), shuffled });
            (entries, group)
        };
        things.into_iter().map(its).collect()
    };
    let is_whole = matches!(&things[..], [(_, Some(_))]);
    let asked = match action {
        Action::Now => None,
        Action::Next => Some(Put::Next),
        Action::End => Some(Put::Last),
    };
    let is_here = queue == turn.s.active && walk_home(&turn.s).is_none_or(|home| home == queue);
    let called = action == Action::End && !is_here;

    // The entries take their ids and their groups.
    let mut held: HashSet<String> = QUEUES
        .iter()
        .flat_map(|queue| turn.s.queues.of(*queue).current.iter().chain(turn.s.queues.of(*queue).rest()))
        .map(|item| item.id().to_string())
        .collect();
    let mut groups: Vec<Group> = Vec::new();
    let mut laid: Vec<Laid> = Vec::new();
    for (entries, group) in things {
        let its = group.as_ref().map(|group| group.id.clone());
        let mut items = Vec::new();
        for mut entry in entries {
            if !held.insert(entry.id().to_string()) {
                entry.item.named.item_id = luck.new_id();
            }
            (entry.item.group, entry.item.asked, entry.item.called) = (its.clone(), asked, called);
            items.push(entry.item.clone());
            turn.known.insert(entry.id().to_string(), entry);
        }
        laid.push(Laid { items, mixed: group.as_ref().is_some_and(|group| group.shuffled) });
        groups.extend(group);
    }

    if action != Action::Now {
        turn.q(queue).goes_on_again();
        let items = laid_out(laid, luck);
        let (list, at) = placement(style, action, !groups.is_empty());
        turn.q(queue).groups.extend(groups);
        if action == Action::Next && (queue != turn.s.active || list == List::User) {
            put_next(&mut turn.s, queue, items);
        } else {
            let q = turn.q(queue);
            let list = if list == List::Context && q.context.is_none() { List::User } else { list };
            q.put_at(list, at, items);
            if called {
                turn.s.switch_at_end = Some(queue);
            }
        }
        return turn.done();
    }

    // The picks followed what was there before.
    turn.picks.clear();
    let cut_short = if queue == QueueType::Spoken { turn.cut_short() } else { vec![] };
    let s = &mut turn.s;
    let plays = s.queues.of(queue).current.as_ref().and_then(|item| item.group.clone());
    retire(s, queue);
    end_walk(s, Some(queue));
    let q = s.queues.of_mut(queue);
    q.goes_on_again();
    if queue == QueueType::Music && how == How::Now && style != Style::Auralis {
        // The two older styles have no layer in which a radio could wait.
        q.going = None;
    }
    let (list, _) = placement(style, Action::Now, is_whole);
    let replaces = is_whole && replaces(style, how);
    if replaces || list == List::Context {
        // What only Repeat brought back there is no part of what plays now.
        q.user.retain(|item| item.named.again.is_none());
    }
    if replaces {
        q.give_way(&q.played_from(style, plays));
    }
    come_back(q, cut_short);
    note_playing_from(q, from, groups, is_whole, id);

    let mut playing = laid;
    let (index, leaves_out) = match start {
        Start::Any => (None, false),
        Start::At(at) => (Some(at), false),
        Start::Tapped(at) => (Some(at), true),
    };
    // The thing that the first to play is in, and where in it.
    let (mut on, mut at) = (0, index.unwrap_or(0).min(count - 1));
    while at >= playing[on].items.len() {
        at -= playing[on].items.len();
        on += 1;
    }
    if index.is_none() && playing[on].mixed {
        at = luck.below(playing[on].items.len());
    }
    let mut passed: Vec<Item> = playing.drain(..on).flat_map(|laid| laid.items).collect();
    let Laid { mut items, mixed } = playing.remove(0);
    let rest = if mixed {
        let first = items.remove(at);
        let q = s.queues.of_mut(queue);
        q.start(first);
        items
    } else {
        let rest = items.split_off(at + 1);
        let q = s.queues.of_mut(queue);
        if let Some(first) = items.pop() {
            q.start(first);
        }
        passed.append(&mut items);
        rest
    };
    playing.insert(0, Laid { items: rest, mixed });

    let rest = laid_out(playing, luck);
    s.queues.of_mut(queue).put_in(list, 0, rest);
    if !leaves_out {
        for item in &passed {
            join_again(s, queue, item);
        }
    }
    s.active = queue;
    s.switch_after_current.take_if(|to| *to == queue);
    uncall(s, queue);
    turn.done()
}

/// Notes what a play now plays `from`, and the `groups` its entries came as: the one, when they are a whole thing. A
/// single thing changes that only once nothing of it is left.
fn note_playing_from(q: &mut Queue, from: Option<Origin>, groups: Vec<Group>, is_whole: bool, id: &str) {
    let whole = groups.first().filter(|_| is_whole).map(|group| group.id.clone());
    let is_left = q.context.as_ref().is_some_and(|context| !context.items.is_empty()) || q.more.context > 0;
    let waits = q.from().is_some_and(|from| q.rest().any(|item| item.group.as_ref() == Some(from)));
    q.groups.extend(groups);
    if whole.is_none() && from.is_none() {
        if !is_left && !waits {
            q.context = None;
        }
        return;
    }
    if whole.is_none() && is_left {
        return;
    }
    let group = whole.unwrap_or_else(|| {
        let group = Group { id: group_id(id, 0), from: from.clone(), shuffled: false };
        q.groups.push(group);
        group_id(id, 0)
    });
    let items = q.context.take().map(|context| context.items).unwrap_or_default();
    q.context = Some(Context { group, from, items });
}

/// Puts `items` next in `queue`, right after what plays. In Auralis style they follow those put next there before.
fn put_next(s: &mut Session, queue: QueueType, items: Vec<Item>) {
    let is_auralis = s.style == Style::Auralis;
    let lowest = lowest_walk(s);
    let is_active = queue == s.active;
    let follows = s.switch_after_current == Some(queue);
    let q = s.queues.of_mut(queue);
    if let Some(lowest) = lowest {
        // They play right after the current item, ahead of the rest of the way forward.
        let is_next = |item: &Item| item.asked == Some(Put::Next) && item.known.walk.is_some();
        let next = if is_auralis { q.user.iter().take_while(|item| is_next(item)).count() } else { 0 };
        let mut before: Vec<Item> = q.user.drain(..next).collect();
        join(&mut before, items);
        q.put_in(List::User, 0, ahead_of_walk(before, lowest));
    } else if is_active {
        let (_, at) = placement(s.style, Action::Next, false);
        q.put_at(List::User, at, items);
    } else {
        // What that queue was paused on waits right after them, with its place.
        if let Some(item) = q.parked() {
            q.user.insert(0, Item { paused: true, ..item });
        }
        q.put_at(List::User, if is_auralis && follows { Spot::AfterNext } else { Spot::First }, items);
        s.switch_after_current = Some(queue);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{Value, json};

    use super::super::line::tests::{pick, session_of, song, spoken, with_spoken};
    use super::super::line::{Added, Command, OfKind, Told};
    use super::*;

    /// Chance that always has the first of them, so that a list by chance is one that moved on by one.
    #[derive(Default)]
    struct Fixed(usize);

    impl Luck for Fixed {
        fn new_id(&mut self) -> String {
            self.0 += 1;
            format!("new{}", self.0)
        }
        fn below(&mut self, _n: usize) -> usize {
            0
        }
    }

    // ── What the server's engine does with each command ─────────────────────

    /// Everything of `fixtures/queue-cases.json`, whose form Auralis's `schema/README.md` describes. There,
    /// `scripts/auralis-queue-cases.js` wrote what comes up again by a name.
    pub(in crate::auralis) struct Cases {
        things: Vec<Value>,
        starts: Value,
        pub(in crate::auralis) cases: Vec<Value>,
    }

    pub(in crate::auralis) fn cases() -> Cases {
        fn meant(value: &mut Value, shared: &[Value]) {
            match value {
                Value::String(name) => {
                    let at = name.strip_prefix('#').and_then(|at| at.parse::<usize>().ok());
                    if let Some(at) = at {
                        *value = shared[at].clone();
                    }
                }
                Value::Array(all) => all.iter_mut().for_each(|one| meant(one, shared)),
                Value::Object(all) => all.values_mut().for_each(|one| meant(one, shared)),
                _ => {}
            }
        }
        let mut file: Value = serde_json::from_str(include_str!("fixtures/queue-cases.json")).unwrap();
        let mut shared: Vec<Value> = Vec::new();
        for mut one in file["shared"].as_array().unwrap().clone() {
            meant(&mut one, &shared);
            shared.push(one);
        }
        let (mut starts, mut cases) = (file["starts"].take(), file["cases"].take());
        meant(&mut starts, &shared);
        meant(&mut cases, &shared);
        let list = |value: &Value| value.as_array().unwrap().clone();
        Cases { things: list(&file["things"]), starts, cases: list(&cases) }
    }

    /// A session as an answer has it, from one of the cases.
    fn session(of: &Value) -> Session {
        let labelled = |item: &Value| {
            let mut item = item.clone();
            let label = json!({ "title": item["ref"]["id"], "sub": null, "duration": null });
            item.as_object_mut().unwrap().extend(label.as_object().unwrap().clone());
            item
        };
        let mut queues = of["queues"].clone();
        let mut known: HashMap<String, Value> = HashMap::new();
        for (name, queue) in queues.as_object_mut().unwrap() {
            (queue["position"], queue["played"]) = (Value::Null, json!([]));
            let context = queue["context"].take();
            let lists = [json!([queue["current"]]), queue["user"].clone(), context["items"].clone(), queue["line"].clone()];
            let [current, user, items, line] = lists.map(|list| {
                let list = list.as_array().into_iter().flatten().filter(|item| !item.is_null()).map(labelled);
                list.collect::<Vec<Value>>()
            });
            for item in [&current, &user, &items, &line].into_iter().flatten() {
                let mut entry = item.clone();
                let more = json!({ "queue": name, "art": null, "autoplay": false, "startAt": 0, "tracks": null });
                entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                known.insert(item["itemId"].as_str().unwrap().into(), entry);
            }
            queue["current"] = current.first().cloned().unwrap_or_default();
            (queue["user"], queue["line"]) = (json!(user), json!(line));
            if !context.is_null() {
                queue["context"] = json!({ "group": context["group"], "from": context["from"], "items": items });
            }
        }
        let mut upcoming: Vec<Value> = Vec::new();
        for id in of["upcoming"].as_array().unwrap() {
            // What a long list hides plays too, and an answer says how.
            let hidden = json!({ "itemId": id, "ref": { "source": "x", "id": "hidden" }, "title": "", "sub": null,
                "duration": null, "queue": "music", "art": null, "autoplay": false, "startAt": 0, "tracks": null });
            upcoming.push(known.get(id.as_str().unwrap()).cloned().unwrap_or(hidden));
        }
        for item in of["picks"].as_array().into_iter().flatten() {
            let mut entry = labelled(item);
            let more = json!({ "queue": "music", "art": null, "autoplay": true, "startAt": 0, "tracks": null });
            entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            upcoming.push(entry);
        }
        let mut whole = of.clone();
        (whole["person"], whole["rev"]) = (json!("kara"), json!(1));
        (whole["queues"], whole["upcoming"]) = (queues, json!(upcoming));
        serde_json::from_value(whole).unwrap()
    }

    /// What the command adds, as a player knows it from its pages.
    fn block_of(id: &str, told: &Told, things: &[Value]) -> (How, Block) {
        let Told::Add { refs, how, start, from, of, shuffle, .. } = told else { unreachable!() };
        let entry = |thing: &Value, entry: &Value| {
            let queue: QueueType = serde_json::from_value(thing["queue"].clone()).unwrap();
            let named: Named = serde_json::from_value(json!({
                "itemId": "", "ref": entry["ref"], "chapter": entry["chapter"],
            }))
            .unwrap();
            let start_at = entry["startMs"].as_f64().unwrap_or(0.0) / 1000.0;
            Entry { start_at, ..Entry::bare(Item::new(named, String::new(), None, None, None), queue) }
        };
        let entries = |thing: &Value| -> Vec<Entry> {
            thing["entries"].as_array().unwrap().iter().map(|one| entry(thing, one)).collect()
        };
        let by_ref = |media: &Media| things.iter().find(|thing| thing["ref"] == json!(media)).unwrap();
        let origin = |thing: &Value| -> Option<Origin> {
            let kind = match thing["kind"].as_str().unwrap() {
                "song" => return None,
                "episode" => {
                    let show: Media = serde_json::from_value(thing["show"].clone()).unwrap();
                    let title = by_ref(&show)["title"].clone();
                    return Some(serde_json::from_value(json!({ "kind": "show", "ref": show, "title": title })).unwrap());
                }
                "list" => "playlist",
                kind => kind,
            };
            let mut from = json!({ "kind": kind, "title": thing["title"], "ref": thing["ref"], "list": thing["list"] });
            from.as_object_mut().unwrap().retain(|_, value| !value.is_null());
            Some(serde_json::from_value(from).unwrap())
        };
        let kind_of = |thing: &Value| match (thing["kind"].as_str().unwrap(), thing["queue"].as_str().unwrap()) {
            ("song", _) => Kind::Song,
            ("album", _) | ("list", "music") => Kind::Album,
            ("book", _) => Kind::Book,
            _ => Kind::Episode,
        };
        let is_whole = |thing: &Value| ["album", "list", "book"].contains(&thing["kind"].as_str().unwrap());
        let mixed = shuffle.unwrap_or(false);
        let named = |mut block: Block| {
            let mut all: Vec<&mut Entry> = block.things.iter_mut().flat_map(|thing| &mut thing.entries).collect();
            let ids = entry_ids(id, all.iter().map(|entry| &entry.item.named));
            all.iter_mut().zip(ids).for_each(|(entry, id)| entry.item.named.item_id = id);
            block
        };

        let page = of.as_ref().map(|of| {
            let is_it = |thing: &&Value| match &of.list {
                Some(list) => thing["list"] == json!(list),
                None => thing["ref"] == json!(of.media),
            };
            things.iter().find(is_it).unwrap()
        });
        let tapped = refs.first().filter(|first| page.is_none_or(|page| page["ref"] != json!(first.media)));
        if let (Some(page), Some(of)) = (page.filter(|page| is_whole(page)), of) {
            let mut all = entries(page);
            let at = tapped.map(|tapped| {
                let is_it = |entry: &Entry| entry.item.named.media == tapped.media;
                let there = of.at.filter(|at| all.get(*at).is_some_and(&is_it)).or_else(|| all.iter().position(&is_it));
                (there, tapped)
            });
            let start = match at {
                None => Some(Start::Any),
                Some((Some(at), _)) => Some(Start::Tapped(at)),
                // It is gone from there, and its place says where to go on.
                Some((None, tapped)) => of.at.map(|at| {
                    let at = at.min(all.len());
                    all.insert(at, entries(by_ref(&tapped.media)).remove(0));
                    Start::Tapped(at)
                }),
            };
            if let Some(start) = start {
                let block = Block::whole(kind_of(page), origin(page).unwrap(), all, mixed);
                return (*how, named(Block { start, ..block }));
            }
        }
        let added: Vec<&Value> = refs.iter().map(|added| by_ref(&added.media)).collect();
        let things = added.iter().map(|thing| Thing {
            entries: entries(thing),
            whole: origin(thing).filter(|_| is_whole(thing)),
            shuffled: mixed && is_whole(thing),
        });
        let kinds: HashSet<&str> = added.iter().map(|thing| thing["kind"].as_str().unwrap()).collect();
        let kind = match kind_of(added[0]) {
            kind if kinds.len() == 1 => kind,
            Kind::Song | Kind::Album => Kind::Album,
            _ => Kind::Book,
        };
        let before = |start: usize| added[..start].iter().map(|thing| entries(thing).len()).sum();
        let block = named(Block {
            kind,
            things: things.collect(),
            from: origin(added[0]).filter(|_| added.len() == 1),
            start: start.map_or(Start::Any, |start| Start::At(before(start))),
            at: *from,
            on_page: of.as_ref().is_some_and(|of| of.kind == OfKind::Show),
        });
        let mut block = block;
        let own = refs.iter().zip(&mut block.things).filter(|(_, thing)| thing.entries.len() == 1);
        own.for_each(|(added, thing)| {
            if let Some(id) = &added.item_id {
                thing.entries[0].item.named.item_id = id.clone();
            }
        });
        (*how, block)
    }

    /// The session after `command`, or None when the server drops it.
    fn told(s: &Session, command: &Command, start: &Value, things: &[Value]) -> Option<Session> {
        match &command.told {
            told @ Told::Add { .. } => {
                let (how, block) = block_of(&command.id, told, things);
                Some(added(s, how, &command.id, block, command.at, &mut Fixed::default()))
            }
            Told::Next => Some(gone_on(s).unwrap_or_else(|| {
                // It ends, and nothing follows.
                let mut turn = Turn::of(s);
                go_next(&mut turn.s, &mut vec![]);
                turn.done()
            })),
            Told::Back => {
                let before = start["played"].as_array().unwrap().iter().rfind(|play| play["skipped"] != json!(true));
                let Some(play) = before else { return Some(s.clone()) };
                let named = json!({ "itemId": command.id, "ref": play["ref"], "chapter": play["chapter"] });
                let item = Item::new(serde_json::from_value(named).unwrap(), String::new(), None, None, None);
                let queue = serde_json::from_value(play["queue"].clone()).unwrap();
                Some(gone_back(s, Entry::bare(item, queue)))
            }
            Told::Jump { item_id, again } => jumped(s, item_id, *again),
            Told::Started(named) => {
                let on = s.current().filter(|current| current.named.media == named.media);
                let goes_on = on.is_some_and(|current| current.named.chapter < named.chapter);
                let Some(to) = named.chapter.filter(|_| goes_on) else { return jumped(s, &named.item_id, named.again) };
                let refs = vec![Added { media: named.media.clone(), item_id: None }];
                let add = Told::Add { refs, how: How::Now, start: None, from: None, of: None, shuffle: None, listen: None };
                let mut chapters = block_of(&command.id, &add, things).1.things.remove(0).entries;
                chapters[to as usize].item.named = named.clone();
                went_on(s, chapters, to as usize)
            }
            Told::Remove { item_ids } => removed(s, item_ids),
            Told::Move { item_id, before } => moved(s, item_id, before.as_deref()),
            Told::Clear { queue } => Some(cleared(s, *queue)),
            Told::Switch { queue } => Some(switched(s, *queue)),
            Told::Shuffle { on: true, order } => Some(shuffled(s, order.as_deref(), &mut Fixed::default())),
            Told::Shuffle { on: false, .. } => Some(in_order(s)),
            Told::Repeat { mode } => Some(repeated(s, *mode)),
            Told::Position { .. } | Told::Speed(_) => unreachable!(),
        }
    }

    /// What a case says of a queue, of this one. With `back`, its current entry's group is the server's to know.
    fn shown(queue: &Queue, back: bool) -> Value {
        let item = |item: &Item| {
            let mut shown = serde_json::to_value(item).unwrap();
            let shown = shown.as_object_mut().unwrap();
            ["title", "sub", "duration", "known"].iter().for_each(|name| _ = shown.remove(*name));
            json!(shown)
        };
        let mut current = queue.current.as_ref().map(item).unwrap_or_default();
        if back {
            current.as_object_mut().map(|current| current.remove("group"));
        }
        let items = |list: &[Item]| list.iter().map(item).collect::<Vec<_>>();
        let context = queue.context.as_ref();
        json!({
            "cleared": queue.cleared.then_some(true),
            "current": current, "user": items(&queue.user), "line": items(&queue.line),
            "context": context.map(|c| json!({ "group": c.group, "from": c.from, "items": items(&c.items) })),
            "going": queue.going, "groups": queue.groups, "more": queue.more,
        })
    }

    /// What in `mine` is not as `theirs`, but for what the README leaves open.
    fn differs(mine: &Value, theirs: &Value, at: &str) -> Option<String> {
        let what = || Some(format!("{at}: {mine} is not {theirs}"));
        match (mine, theirs) {
            (Value::String(_), Value::String(id)) if id.starts_with("eeeeeeee") => None,
            (Value::Object(a), Value::Object(b)) => {
                let names: HashSet<&String> = a.keys().chain(b.keys()).collect();
                let nothing = Value::Null;
                let of = |all: &serde_json::Map<String, Value>, name: &String| all.get(name).unwrap_or(&nothing).clone();
                names.into_iter().find_map(|name| differs(&of(a, name), &of(b, name), &format!("{at}.{name}")))
            }
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                a.iter().zip(b).enumerate().find_map(|(n, (a, b))| differs(a, b, &format!("{at}[{n}]")))
            }
            _ if mine == theirs => None,
            _ => what(),
        }
    }

    /// Leaves of a cut list only what both know of it, and how many there are in all.
    fn even_out(mine: &mut Value, theirs: &mut Value) {
        let pairs = [("user", "user"), ("line", "line"), ("context", "context")];
        for (name, more) in pairs {
            let hidden = [&*mine, &*theirs].map(|queue| queue["more"][more].as_u64().unwrap());
            if hidden == [0, 0] {
                continue;
            }
            let list = |queue: &Value| {
                let list = if name == "context" { &queue["context"]["items"] } else { &queue[name] };
                list.as_array().cloned().unwrap_or_default()
            };
            let lists = [list(mine), list(theirs)];
            let least = lists[0].len().min(lists[1].len());
            for (queue, (list, hidden)) in [&mut *mine, &mut *theirs].into_iter().zip(lists.iter().zip(hidden)) {
                queue["more"][more] = json!(list.len() as u64 + hidden);
                let cut = json!(list[..least]);
                if name == "context" { queue["context"]["items"] = cut } else { queue[name] = cut }
            }
        }
    }

    /// Whether what plays next is not `theirs`, as far as it is known.
    fn differs_next(s: &Session, theirs: &Value) -> Option<String> {
        let mine: Vec<Value> = s.upcoming.iter().filter(|e| !e.autoplay).map(|e| json!(e.id())).collect();
        let mut theirs = theirs.as_array().unwrap().clone();
        if QUEUES.iter().any(|queue| s.queues.of(*queue).more.all() > 0) {
            theirs.truncate(mine.len());
        }
        differs(&json!(mine), &json!(theirs), "upcoming")
    }

    /// Where `after` is not as a case says, whose queues are those `before` it where it leaves them out.
    fn differences(after: &Session, then: &Value, before: &Value, is_back: bool) -> Vec<String> {
        let mut found = vec![differs_next(after, &then["upcoming"])];
        for field in ["style", "active", "switchAfterCurrent", "switchAtEnd", "shuffle", "repeat"] {
            found.push(differs(&serde_json::to_value(after).unwrap()[field], &then[field], field));
        }
        for (queue, word) in QUEUES.into_iter().zip(["music", "spoken"]) {
            let mut mine = shown(after.queues.of(queue), is_back);
            let mut theirs = then["queues"].get(word).unwrap_or(&before[word]).clone();
            if is_back {
                theirs["current"].as_object_mut().map(|current| current.remove("group"));
            }
            even_out(&mut mine, &mut theirs);
            for queue in [&mut mine, &mut theirs] {
                let entries = [&queue["user"], &queue["line"], &queue["context"]["items"]];
                let entries = entries.into_iter().filter_map(Value::as_array).flatten().chain([&queue["current"]]);
                let named = entries.map(|item| &item["group"]).chain([&queue["context"]["group"]]);
                let named: HashSet<String> = named.map(Value::to_string).collect();
                let is_cut = queue["more"] != json!({ "user": 0, "context": 0, "line": 0 });
                let groups = queue["groups"].as_array_mut().unwrap();
                groups.retain(|group| !is_cut || named.contains(&group["id"].to_string()));
                groups.sort_by_key(|group| group["id"].to_string());
            }
            found.push(differs(&mine, &theirs, word));
        }
        found.into_iter().flatten().collect()
    }

    #[test]
    fn a_command_is_written_as_the_server_reads_it() {
        for case in cases().cases {
            let command: Command = serde_json::from_value(case["command"].clone()).unwrap();
            assert_eq!(serde_json::to_value(command).unwrap(), case["command"], "{}", case["name"]);
        }
    }

    #[test]
    fn each_command_does_what_the_server_does() {
        let Cases { things, starts, cases } = cases();
        let mut wrong = Vec::new();
        for case in &cases {
            let name = case["name"].as_str().unwrap();
            let start = &starts[case["start"].as_str().unwrap()];
            let command: Command = serde_json::from_value(case["command"].clone()).unwrap();
            let before = received(session(start), None);
            if let Some(what) = differs_next(&before, &start["upcoming"]) {
                wrong.push(format!("{name}, as it begins: {what}"));
                continue;
            }
            let after = told(&before, &command, start, &things);
            if after.is_none() != (case["result"]["outcome"] == "dropped") {
                wrong.push(format!("{name}: {}", case["result"]));
                continue;
            }
            let is_back = command.told == Told::Back;
            let found = differences(&after.unwrap_or(before), &case["after"], &start["queues"], is_back);
            wrong.extend(found.into_iter().map(|what| format!("{name}: {what}")));
        }
        assert!(wrong.is_empty(), "{} of {} cases:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
        assert!(cases.len() > 300);
    }

    // ── What the cases do not say ───────────────────────────────────────────

    fn titles<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> String {
        entries.into_iter().map(|entry| entry.item.title.as_str()).collect()
    }

    /// A plays, and then the songs `queued` and Autoplay's picks.
    fn playing(queued: &str, picks: &str) -> Session {
        let queued: Vec<Entry> = queued.chars().map(|title| song(&title.to_string())).collect();
        let picks: Vec<Entry> = picks.chars().map(|title| pick(&title.to_string())).collect();
        received(session_of(Some(song("a")), queued.clone(), [queued, picks].concat()), None)
    }

    fn songs(titles: &str) -> Block {
        Block::loose(Kind::Song, titles.chars().map(|title| song(&title.to_string())).collect())
    }

    fn add(s: &Session, how: How, titles: &str) -> Session {
        added(s, how, "command", songs(titles), 7, &mut Fixed::default())
    }

    #[test]
    fn how_a_song_plays_stays_known_as_it_moves_about() {
        let mut s = playing("bc", "p");
        s.upcoming[1].start_at = 30.0;
        s.upcoming[1].art = Some("/art".into());
        let s = moved(&s, "c", Some("b")).unwrap();
        assert_eq!((titles(&s.upcoming), s.upcoming[0].start_at), ("cbp".into(), 30.0));
        let s = gone_on(&s).unwrap();
        let c = s.current_entry(QueueType::Music).unwrap();
        assert_eq!((c.id(), c.start_at, c.art.as_deref()), ("c", 30.0, Some("/art")));
        assert!(c.tracks.is_some());
    }

    #[test]
    fn autoplay_s_picks_follow_until_something_else_is_played() {
        let s = playing("b", "pq");
        assert_eq!(titles(&add(&s, How::End, "x").upcoming), "bxpq");
        assert_eq!(titles(&add(&s, How::Now, "x").upcoming), "b");
        // One that plays takes those before it with it.
        let on = jumped(&s, "q", None).unwrap();
        assert_eq!((on.current().unwrap().id(), on.upcoming.len()), ("q", 0));
        let on = jumped(&s, "p", None).unwrap();
        assert_eq!(titles(&on.upcoming), "q");
        // Music that repeats comes to none of them.
        assert_eq!(titles(&repeated(&s, Repeat::Queue).upcoming), "ba");
    }

    #[test]
    fn past_the_end_of_what_is_shown_nothing_is_known() {
        let mut s = playing("bc", "");
        s.queues.music.more.user = 40;
        let s = received(s, None);
        assert_eq!(titles(&s.upcoming), "bc");
        let last = jumped(&s, "c", None).unwrap();
        assert_eq!((gone_on(&last), last.queues.music.more.user), (None, 40));
        // What is put last there is one more of those, and what is put next plays first.
        let more = add(&last, How::End, "xy");
        assert_eq!((more.upcoming.len(), more.queues.music.more.user), (0, 42));
        let next = gone_on(&add(&more, How::Next, "z")).unwrap();
        assert_eq!((next.current().unwrap().id(), gone_on(&next)), ("z", None));
    }

    #[test]
    fn what_no_queue_shows_changes_nothing() {
        let s = playing("bc", "p");
        assert_eq!(jumped(&s, "x", None), None);
        assert_eq!(removed(&s, &["x".into(), "a".into()]), None);
        assert_eq!((moved(&s, "x", None), moved(&s, "b", Some("x"))), (None, None));
        assert_eq!(gone_on(&playing("", "")), None);
        assert_eq!(jumped(&s, "a", None), Some(s.clone()));
    }

    #[test]
    fn a_song_left_by_back_goes_on_from_where_it_was() {
        let mut s = playing("b", "");
        s.queues.music.position = Some(Position { ms: 20_000, taken_at: 1 });
        let went = gone_back(&s, song("z"));
        assert_eq!((went.current().unwrap().id(), titles(&went.upcoming)), ("z", "ab".into()));
        assert_eq!(went.upcoming[0].start_at, 20.0);
        let on = gone_on(&went).unwrap();
        assert_eq!(on.current_entry(QueueType::Music).unwrap().start_at, 20.0);
        // Something else played puts an end to that.
        assert_eq!(titles(&add(&went, How::Now, "x").upcoming), "b");
    }

    #[test]
    fn an_answer_in_the_middle_of_a_walk_leaves_the_way_forward_as_it_was() {
        let s = gone_back(&gone_back(&playing("b", ""), song("y")), song("x"));
        assert_eq!(titles(&s.upcoming), "yab");
        // The server says only what Back went past.
        let mut answer = s.clone();
        let items = answer.queues.music.rest_mut().chain([]);
        items.for_each(|item| item.known = Known::default());
        let again = received(answer, Some(&s));
        let turns = |s: &Session| s.queues.music.rest().map(|item| (item.known.walk, item.known.replay)).collect::<Vec<_>>();
        assert_eq!(turns(&again), [(Some(-1), true), (Some(0), false), (None, false)]);
        assert_eq!(titles(&add(&again, How::Now, "z").upcoming), "b");
    }

    #[test]
    fn a_shuffle_made_here_is_undone_here_though_an_answer_came_between() {
        let s = shuffled(&playing("bcd", ""), None, &mut Fixed::default());
        assert_eq!((titles(&s.upcoming), s.shuffle), ("cdb".into(), true));
        let mut answer = s.clone();
        answer.queues.music.rest_mut().for_each(|item| item.known.place = None);
        answer.own_shuffle = false;
        let mut again = received(answer.clone(), Some(&s));
        assert!(again.own_shuffle);
        assert_eq!(titles(&in_order(&again).upcoming), "bcd");
        // One put somewhere by hand stays there.
        again = moved(&again, "b", Some("c")).unwrap();
        assert_eq!(titles(&in_order(&again).upcoming), "bcd");
        again = moved(&again, "d", Some("b")).unwrap();
        assert_eq!(titles(&in_order(&again).upcoming), "dbc");
        // An order nobody here knows of stays as it is.
        assert_eq!(titles(&in_order(&received(answer, None)).upcoming), "cdb");
        let order = ["d".to_string(), "b".to_string()];
        assert_eq!(titles(&shuffled(&playing("bcd", ""), Some(&order), &mut Fixed::default()).upcoming), "dbc");
    }

    #[test]
    fn while_several_songs_play_an_answer_says_what_the_session_s_own_switch_is() {
        let s = add(&playing("", ""), How::Now, "xyz");
        for on in [true, false] {
            // It was turned on, or off, on another device.
            let mut answer = s.clone();
            answer.shuffle = on;
            answer.queues.music.groups[0].shuffled = on;
            assert_eq!(received(answer, Some(&Session { own_shuffle: !on, ..s.clone() })).own_shuffle, on);
        }
    }

    #[test]
    fn an_id_that_is_taken_is_not_given_twice() {
        let s = add(&playing("b", ""), How::End, "bx");
        let ids: Vec<&str> = s.queues.music.rest().map(Item::id).collect();
        assert_eq!(ids, ["b", "new1", "x"]);
    }

    #[test]
    fn an_episode_put_next_plays_before_the_paused_one_and_then_that_goes_on() {
        let mut s = with_spoken(playing("b", "p"), Some(spoken("t")), vec![]);
        s.queues.spoken.position = Some(Position { ms: 90_000, taken_at: 1 });
        let s = received(s, None);
        let block = Block::loose(Kind::Episode, vec![spoken("e")]);
        let s = added(&s, How::Next, "command", block, 7, &mut Fixed::default());
        assert_eq!((titles(&s.upcoming), s.switch_after_current), ("et".into(), Some(QueueType::Spoken)));
        let t = &s.upcoming[1];
        assert_eq!(t.start_at, 90.0);
    }

    // ── Several steps, one after the other ──────────────────────────────────

    /// The entry of a letter, a song, or of a figure, an episode.
    fn entry(title: char) -> Entry {
        if title.is_ascii_digit() { spoken(&title.to_string()) } else { song(&title.to_string()) }
    }

    fn step(s: &Session, step: &str, n: usize) -> Session {
        let (what, titles) = step.split_once(' ').unwrap_or((step, ""));
        let first = titles.get(..1).unwrap_or_default();
        let entries: Vec<Entry> = titles.chars().map(entry).collect();
        let put = |how, block| added(s, how, &format!("command{n}"), block, 7, &mut Fixed(n * 100));
        let loose = || Block::loose(if first < "a" { Kind::Episode } else { Kind::Song }, entries.clone());
        let album = |shuffled| {
            let title = Some(titles.to_string());
            let from = Origin { kind: OriginKind::Album, media: None, list: None, title };
            Block::whole(Kind::Album, from, entries.clone(), shuffled)
        };
        match what {
            "play" => put(How::Now, loose()),
            "next" => put(How::Next, loose()),
            "last" => put(How::End, loose()),
            "play-album" => put(How::Now, album(false)),
            "play-shuffled" => put(How::Now, album(true)),
            "next-album" => put(How::Next, album(false)),
            "last-shuffled" => put(How::End, album(true)),
            "go" => gone_on(s).unwrap(),
            "back" => gone_back(s, entry(titles.chars().next().unwrap())),
            "jump" => jumped(s, titles, None).unwrap(),
            "move" => moved(s, first, Some(&titles[1..])).unwrap(),
            "switch" => switched(s, s.active.other()),
            "repeat" => repeated(s, if s.repeat == Repeat::Queue { Repeat::Off } else { Repeat::Queue }),
            "shuffle" => shuffled(s, None, &mut Fixed::default()),
            "in-order" => in_order(s),
            // So much of what music plays from is not shown.
            "hide" => {
                let mut s = s.clone();
                s.queues.music.more.context = titles.parse().unwrap();
                received(s.clone(), Some(&s))
            }
            _ => panic!("{what}"),
        }
    }

    #[test]
    fn steps_one_after_the_other_lead_where_the_server_s_do() {
        // Music plays "o", and "1" is a paused episode. Then come what plays, what follows as far as it is known, and
        // how many music has that are not shown.
        let all = [
            // An album gives way to another wherever its songs wait.
            ("play-album abc, next x, back z, switch, play-album de", "d xe"),
            // Back where Back began, what was put last there meanwhile is in its place.
            ("last b, back 2, last x, go", "o bx"),
            ("last b, back 2, last x, go, switch", "1 "),
            // Behind songs that are not shown, those that are cannot be placed.
            ("play-album abc, last m, hide 40, switch, next-album de, go", "d eabc +41"),
            // An album paused for another goes on with what was put next in it.
            ("play-album abc, next x, switch, next-album de, go, go, go", "a xbc"),
            // All of an album that is left is not shown, so its song comes round after that.
            ("play-album ab, hide 5, repeat, go", "b  +6"),
            ("play-album ab, go, hide 5, repeat", "b  +5"),
            // Put next in the other queue on the way forward, it plays once what is played now ends.
            ("last b, back z, next 2, play y", "y 21"),
            // What waits to be called over is gone to with nothing passed over in this queue.
            ("play 1, last 2, last x, jump x", "x o"),
            ("play 1, last 2, last x, jump x, switch", "1 2"),
            ("last b, repeat, back y, back z, jump b", "b zob"),
            // While music repeats, what it only went back to does not come round for that.
            ("play a, last b, last c, repeat, back y, back z, jump c", "c zabc"),
            // Several songs played at once are what music plays from, and what is not of them does not come round.
            ("play abc, repeat, back y, back z, jump c", "c abc"),
            ("last b, play 1, last 2, last xy, jump y", "y ob"),
            ("last b, repeat, go, go, back z, repeat", "z ob"),
            ("last b, back 2, back z", "z 2ob"),
            // Moved in among what waits to be called over, a song is called over with it.
            ("last bc, play 1, last x, move cx", "1 cxob"),
            // A shuffle leaves what a person put next, and albums lined up, in their order.
            ("play abcd, next x, next y, shuffle", "a xycdb"),
            ("play abcd, next xy, shuffle", "a cdbxy"),
            ("play-shuffled abc, last-shuffled def, in-order", "a bcefd"),
        ];
        let mut wrong = Vec::new();
        for (steps, then) in all {
            let start = with_spoken(session_of(Some(song("o")), vec![], vec![]), Some(spoken("1")), vec![]);
            let start = received(Session { style: Style::Auralis, ..start }, None);
            let s = steps.split(", ").enumerate().fold(start, |s, (n, one)| step(&s, one, n));
            let hidden = Some(s.queues.music.more.all()).filter(|more| *more > 0).map(|more| format!(" +{more}"));
            let shown = format!("{} {}{}", s.current().unwrap().title, titles(&s.upcoming), hidden.unwrap_or_default());
            if shown != then {
                wrong.push(format!("{steps}: {shown}, not {then}"));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }
}
