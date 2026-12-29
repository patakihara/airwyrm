//! How the player goes on while the server is away: with no network, or when it answers with nothing of its own. Only what
//! is on this device plays then: a file, or what the engine has already. A song that is not is passed over and stays
//! queued, in its order, for when the server is there again.
//!
//! For that the entry that plays is put before those passed over, with a `move`, and only then `started`: a server told
//! of the start alone takes them for skipped, and out of the queue.

use super::*;

/// How long the opening of a stream may still take once the server is known not to answer.
const STILL_OPENS: Duration = Duration::from_secs(5);

impl Change {
    /// Plays `song` now, and all of `waiting` after it. What Back was pressed on would give way to it. While a radio keeps
    /// music going, `song` is put next and started: Play would end that in the two older styles.
    fn play_before(&mut self, song: Song, waiting: &[Entry], world: &mut dyn World) {
        if self.to.active == QueueType::Music && self.to.queues.music.plays_radio() {
            let media = song.media.clone();
            let started = self.put_first(song, world).and_then(|id| rules::jumped(&self.to, &id, None));
            if let Some((mut to, named)) = started.and_then(|to| Some((to.clone(), to.current()?.named.clone()))) {
                // Of the picks only those behind it are still to come.
                let is_it = |entry: &Entry| entry.autoplay && entry.item.named.media == media;
                let last = to.upcoming.iter().position(is_it).unwrap_or(to.upcoming.len());
                let mut at = 0..;
                to.upcoming.retain(|entry| at.next().is_some_and(|at| at > last) || !entry.autoplay);
                self.tell(Told::Started(named), to, world);
            }
            return;
        }
        self.add(vec![song], How::Now, world);
        let is_lost = |entry: &&Entry| !entry.autoplay && !self.to.queues.of(entry.queue).holds(entry.id());
        let lost: Vec<&Entry> = waiting.iter().filter(is_lost).collect();
        lost.into_iter().rev().for_each(|entry| {
            self.put_first(Song::from(entry), world);
        });
    }

    /// Queues `song` before all else, and answers its id there.
    fn put_first(&mut self, song: Song, world: &mut dyn World) -> Option<String> {
        let before = self.to.queues.music.clone();
        self.add(vec![song], How::Next, world);
        let music = &self.to.queues.music;
        let id = music.rest().find(|item| !before.holds(item.id())).map(|item| item.id().to_string());
        let first = music.rest().next().map(|item| item.id().to_string());
        if let Some((item_id, first)) = id.clone().zip(first).filter(|(id, first)| id != first) {
            if let Some(to) = rules::moved(&self.to, &item_id, Some(&first)) {
                self.tell(Told::Move { item_id, before: Some(first) }, to, world);
            }
        }
        id
    }
}

impl Player {
    /// Whether `sound`, of `entry`, can play now.
    pub(super) fn is_there(&self, entry: &Entry, sound: &Sound) -> bool {
        // A book waits at its place for its next file, and does not give way to something else.
        self.is_loadable(sound) || self.now.as_ref().is_some_and(|now| entry.item.follows(&now.entry.item))
    }

    /// Whether the engine would get to play `sound`.
    pub(super) fn is_loadable(&self, sound: &Sound) -> bool {
        let is_loaded = self.loaded.as_ref().is_some_and(|loaded| loaded.sound == *sound);
        !self.away || !sound.streamed || is_loaded
    }

    /// What may play after the current item, in order. While the server is away that is also the rest of the queue that
    /// plays when the other one is to come before it.
    pub(super) fn ahead(&self) -> Vec<Entry> {
        let mut ahead = self.line();
        let Some(session) = self.session.as_ref().filter(|_| self.away) else { return ahead };
        let queue = session.active;
        let is_listed = |item: &&Item| ahead.iter().any(|entry| entry.id() == item.id());
        let rest = session.queues.of(queue).rest().filter(|item| !is_listed(item));
        let rest: Vec<Entry> = rest.map(|item| Entry::bare(item.clone(), queue)).collect();
        let picks = ahead.iter().position(|entry| entry.autoplay).unwrap_or(ahead.len());
        ahead.splice(picks..picks, rest);
        ahead
    }

    /// Goes to `entry`, and leaves all before it queued.
    pub(super) fn goes_past(&mut self, entry: &Entry, world: &mut dyn World) -> bool {
        let playing = self.now.as_ref().map(|now| now.entry.id().to_string());
        let is_queued = |one: &&Entry| !one.autoplay && Some(one.id()) != playing.as_deref();
        let ahead = self.ahead();
        if entry.autoplay && entry.queue == QueueType::Spoken {
            // Such as a mix's turn, which is one only as the pick it is. What is queued before it keeps its place, and so
            // nothing is gone on to then.
            return !ahead.iter().any(|one| is_queued(&one)) && self.go_to(entry.id(), entry.item.named.again, world);
        }
        self.say_position(true, world);
        if playing.as_deref() == Some(entry.id()) {
            // Repeat has it come round, and all the others wait still. It plays once more as what it is.
            self.over();
            self.begun += 1;
            self.moved = true;
            if let Some(now) = &mut self.now {
                now.position = 0.0;
            }
        } else {
            let Some(session) = &self.session else { return false };
            let mut change = Change::of(session);
            if entry.autoplay {
                // Told as started, all that is queued before a pick would be passed over.
                change.play_before(Song::from(entry), &ahead, world);
            } else {
                let first = ahead.iter().filter(is_queued).find(|one| one.queue == entry.queue);
                let first = first.map(|first| first.id()).filter(|first| *first != entry.id());
                if let Some((before, to)) = first.and_then(|f| Some((f, rules::moved(&change.to, entry.id(), Some(f))?))) {
                    let (item_id, before) = (entry.id().to_string(), Some(before.to_string()));
                    change.tell(Told::Move { item_id, before }, to, world);
                }
                let Some(to) = rules::jumped(&change.to, entry.id(), entry.item.named.again) else { return false };
                let Some(named) = to.current().map(|current| current.named.clone()) else { return false };
                change.tell(Told::Started(named), to, world);
            }
            self.log_as(change.told, world);
            self.go(change.to);
        }
        if let Some(waits) = ahead.iter().find(is_queued) {
            self.say_waits(waits.item.title.clone());
        }
        true
    }

    /// Goes on to what follows, or while the server is away to any song on this device.
    pub(super) fn goes_on_somehow(&mut self, world: &mut dyn World) -> bool {
        self.go_on(world) || self.away && self.plays_any(world)
    }

    /// Has a song by chance for the current one, in the place of Autoplay's picks, which only the server has. What is
    /// queued stays so. False when there is none, after a Clear, or when music repeats, which never runs out.
    pub(super) fn plays_any(&mut self, world: &mut dyn World) -> bool {
        let may = |s: &&Session| {
            s.active == QueueType::Music && s.repeat == Repeat::Off && !s.queues.music.cleared
        };
        let Some(session) = self.session.as_ref().filter(may) else { return false };
        let now = self.now.iter().map(|now| &now.entry);
        let heard: Vec<Media> = self.heard.iter().chain(now).map(|entry| entry.item.named.media.clone()).collect();
        let Some(song) = world.any_song(&heard) else { return false };
        let waiting = self.ahead();
        let waits = waiting.iter().find(|entry| !entry.autoplay).map(|entry| entry.item.title.clone());
        let mut change = Change::of(session);
        change.play_before(song, &waiting, world);
        self.say_position(true, world);
        self.log_as(change.told, world);
        self.go(change.to);
        waits.into_iter().for_each(|title| self.say_waits(title));
        true
    }

    /// The current song cannot be had now. Something else plays, and this one after it. With nothing else, it stays where
    /// it is, paused.
    pub(super) fn leaves_it_queued(&mut self, world: &mut dyn World) {
        let Some((left, picked)) = self.now.as_ref().map(|now| (now.entry.clone(), now.picked)) else { return };
        self.loaded = None;
        // The engine may have it still.
        if let Some(now) = &mut self.now {
            (now.stage, now.sound, now.tries) = (Stage::Idle, None, 0);
        }
        if !self.playing {
            return self.effects.push(Effect::Stop);
        }
        if self.goes_on_somehow(world) {
            if !picked {
                self.put_back(&left, world);
                self.say_waits(left.item.title);
            }
            return self.begin(world);
        }
        self.say_position(true, world);
        self.playing = false;
        self.notice = Some(Notice::Offline { title: left.item.title });
        self.effects.push(Effect::Stop);
    }

    /// Queues the song `left` again, before all else.
    fn put_back(&mut self, left: &Entry, world: &mut dyn World) {
        let Some(session) = &self.session else { return };
        let mut change = Change::of(session);
        change.put_first(Song::from(left), world);
        self.log_as(change.told, world);
        self.hold(change.to);
    }

    /// Says once that songs wait, until the server was there again.
    fn say_waits(&mut self, title: String) {
        if !std::mem::replace(&mut self.said_waits, true) {
            self.notice = Some(Notice::Waits { title });
        }
    }

    /// What waited for the server goes on without it.
    pub(super) fn goes_without(&mut self, world: &mut dyn World) {
        let now = self.now.as_ref().filter(|now| now.entry.queue == QueueType::Music);
        match now.map(|now| (now.stage, now.sound.as_ref().is_some_and(|sound| sound.streamed))) {
            Some((Stage::Waiting, _)) => self.leaves_it_queued(world),
            Some((Stage::Opening, true)) => {
                self.turn += 1;
                self.effects.push(Effect::Wake { after: STILL_OPENS, turn: self.turn });
            }
            _ => {}
        }
        let Some(asked) = self.asked.take_if(|asked| matches!(asked.what, Wanted::Next | Wanted::Current)) else { return };
        if asked.what == Wanted::Current && self.now.is_some() {
            // It was to go back, and nobody can say to what. Where the server went then is set right once it answers.
            if asked.plays {
                self.seek(0.0, world);
                self.play(world);
            }
            self.asked = Some(Asked { what: Wanted::Nothing, plays: false, ..asked });
            return;
        }
        if !asked.plays {
            return;
        }
        if self.goes_on_somehow(world) {
            self.playing = true;
            self.begin(world);
        } else if !self.ends_here() {
            self.notice = Some(Notice::Offline { title: self.title() });
        }
    }

    /// The server is there again, and what waits to be tried is not kept waiting.
    pub(super) fn tries_at_once(&mut self, world: &mut dyn World) {
        if self.playing && self.now.as_ref().is_some_and(|now| now.stage == Stage::Waiting) {
            self.begin(world);
        }
    }

    /// Plays on what the engine kept while the server was asked. False when it has nothing.
    pub(super) fn resumes_held(&mut self) -> bool {
        let Some(now) = self.now.as_mut().filter(|now| now.is_held) else { return false };
        (now.is_held, now.stage) = (false, Stage::Open);
        if self.playing {
            self.effects.push(Effect::Resume);
        }
        true
    }
}
