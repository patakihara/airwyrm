//! What the spoken queue plays next is kept on this device with nobody asking: the server says what that is, and it is
//! asked again whenever the queue changed. A book or an episode goes a day after it was finished, whoever had it kept.
//! One that nobody asked for goes too once the queue has not come to it for a day, unless it was begun.

use super::*;
use super::super::line::{QueueType, Session};

/// How long what was heard stays.
const STAYS: i64 = 24 * 60 * 60 * 1000;
/// The server works out what follows a change after it, and a person seldom changes one thing only.
const SETTLES: Duration = Duration::from_secs(20);

/// A book or an episode the queue comes to.
#[derive(Deserialize)]
struct Next {
    #[serde(rename = "ref")]
    media: Media,
    kind: String,
    title: String,
    sub: Option<String>,
    art: Option<String>,
}

impl From<Next> for Wish {
    fn from(Next { media, kind, title, sub, art }: Next) -> Wish {
        Wish { media, title, sub, art, kind: Some(kind), song: None }
    }
}

impl Item {
    /// When it goes, unless the queue comes to it again or the person does.
    fn goes_at(&self, keeps_heard: bool) -> Option<i64> {
        if self.song.is_some() {
            return None;
        }
        // Finished before it was asked for, it is there to be heard again.
        let heard = self.finished_at.filter(|at| *at > self.added_at);
        let is_begun = heard.is_some() || self.place.is_some_and(|place| place.ms > 0);
        let left = self.left_at.filter(|_| self.auto && !is_begun);
        heard.filter(|_| !keeps_heard).or(left).map(|at| at + STAYS)
    }
}

impl List {
    /// The queue plays `next`, in that order.
    fn comes_to(&mut self, next: Vec<Wish>, now: i64) {
        self.ahead = next.iter().map(|wish| wish.media.clone()).collect();
        let List { items, ahead, spurned, .. } = self;
        spurned.retain(|media| ahead.contains(media));
        for item in items.iter_mut().filter(|item| item.auto) {
            item.left_at = if ahead.contains(&item.media) { None } else { item.left_at.or(Some(now)) };
        }
        for wish in next {
            if !spurned.contains(&wish.media) && !items.iter().any(|item| item.media == wish.media) {
                items.push(Item::of(wish, true));
            }
        }
    }

    /// When the first of what is here goes.
    fn first_goes_at(&self) -> Option<i64> {
        let may_go = self.items.iter().filter(|item| !self.ahead.contains(&item.media));
        may_go.filter_map(|item| item.goes_at(self.keeps_heard)).min()
    }

    /// The folders of what is to go by `now`.
    fn goes(&self, now: i64) -> Vec<String> {
        let gone = self.items.iter().filter(|item| {
            // Not all here yet and no longer wanted, the rest of it is not worth fetching.
            let is_dropped = item.auto && !item.is_done() && item.left_at.is_some();
            let is_due = item.goes_at(self.keeps_heard).is_some_and(|at| at <= now);
            !self.ahead.contains(&item.media) && (is_dropped || is_due)
        });
        gone.map(|item| item.folder.clone()).collect()
    }
}

impl Shelf {
    /// The server has the queue as `session`.
    pub(in super::super) fn hears_of(&self, session: &Session) {
        let spoken = session.queues.of(QueueType::Spoken);
        let context = spoken.context.iter().flat_map(|context| &context.items);
        let items = spoken.current.iter().chain(&spoken.user).chain(context).chain(&spoken.line);
        let picks = session.upcoming.iter().filter(|entry| entry.queue == QueueType::Spoken).map(|entry| &entry.item);
        let mut queued: Vec<String> = items.chain(picks).map(|item| item.named.media.key()).collect();
        // Another chapter of the same book is nothing new.
        queued.dedup();
        let mut known = self.queued.lock().unwrap();
        if *known != queued {
            *known = queued;
            self.turns.notify_one();
        }
    }

    pub(super) fn keeps_ahead(&self, me: &Auralis, on: bool) {
        let _ = self.with(me, |list, _| {
            list.no_ahead = !on;
            if !on {
                list.comes_to(vec![], shell::now());
            }
            self.save(list);
        });
        self.turns_now(me);
    }

    pub(super) fn drops_heard(&self, me: &Auralis, on: bool) {
        let _ = self.with(me, |list, _| {
            list.keeps_heard = !on;
            self.save(list);
        });
        self.turns_now(me);
    }

    fn turns_now(&self, me: &Auralis) {
        self.turns.notify_one();
        self.tell(me, true);
    }

    /// Asks what the queue plays next, and has it fetched. What is known stands while the server does not say.
    async fn looks_ahead(&self, me: &Auralis) {
        if self.with(me, |list, _| list.no_ahead) != Some(false) {
            return;
        }
        let person = me.saved().person;
        let Ok((200, answer)) = me.call(Method::GET, "/api/downloads", None).await else { return };
        let Ok(next) = Vec::<Next>::deserialize(&answer["items"]) else { return };
        let _ = self.with(me, |list, _| {
            if list.person == person && !list.no_ahead {
                list.comes_to(next.into_iter().map(Wish::from).collect(), shell::now());
                self.save(list);
            }
        });
        self.wake.notify_one();
        self.tell(me, true);
    }

    fn lets_go(&self, me: &Auralis) {
        let gone = self.with(me, |list, _| list.goes(shell::now())).unwrap_or_default();
        if !gone.is_empty() {
            tracing::info!("[AURALIS] {} downloads were heard, or are not next any more, and go", gone.len());
            self.take_off(me, |item| gone.contains(&item.folder));
        }
    }
}

/// Has what is next kept, and lets go of what was heard by now.
pub(in super::super) async fn look(me: &Auralis) {
    me.shelf.looks_ahead(me).await;
    me.shelf.lets_go(me);
}

/// Keeps what is next and lets go of what was heard, for as long as the app runs.
pub(in super::super) async fn run(me: &'static Auralis) {
    loop {
        // The app starts with things of its own to ask, too.
        tokio::time::sleep(SETTLES).await;
        look(me).await;
        let goes_at = me.shelf.with(me, |list, _| list.first_goes_at()).flatten();
        let until = goes_at.map_or(REFRESH_EVERY, |at| Duration::from_millis((at - shell::now()).max(0) as u64));
        let _ = tokio::time::timeout(until.min(REFRESH_EVERY), me.shelf.turns.notified()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = STAYS;

    fn wish(id: &str) -> Wish {
        let media = Media::deserialize(&json!({ "source": "abs", "id": id })).unwrap();
        Wish { media, title: id.into(), sub: None, art: None, kind: Some("episode".into()), song: None }
    }

    fn wishes(ids: &[&str]) -> Vec<Wish> {
        ids.iter().map(|id| wish(id)).collect()
    }

    /// What is on the device once the queue came to `next` and what is to go by `now` is gone.
    fn after(list: &mut List, next: &[&str], now: i64) -> Vec<String> {
        list.comes_to(wishes(next), now);
        let gone = list.goes(now);
        list.items.retain(|item| !gone.contains(&item.folder));
        list.items.iter().map(|item| item.title.clone()).collect()
    }

    /// All that is listed is there, since `at`.
    fn fetched(list: &mut List, at: i64) {
        list.items.iter_mut().for_each(|item| (item.step, item.added_at) = (Step::Done, at));
    }

    #[test]
    fn what_is_next_comes_once_and_what_was_passed_over_goes_a_day_later() {
        let mut list = List::default();
        assert_eq!(after(&mut list, &["a", "b"], 0), ["a", "b"]);
        fetched(&mut list, 0);
        assert_eq!(after(&mut list, &["b", "c"], 1), ["a", "b", "c"]);
        // Not here yet, it is not worth fetching.
        assert_eq!(after(&mut list, &["b"], 2), ["a", "b"]);
        assert_eq!(after(&mut list, &["b"], DAY), ["a", "b"]);
        assert_eq!(after(&mut list, &["b"], DAY + 1), ["b"]);
    }

    #[test]
    fn what_was_finished_goes_a_day_later_whoever_asked_for_it() {
        let mut list = List::default();
        list.items = vec![Item::of(wish("mine"), false), Item::of(wish("again"), false)];
        fetched(&mut list, 10);
        list.items[0].is_at(Position { ms: 5, taken_at: 20 });
        list.items[0].is_told(&json!({ "place": { "ms": 0, "takenAt": 30 }, "finishedAt": 30 }));
        // Downloaded after it was finished.
        list.items[1].is_told(&json!({ "place": { "ms": 0, "takenAt": 5 }, "finishedAt": 5 }));
        assert_eq!(after(&mut list, &[], DAY + 29), ["mine", "again"]);
        list.keeps_heard = true;
        assert_eq!(after(&mut list, &[], DAY + 30), ["mine", "again"]);
        list.keeps_heard = false;
        // Next again, it stays.
        assert_eq!(after(&mut list, &["mine"], DAY + 30), ["mine", "again"]);
        assert_eq!(after(&mut list, &[], DAY + 30), ["again"]);
    }

    #[test]
    fn one_that_is_heard_again_stays_and_one_taken_off_does_not_come_back() {
        let mut list = List::default();
        after(&mut list, &["a", "b"], 0);
        fetched(&mut list, 0);
        list.items[0].finished_at = Some(1);
        list.items[0].is_at(Position { ms: 5, taken_at: 2 });
        list.items.remove(1);
        list.spurned.push(wish("b").media);
        assert_eq!(after(&mut list, &["b"], 3 * DAY), ["a"]);
        assert_eq!(after(&mut list, &[], 3 * DAY), ["a"]);
        assert_eq!(after(&mut list, &["b"], 3 * DAY), ["a", "b"]);
    }
}
