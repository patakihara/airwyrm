//! How a book or an episode plays that is on this device. With the server there, that has the last word on where the
//! person is in it, as they may have heard it elsewhere; without it, it plays from where this device knows them to be, and
//! the server is told of that once it is there again.

use super::*;
use super::spoken::{PLACE_TAKES, block_or_episode};

impl Player {
    /// Plays what was `chosen`, once it is known whether the server is there.
    pub(super) fn chooses(&mut self, chosen: Chosen, world: &mut dyn World) {
        self.ask(Wanted::Item(Some(chosen.media.clone())), true, world);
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

    /// The server is there: it plays what was chosen.
    pub(super) fn tells_of_chosen(&mut self, world: &mut dyn World) {
        let Some(asked) = &mut self.asked else { return };
        let plays = asked.plays;
        let Some(Chosen { media, from, of }) = asked.chosen.take() else { return };
        self.asks_for_item(media, from, of, world);
        if let Some(asked) = &mut self.asked {
            asked.plays = plays;
        }
    }

    /// The server is not there, or takes too long: what was chosen plays from this device.
    pub(super) fn plays_chosen(&mut self, world: &mut dyn World) {
        let Some(asked) = &mut self.asked else { return };
        let plays = asked.plays;
        let Some(Chosen { media, from, of }) = asked.chosen.take() else { return };
        let Some(Downloaded { whole, place, .. }) = world.downloaded(&media) else {
            return self.asks_for_item(media, from, of, world);
        };
        self.say_position(!self.playing, world);
        let Some(session) = &self.session else { return };
        let id = world.new_id();
        let ms = (from.unwrap_or(place).max(0.0) * 1000.0).round() as u64;
        let mut block = block_or_episode(whole.clone(), Some(whole.length()), &id);
        block.at = Some(ms);
        // As the server makes of it what is made of it here, each entry goes under the same id there.
        let to = rules::added(session, How::Now, &id, block, world.now(), world);
        let refs = vec![Added { media, item_id: None }];
        let told = Told::Add { refs, how: How::Now, start: None, from: Some(ms), of, shuffle: None };
        self.log_as(vec![(id, told, None)], world);
        self.whole = Some(whole);
        self.go(to);
        self.playing = plays;
        self.begin(world);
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
        let Some(Downloaded { whole, place, skips }) = world.downloaded(media) else { return };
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
            now.position = if is_episode { place } else { start_of(&known) };
        }
        now.entry = known;
    }
}
