//! How a book or an episode plays that is on this device. With the server there, that has the last word on where the
//! person is in it, as they may have heard it elsewhere; without it, it plays from where this device knows them to be, and
//! the server is told of that once it is there again.

use super::*;
use super::spoken::{PLACE_TAKES, block_or_episode};

/// Heard for so many seconds from where it began here, it stays there, wherever the server has the person.
const STAYS: f64 = 15.0;

fn seconds(place: Option<Position>) -> f64 {
    place.map_or(0.0, |place| place.ms as f64 / 1000.0)
}

impl Player {
    /// Plays what was `chosen`, once it is known whether the server is there.
    pub(super) fn chooses(&mut self, chosen: Chosen, world: &mut dyn World) {
        self.ask(Wanted::Item(chosen.media.clone()), true, world);
        if let Some(asked) = &mut self.asked {
            asked.chosen = Some(chosen);
        }
        if self.away {
            return self.plays_chosen(world);
        }
        self.turn += 1;
        self.effects.push(Effect::ReadSession { after: Duration::ZERO });
        self.effects.push(Effect::Wake { after: PLACE_TAKES, turn: self.turn });
    }

    /// The server is there: it plays what was chosen. Should it be gone before it says so, this device does.
    pub(super) fn tells_of_chosen(&mut self, world: &mut dyn World) {
        let Some(asked) = &mut self.asked else { return };
        let (plays, is_on, is_passed) = (asked.plays, asked.is_on, asked.is_passed);
        let Some(chosen) = asked.chosen.take_if(|chosen| chosen.told.is_none()) else { return };
        let id = self.asks_for_item(chosen.clone(), world);
        let Some(asked) = &mut self.asked else { return };
        (asked.plays, asked.is_on, asked.is_passed) = (plays, is_on, is_passed);
        if chosen.is_the_servers() {
            asked.picks = true;
            let refused = if chosen.is_mix() {
                Notice::MixDone
            } else if chosen.is_radio() {
                // The show whose page the episode was played on would take the radio's place.
                self.page = None;
                Notice::NoRadio
            } else {
                Notice::Gone
            };
            self.picked = Some(Picked { id, media: chosen.listen.map(|listen| listen.media), refused });
            return;
        }
        asked.chosen = Some(Chosen { told: Some(id), ..chosen });
        self.effects.push(Effect::Wake { after: PLACE_TAKES, turn: self.turn });
    }

    /// The server is not there, or takes too long: what was chosen plays from this device.
    pub(super) fn plays_chosen(&mut self, world: &mut dyn World) {
        let Some(asked) = &mut self.asked else { return };
        let plays = asked.plays;
        let Some(chosen) = asked.chosen.take() else { return };
        let Chosen { media: Some(media), from, of, told, .. } = chosen.clone() else {
            return self.gives_up(Notice::Unreached, world);
        };
        if chosen.is_the_servers() {
            return self.gives_up(Notice::Unreached, world);
        }
        let Some(Downloaded { whole, place, .. }) = world.downloaded(&media) else {
            if told.is_none() {
                self.asks_for_item(chosen, world);
            } else {
                self.effects.push(Effect::Wake { after: Duration::from_millis(ANSWER_WITHIN as u64), turn: self.turn });
            }
            return;
        };
        self.say_position(!self.playing, world);
        let Some(session) = &self.session else { return };
        let (is_told, id) = (told.is_some(), told.unwrap_or_else(|| world.new_id()));
        let ms = (from.unwrap_or(seconds(place)).max(0.0) * 1000.0).round() as u64;
        let mut block = block_or_episode(whole.clone(), Some(whole.length()), &id);
        block.at = Some(ms);
        // As the server makes of it what is made of it here, each entry goes under the same id there.
        let mut to = rules::added(session, How::Now, &id, block, world.now(), world);
        let unsure = from.is_none().then(|| Unsure {
            media: media.clone(),
            from: ms as f64 / 1000.0,
            taken_at: place.map_or(0, |place| place.taken_at),
            heard: 0.0,
        });
        if let Some(position) = to.queues.spoken.position.as_mut().filter(|_| unsure.is_some()) {
            position.taken_at = place.map_or(0, |place| place.taken_at);
        }
        if !is_told {
            // Only a place that the person chose is told. Else the server goes by the newest it knows, and says it.
            let refs = vec![Added { media, item_id: None }];
            let told = Told::Add { refs, how: How::Now, start: None, from: from.map(|_| ms), of, shuffle: None, listen: None };
            self.log_as(vec![(id, told, None)], world);
        }
        self.whole = Some(whole);
        self.go(to);
        self.unsure = unsure;
        self.playing = plays;
        self.begin(world);
    }

    /// It was heard for `listened` seconds more.
    pub(super) fn hears_unsure(&mut self, listened: f64, world: &mut dyn World) {
        let Some(unsure) = &mut self.unsure else { return };
        unsure.heard += listened.max(0.0);
        if unsure.heard >= STAYS {
            self.stays_here(world);
        }
    }

    /// Where the current book or episode is now is where the person is in it, and counts as that from here on.
    pub(super) fn stays_here(&mut self, world: &mut dyn World) {
        let Some(unsure) = self.unsure.take() else { return };
        world.notes(&unsure.media, Noted::Apart);
        // The server may have gone to another chapter of the book, where it knows the person to be.
        let Some(named) = self.now.as_ref().map(|now| now.named().clone()).filter(|now| now.chapter.is_some()) else { return };
        self.log(vec![Told::Started(named)], world);
        self.changes += 1;
    }

    /// The server has the person at `theirs`, in `current`. If they were there later than where this began, it goes on
    /// there. Whether that is all there is to do.
    pub(super) fn finds_place(&mut self, current: Option<&Entry>, theirs: Option<Position>, world: &mut dyn World) -> bool {
        let is_its = |unsure: &mut Unsure| current.is_some_and(|current| current.item.named.media == unsure.media);
        let Some(unsure) = self.unsure.take_if(|unsure| !self.lent && is_its(unsure)) else { return false };
        let Some((now, current)) = self.now.as_ref().zip(current) else { return false };
        let is_newer = theirs.is_some_and(|theirs| theirs.taken_at > unsure.taken_at);
        let is_there = (start_of(current) - unsure.from).abs() <= 1.0;
        if is_newer && !is_there {
            world.notes(&unsure.media, Noted::Moved(theirs));
            self.put(Some(current.clone()));
            (self.asked, self.moved) = (None, true);
            self.begin(world);
            return true;
        }
        if now.entry.id() == current.id() {
            return false;
        }
        let asks = now.stage == Stage::Asking;
        self.set_right(world);
        if asks {
            self.plays_as_known(world);
        }
        true
    }

    /// Takes from its download what is not known of the current book or episode.
    pub(super) fn knows_download(&mut self, world: &mut dyn World) {
        let Some(entry) = self.now.as_ref().map(|now| now.entry.clone()) else { return };
        let media = &entry.item.named.media;
        let is_known = self.whole_of(media).is_some();
        let has_skips = self.has_skips_of(media);
        if is_known && has_skips {
            return;
        }
        let Some(Downloaded { whole, place, skips, .. }) = world.downloaded(media) else { return };
        if !has_skips && !skips.is_empty() {
            self.has_skips(media.clone(), skips);
        }
        if is_known {
            return;
        }
        // Only its place in the queue was known, and nothing of where in it to begin.
        let is_bare = entry.tracks.is_none() && entry.end_at.is_none() && entry.start_at == 0.0;
        let is_episode = entry.item.named.chapter.is_none();
        self.whole = Some(whole);
        let speed = self.whole.as_ref().and_then(|whole| whole.speed.clone());
        let mut known = self.completed(entry);
        known.speed = known.speed.or(speed);
        let Some(now) = &mut self.now else { return };
        if is_bare && now.position == 0.0 {
            now.position = if is_episode { seconds(place) } else { start_of(&known) };
            if let Some(place) = place.filter(|_| is_episode) {
                let (media, from) = (known.item.named.media.clone(), now.position);
                self.unsure = Some(Unsure { media, from, taken_at: place.taken_at, heard: 0.0 });
            }
        }
        now.entry = known;
    }
}
