//! What is the player's own of books and podcasts. Every time of theirs is in seconds from the start of the whole book
//! or episode, whichever of its files plays and whichever chapter is current.
//!
//! A chapter is an entry of the queue that ends in the middle of a file, or lies across several. The next one of the
//! same book takes over where it ends, and the engine hears nothing of that.

use super::*;
use super::super::line::{Skip, Track, Whole};

/// The part of a book or an episode that one file is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub from: f64,
    pub to: f64,
}

/// How far the end of a chapter may miss that of its file, or a file's length what the engine makes of it.
const ROUNDING: f64 = 0.05;
/// A chapter that ends this close to the end of its file ends with it.
const TAIL: f64 = 0.3;
/// A file that ends this much too early broke off.
const BROKE_OFF: f64 = 30.0;
/// A stream is not left as soon as a song's is, as there is a place in it to keep.
const TRY_AGAIN_SPOKEN: [Duration; 4] =
    [Duration::from_secs(2), Duration::from_secs(11), Duration::from_secs(30), Duration::from_secs(60)];
/// With its place last known this many milliseconds ago, the server is asked first whether it was heard elsewhere.
const PLACE_KEEPS: i64 = 60_000;
/// For how long that is waited for.
pub(super) const PLACE_TAKES: Duration = Duration::from_secs(2);
/// After a seek the engine may still say where it was, for as many milliseconds.
const AIMS: i64 = 3_000;
/// The server keeps a listening record open for an hour without a word.
const RECORD_KEEPS: i64 = 50 * 60 * 1000;

/// A part with less than this left of it is played to its end, as is one that begins less than this before a place that
/// was gone back to.
const PASSES: f64 = 1.5;

/// What to pass over in an episode.
pub(super) struct Skips {
    media: Media,
    parts: Vec<Skip>,
    /// The part that plays all the same: the person went back into it, or the engine did not get past it.
    lets: Option<Let>,
}

/// A part that is not passed over until it was played and left.
#[derive(Clone, Copy)]
struct Let {
    start: f64,
    /// Whether the engine was in it since. Until then it may still say where it was before.
    was_in: bool,
}

impl Skips {
    /// Which of the parts passed over by themselves `at` is in, more or less by `off`.
    fn part_at(&self, at: f64, off: f64) -> Option<Skip> {
        self.parts.iter().filter(|part| !part.asks).find(|part| part.start - off <= at && at < part.end + off).copied()
    }

    fn lets(&self, part: &Skip) -> bool {
        self.lets.is_some_and(|lets| (lets.start - part.start).abs() < ROUNDING)
    }
}

/// The one listening record of what is heard, which the server opens as it plans it.
pub(super) struct Record {
    media: Media,
    /// When the server last heard of it.
    told: i64,
    /// Whether the server could not be asked, and is again once it answers.
    failed: bool,
}

impl Now {
    fn is_spoken(&self) -> bool {
        self.entry.queue == QueueType::Spoken
    }

    fn part(&self) -> Option<Part> {
        self.sound.as_ref().and_then(|sound| sound.part)
    }

    /// Whether the engine is past the end of the chapter, in the middle of a file.
    pub(super) fn is_past_chapter(&self) -> bool {
        let ends = self.part().zip(self.entry.end_at);
        self.stage == Stage::Open && ends.is_some_and(|(part, end)| self.position >= end && part.to - end > TAIL)
    }

    /// Whether `at` is only what the engine still says of before a seek.
    pub(super) fn is_before_seek(&mut self, at: f64, now: i64) -> bool {
        let is_before = self.aim.is_some_and(|(to, until)| now < until && (at - to).abs() > 2.0);
        if !is_before {
            self.aim = None;
        }
        is_before
    }
}

/// How `book` is named as the whole thing its chapters come with.
fn book(whole: &Whole) -> Origin {
    let (media, title) = (Some(whole.media.clone()), Some(whole.title.clone()));
    Origin { kind: OriginKind::Book, media, list: None, title }
}

/// All chapters of `whole` as the command `id` puts them in. None when it has none.
fn block_of(whole: &Whole, id: &str) -> Option<Block> {
    let mut entries: Vec<Entry> = (0..whole.chapters.len()).filter_map(|n| whole.entry(n, String::new())).collect();
    let ids = rules::entry_ids(id, entries.iter().map(|entry| &entry.item.named));
    entries.iter_mut().zip(ids).for_each(|(entry, id)| entry.item.named.item_id = id);
    (!entries.is_empty()).then(|| Block::whole(Kind::Book, book(whole), entries, false))
}

/// As `block_of`, and an episode, or a book without chapters, as the one entry it is.
pub(super) fn block_or_episode(whole: Whole, duration: Option<f64>, id: &str) -> Block {
    block_of(&whole, id).unwrap_or_else(|| {
        let Whole { media, title, by: sub, art, youtube, parent, .. } = whole;
        let mut entries = entries_of(vec![Song { media, title, sub, duration, art }], id);
        for entry in &mut entries {
            (entry.queue, entry.item.youtube, entry.item.parent) = (QueueType::Spoken, youtube, parent.clone());
        }
        Block::loose(Kind::Episode, entries)
    })
}

/// Where a listener who left `entry` at `position` finds it again: there, or at its start once it was over.
pub(super) fn left_at(entry: &Entry, position: f64) -> f64 {
    let end = entry.end_at.or_else(|| last_end(entry.tracks.as_deref()?));
    let start = entry.begins();
    if end.is_none_or(|end| position >= end - rules::NEARLY_OVER) { start } else { position }
}

fn last_end(tracks: &[Track]) -> Option<f64> {
    tracks.last().map(|track| track.offset + track.duration)
}

impl Player {
    // ── What it plays from ──────────────────────────────────────────────────

    pub(super) fn whole_of(&self, media: &Media) -> Option<&Whole> {
        self.whole.as_ref().filter(|whole| whole.media == *media)
    }

    /// `entry`, a chapter with all it takes to play it when only its place in the queue was known.
    pub(super) fn completed(&self, entry: Entry) -> Entry {
        let chapter = entry.item.named.chapter.filter(|_| entry.end_at.is_none());
        let whole = self.whole_of(&entry.item.named.media);
        let known = chapter.zip(whole).and_then(|(n, whole)| whole.entry(n as usize, String::new()));
        match known {
            Some(known) => Entry { start_at: known.place(entry.start_at), item: entry.item, ..known },
            None => entry,
        }
    }

    fn tracks<'a>(&'a self, entry: &'a Entry) -> Option<&'a [Track]> {
        let of_whole = self.whole_of(&entry.item.named.media).map(|whole| &whole.tracks[..]);
        of_whole.or(entry.tracks.as_deref()).filter(|tracks| !tracks.is_empty())
    }

    /// What the engine plays `entry` from, `at` seconds in.
    pub(super) fn sound(&self, entry: &Entry, at: f64, world: &mut dyn World) -> Option<Sound> {
        if entry.queue == QueueType::Music {
            return world.sound(entry);
        }
        let media = &entry.item.named.media;
        let downloaded;
        let tracks = match self.tracks(entry) {
            Some(tracks) => tracks,
            None => {
                downloaded = world.downloaded(media)?.whole.tracks;
                &downloaded[..]
            }
        };
        let track = tracks.iter().rfind(|track| track.offset <= at + ROUNDING).or(tracks.first())?;
        let part = Some(Part { from: track.offset, to: track.offset + track.duration });
        let file = world.file(media, track);
        let streamed = file.is_none();
        Some(Sound { path: file.or_else(|| world.address(media, track))?, gain: None, streamed, part })
    }

    /// Whether the server is still to say how `entry` plays, and from where.
    pub(super) fn awaits(&self, entry: &Entry) -> bool {
        entry.queue == QueueType::Spoken && self.tracks(entry).is_none() && self.settled != Some(self.changes)
    }

    fn end_of(&self, entry: &Entry) -> Option<f64> {
        entry.end_at.or_else(|| last_end(self.tracks(entry)?)).or(entry.item.duration)
    }

    /// What follows the current file without a gap, and as which entry. The way there may lead over chapters.
    pub(super) fn follows(&self, world: &mut dyn World) -> Option<(Named, Sound)> {
        let now = self.now.as_ref()?;
        let part = now.part()?;
        let mut entry = now.entry.clone();
        let mut line = self.line().into_iter();
        loop {
            let end = self.end_of(&entry)?;
            if end > part.to + ROUNDING {
                let sound = self.sound(&entry, part.to, world)?;
                let is_next = sound.part.is_some_and(|next| next.from > part.from) && self.is_loadable(&sound);
                return is_next.then_some((entry.item.named, sound));
            }
            let next = line.next().filter(|next| !self.stops_after && next.queue == QueueType::Spoken)?;
            let start = start_of(&next);
            if next.item.follows(&entry.item) && start < part.to - ROUNDING {
                entry = next;
                continue;
            }
            if end < part.to - TAIL {
                return None;
            }
            let sound = self.sound(&next, start, world)?;
            let is_whole = sound.part.is_some_and(|part| (start - part.from).abs() <= ROUNDING) && self.is_loadable(&sound);
            return is_whole.then_some((next.item.named, sound));
        }
    }

    // ── Where it ends ───────────────────────────────────────────────────────

    /// The engine came to the end of a file of the current book or episode. Whether that is the end of the entry too.
    pub(super) fn is_over_with(&mut self, part: Part, world: &mut dyn World) -> bool {
        let Some(entry) = self.now.as_ref().map(|now| now.entry.clone()) else { return true };
        let end = self.end_of(&entry);
        let has_more = end.is_some_and(|end| end > part.to + ROUNDING)
            && self.sound(&entry, part.to, world).and_then(|sound| sound.part).is_some_and(|next| next.from > part.from);
        let Some(now) = &mut self.now else { return true };
        // It plays on from there once. If that is the end again, the file is shorter than was said.
        let is_new = now.cut.is_none_or(|cut| (now.position - cut).abs() > 1.0);
        if now.position < part.to - BROKE_OFF && is_new {
            now.cut = Some(now.position);
            self.begin(world);
            return false;
        }
        let at = if has_more { part.to } else { end.unwrap_or(part.to) };
        (now.position, now.unsaid) = (at, true);
        if !has_more && self.whole_of(&entry.item.named.media).is_none_or(|whole| at >= whole.length() - TAIL) {
            // Heard to its end, however short that was.
            self.stays_here(world);
        }
        if has_more {
            self.begin(world);
        }
        !has_more
    }

    /// The chapter is over in the middle of a file.
    pub(super) fn chapter_ends(&mut self, world: &mut dyn World) {
        self.ended_well();
        let stops = std::mem::take(&mut self.stops_after);
        if stops {
            self.playing = false;
        }
        let Some(now) = &mut self.now else { return };
        let (left, at, end) = (now.entry.item.clone(), now.position, now.entry.end_at.unwrap_or(now.position));
        let (sound, tries, well) = (now.sound.clone(), now.tries, now.well);
        now.position = end;
        if !self.go_on(world) {
            return self.run_out(!stops, world);
        }
        let Some(now) = &mut self.now else { return };
        let goes_on = now.entry.item.follows(&left) && (now.position - end).abs() <= 1.0;
        if stops || !goes_on {
            return self.begin(world);
        }
        (now.stage, now.sound, now.position) = (Stage::Open, sound, at);
        (now.tries, now.well) = (tries, well);
    }

    // ── To another place in it ──────────────────────────────────────────────

    /// To `to` seconds from the start of the book or episode, into whichever chapter that falls. A seek is no play.
    pub(super) fn seek_to(&mut self, to: f64, world: &mut dyn World) {
        // Whoever goes to a place in it wants to be there.
        self.stays_here(world);
        let Some(now) = &self.now else { return };
        // Whoever goes back into a part wants to hear it, also further on in it. On the way forward it is passed over.
        if let Some(skips) = &mut self.skips {
            let part = skips.part_at(to, 0.0);
            skips.lets = if to < now.position {
                part.filter(|part| to - part.start > PASSES).map(|part| Let { start: part.start, was_in: false })
            } else {
                skips.lets.filter(|_| part.is_some_and(|part| skips.lets(&part)))
            };
        }
        self.jump_within(to, world);
    }

    fn jump_within(&mut self, to: f64, world: &mut dyn World) {
        let Some(now) = &self.now else { return };
        let Named { media, chapter, .. } = now.named().clone();
        let whole = self.whole_of(&media).cloned();
        let end = whole.as_ref().map(Whole::length).or(self.end_of(&now.entry)).unwrap_or(f64::MAX);
        // Of a book only its chapter is known at first.
        let first = match (&whole, now.entry.end_at, now.entry.item.duration) {
            (None, Some(end), Some(length)) => (end - length).max(0.0),
            _ => 0.0,
        };
        let to = to.clamp(first, (end - 1.0).max(first));
        let to = (to * 1000.0).round() / 1000.0;
        let has = (now.stage, now.sound.clone());
        if let Some((whole, from)) = whole.filter(|whole| !whole.chapters.is_empty()).zip(chapter) {
            let (from, target) = (from as usize, whole.chapter_at(to));
            let is_there = if target < from {
                self.goes_back_to(&whole, target, from, to, world)
            } else {
                target == from || self.goes_forward_to(&whole, target, world)
            };
            if !is_there {
                return;
            }
        }
        self.place_at(to, has, world);
    }

    // ── What it passes over ─────────────────────────────────────────────────

    pub(super) fn has_skips(&mut self, media: Media, parts: Vec<Skip>) {
        let lets = self.skips.as_ref().filter(|skips| skips.media == media).and_then(|skips| skips.lets);
        self.skips = Some(Skips { media, parts, lets });
    }

    pub(super) fn has_skips_of(&self, media: &Media) -> bool {
        self.skips.as_ref().is_some_and(|skips| skips.media == *media)
    }

    /// The parts of what plays that the page shows a button for.
    pub(super) fn asks(&self) -> Vec<Skip> {
        let now = self.now.as_ref().map(|now| &now.named().media);
        let skips = self.skips.as_ref().filter(|skips| Some(&skips.media) == now);
        skips.map_or(vec![], |skips| skips.parts.iter().filter(|part| part.asks).copied().collect())
    }

    /// Goes to the end of the part to pass over that has come. Whether there was one.
    pub(super) fn passes_over(&mut self, world: &mut dyn World) -> bool {
        let Some((now, skips)) = self.now.as_ref().zip(self.skips.as_mut()) else { return false };
        if now.stage != Stage::Open || now.named().media != skips.media {
            return false;
        }
        let (at, chapter_end, media) = (now.position, now.entry.end_at, skips.media.clone());
        let part = skips.part_at(at, 0.0).filter(|part| part.end - at > PASSES && !skips.lets(part));
        let Some(part) = part else {
            let is_in_it = skips.part_at(at, PASSES).is_some_and(|part| skips.lets(&part));
            skips.lets = skips.lets.filter(|lets| is_in_it || !lets.was_in);
            if let Some(lets) = skips.lets.as_mut().filter(|_| is_in_it) {
                lets.was_in = true;
            }
            return false;
        };
        // A chapter that ends in it ends as any other: it may be the last to play, or something else may come next.
        let length = self.whole_of(&media).map_or(0.0, Whole::length);
        if chapter_end.is_some_and(|end| end <= part.end && end < length - TAIL) {
            self.chapter_ends(world);
            if self.now.as_ref().is_none_or(|now| now.stage != Stage::Open) {
                return true;
            }
        }
        if let Some(skips) = &mut self.skips {
            skips.lets = Some(Let { start: part.start, was_in: true });
        }
        self.jump_within(part.end, world);
        let to = self.now.as_ref().map_or(part.end, |now| now.position);
        self.notice = Some(Notice::Passed { what: part.kind, seconds: (to - at).round(), to });
        true
    }

    fn goes_back_to(&mut self, whole: &Whole, target: usize, from: usize, to: f64, world: &mut dyn World) -> bool {
        self.say_position(!self.playing, world);
        let Some((session, now)) = self.session.as_ref().zip(self.now.as_ref()) else { return false };
        let chapters: Vec<Entry> = (target..=from).filter_map(|n| whole.entry(n, world.new_id())).collect();
        let Some(back_to) = chapters.first().map(|entry| entry.id().to_string()) else { return false };
        let ms = (to * 1000.0).round() as u64;
        let item_id = now.entry.id().to_string();
        let Some(went) = rules::went_back(session, chapters, ms, world.now()) else { return false };
        let told = Told::Position { item_id, ms, listened: 0.0, paused: !self.playing, back_to: Some(back_to) };
        self.log(vec![told], world);
        self.go(went);
        true
    }

    fn goes_forward_to(&mut self, whole: &Whole, target: usize, world: &mut dyn World) -> bool {
        self.say_position(!self.playing, world);
        let Some(session) = &self.session else { return false };
        let chapters = (0..whole.chapters.len()).filter_map(|n| whole.entry(n, world.new_id())).collect();
        let went = rules::went_on(session, chapters, target);
        let named = went.as_ref().and_then(Session::current).map(|current| current.named.clone());
        let Some((went, named)) = went.zip(named) else { return false };
        self.log(vec![Told::Started(named)], world);
        self.go(went);
        true
    }

    /// Has the engine go to `to`. `has` is what it had until now.
    fn place_at(&mut self, to: f64, has: (Stage, Option<Sound>), world: &mut dyn World) {
        let playing = self.playing;
        let Some(now) = &mut self.now else { return };
        (now.position, now.unsaid) = (to, true);
        let (stage, sound) = has;
        let in_engine = matches!(stage, Stage::Opening | Stage::Open);
        let part = sound.as_ref().filter(|_| in_engine).and_then(|sound| sound.part);
        if let Some(part) = part.filter(|part| part.from <= to + ROUNDING && to < part.to) {
            (now.stage, now.sound) = (stage, sound);
            now.aim = Some((to, world.now() + AIMS));
            self.effects.push(Effect::Seek((to - part.from).max(0.0)));
        } else if playing {
            self.begin(world);
        } else {
            now.stage = Stage::Idle;
            self.loaded = None;
            if in_engine {
                self.effects.push(Effect::Stop);
            }
        }
        if stage == Stage::Ended {
            self.asked = None;
        }
        self.moved = true;
        self.say_position(!playing, world);
    }

    /// Back in a book or an episode: to the start of its chapter, or from there to the one before. False when it is at
    /// its own start.
    pub(super) fn goes_back_in_it(&mut self, world: &mut dyn World) -> bool {
        let Some(now) = self.now.as_ref().filter(|now| now.is_spoken()) else { return false };
        let start = now.entry.begins();
        let before = now.named().chapter.and_then(|chapter| {
            let whole = self.whole_of(&now.named().media)?;
            whole.chapters.get((chapter as usize).checked_sub(1)?).map(|chapter| chapter.start)
        });
        let to = if now.position - start > BACK_RESTARTS { Some(start) } else { before };
        if let Some(to) = to {
            self.seek_to(to, world);
        }
        to.is_some()
    }

    // ── To another book or episode ──────────────────────────────────────────

    /// Plays the book or episode `media`, from `from` or from where the person is in it. Which run it is in, and where
    /// that was, the server says; what sounds goes on until then. Played on the page of its show, what is on already plays
    /// on, and the server hears of it, as what follows then goes by that page. It does after a Clear too, as only a play
    /// has anything follow again.
    pub(super) fn play_item(&mut self, media: Media, from: Option<f64>, of: Option<Of>, world: &mut dyn World) {
        let Some(session) = &self.session else { return };
        let is_on = session.queues.spoken.current.as_ref().is_some_and(|item| item.named.media == media);
        let is_cleared = session.queues.spoken.cleared;
        if is_on {
            if session.active != QueueType::Spoken {
                self.switch(QueueType::Spoken, world);
            }
            if let Some(from) = from {
                // What follows the place it goes to is only queued once it plays.
                let at = self.now.as_ref().map(|now| left_at(&now.entry, now.position));
                if let Some(at) = at.filter(|_| is_cleared) {
                    self.says_played(media.clone(), None, at, world);
                }
                self.seek_to(from, world);
            }
            let of = of.filter(|of| of.sort.is_some());
            let is_news = of.is_some() || self.session.as_ref().is_some_and(|session| session.queues.spoken.cleared);
            self.page = is_news.then_some((media, of));
            return self.play(world);
        }
        if world.downloaded(&media).is_some() {
            return self.chooses(Chosen { media: Some(media), from, of, listen: None, told: None }, world);
        }
        self.asks_for_item(Chosen { media: Some(media), from, of, listen: None, told: None }, world);
    }

    /// Plays the book or show `media` in another listen of it than the latest, from that one's place. Only the server can
    /// do that, and it is told only once it is there: told late, it would take the person from where they went on since.
    pub(super) fn play_listen(&mut self, media: Media, listen: Listen, world: &mut dyn World) {
        if self.session.is_none() {
            return;
        }
        let plays = (listen.media == media).then(|| media.clone());
        self.asks_if_there(plays, Chosen { media: Some(media), from: None, of: None, listen: Some(listen), told: None }, world);
    }

    /// Plays the mix `list`, from its title `start` or from the one whose turn it is. What that plays only the server
    /// knows, and it keeps the queue going from then on.
    pub(super) fn play_mix(&mut self, list: String, start: Option<Media>, world: &mut dyn World) {
        if self.session.is_none() {
            return;
        }
        let of = Some(Of { kind: OfKind::List, media: None, list: Some(list), at: None, sort: None, seed: None });
        self.asks_if_there(None, Chosen { media: start, from: None, of, listen: None, told: None }, world);
    }

    /// Plays the episode or the show `media`, or goes on with it, and then its radio. Only the server has that, so with
    /// none there nothing changes. The episode that is on already plays on without a break.
    pub(super) fn play_spoken_radio(&mut self, media: Media, world: &mut dyn World) {
        if self.session.is_none() {
            return;
        }
        let is_on = self.now.as_ref().is_some_and(|now| now.named().media == media && now.stage != Stage::Ended);
        let of = Some(Of { kind: OfKind::Radio, media: Some(media.clone()), list: None, at: None, sort: None, seed: None });
        self.asks_if_there(None, Chosen { media: Some(media), from: None, of, listen: None, told: None }, world);
        self.asked.iter_mut().for_each(|asked| asked.is_on = is_on);
    }

    /// Tells the server of what was `chosen` once it is known to be there, to play `plays`.
    fn asks_if_there(&mut self, plays: Option<Media>, chosen: Chosen, world: &mut dyn World) {
        self.ask(Wanted::Item(plays), true, world);
        if let Some(asked) = &mut self.asked {
            asked.chosen = Some(chosen);
        }
        self.turn += 1;
        self.effects.push(Effect::ReadSession { after: Duration::ZERO });
        self.effects.push(Effect::Wake { after: Duration::from_millis(ANSWER_WITHIN as u64), turn: self.turn });
    }

    /// The server has gone to the listen that was picked, and this goes there too: when it is still waited for, and also
    /// once that was given up, as what is on is not in the server's queue any more. Whether it did.
    pub(super) fn comes_to_pick(&mut self, current: Option<&Entry>, awaited: bool, world: &mut dyn World) -> bool {
        // What a mix or a radio plays is taken as any item that the server picks.
        let picked = self.picked.take().and_then(|picked| picked.media);
        let plays = match &self.asked {
            _ if !self.waits_for_item() => None,
            Some(asked) if asked.picks => Some(asked.plays),
            _ => return false,
        };
        let Some((picked, current)) = picked.zip(current).filter(|_| !self.lent) else { return false };
        let is_there = picked == current.item.named.media;
        let is_left = |now: &Now| now.named().media == picked && now.entry.id() != current.id();
        let is_elsewhere = self.now.as_ref().is_some_and(is_left);
        let awaited = awaited && plays.is_some();
        if !(awaited || is_there && (plays.is_some() || is_elsewhere)) {
            return false;
        }
        (self.unsure, self.held_back) = (None, false);
        self.over();
        if awaited && self.now.as_ref().is_some_and(|now| now.is_spoken()) {
            self.remember_left();
        }
        world.notes(&current.item.named.media, Noted::Picked);
        self.put(Some(current.clone()));
        (self.asked, self.moved) = (None, true);
        self.playing = plays.unwrap_or(self.playing);
        self.begin(world);
        true
    }

    /// The server will not do the commands `ids`. Of what was picked, that is said.
    pub(super) fn is_dropped(&mut self, ids: &[String], world: &mut dyn World) {
        let Some(Picked { refused, .. }) = self.picked.take_if(|picked| ids.contains(&picked.id)) else { return };
        self.has_no_pick(world);
        if self.waits_for_item() && self.asked.as_ref().is_some_and(|asked| asked.picks) {
            self.gives_up(refused, world);
        }
    }

    /// The server does not go to the listen that was picked, and hears of what is on instead, where it was not told.
    pub(super) fn has_no_pick(&mut self, world: &mut dyn World) {
        self.picked = None;
        let now = self.now.as_ref().filter(|_| std::mem::take(&mut self.held_back));
        if let Some(named) = now.filter(|now| now.is_spoken()).map(|now| now.named().clone()) {
            self.log(vec![Told::Started(named)], world);
            self.changes += 1;
        }
    }

    /// Has the server play what was `chosen`, and say from where. Answers with the command's id.
    pub(super) fn asks_for_item(&mut self, chosen: Chosen, world: &mut dyn World) -> String {
        let is_mix = chosen.is_mix();
        let Chosen { media, from, of, listen, .. } = chosen;
        self.say_position(!self.playing, world);
        // The server picks the episode of a show, and what a mix or a radio plays.
        let is_open = is_mix || match &listen {
            Some(listen) => media.as_ref() != Some(&listen.media),
            None => of.as_ref().is_some_and(|of| of.media == media),
        };
        let refs = media.iter().map(|media| Added { media: media.clone(), item_id: None }).collect();
        let from = from.map(|from| (from * 1000.0).round() as u64);
        let id = world.new_id();
        let listen = listen.map(|listen| listen.id);
        let told = Told::Add { refs, how: How::Now, start: None, from, of, shuffle: None, listen };
        self.log_as(vec![(id.clone(), told, None)], world);
        self.changes += 1;
        self.ask(Wanted::Item(media.filter(|_| !is_open)), true, world);
        self.turn += 1;
        self.effects.push(Effect::Wake { after: Duration::from_millis(ANSWER_WITHIN as u64), turn: self.turn });
        id
    }

    /// Tells the server that the current item was played, and on which page, once it is known where in it that is: the
    /// place told counts as the newest there is.
    pub(super) fn says_page(&mut self, world: &mut dyn World) {
        if self.page.is_none() || self.unsure.is_some() || self.now.as_ref().is_some_and(|now| now.stage == Stage::Asking) {
            return;
        }
        let Some((media, of)) = self.page.take() else { return };
        let Some(now) = self.now.as_ref().filter(|now| self.playing && now.named().media == media) else { return };
        let at = now.position;
        self.says_played(media, of, at, world);
    }

    /// Tells the server that `media`, which is on, was played `at` seconds in. After a Clear it goes on as anything
    /// played does.
    fn says_played(&mut self, media: Media, of: Option<Of>, at: f64, world: &mut dyn World) {
        self.say_position(!self.playing, world);
        let from = Some((at * 1000.0).round() as u64);
        let id = world.new_id();
        let whole = self.whole_of(&media).and_then(|whole| block_of(whole, &id));
        let chapters = whole.into_iter().flat_map(|block| block.things).flat_map(|thing| thing.entries).collect();
        let refs = vec![Added { media, item_id: None }];
        let told = Told::Add { refs, how: How::Now, start: None, from, of, shuffle: None, listen: None };
        self.log_as(vec![(id, told, None)], world);
        if let Some(session) = self.session.as_ref().filter(|session| session.queues.spoken.cleared) {
            let to = rules::played_on(session, chapters);
            self.hold(to);
        }
    }

    /// Queues a book, with its chapters, or an episode. With nothing there to follow, it plays.
    pub(super) fn queue_item(&mut self, song: Song, chapters: Vec<Chapter>, how: How, world: &mut dyn World) {
        let Some(session) = self.session.as_ref().filter(|_| self.now.is_some()) else {
            return self.play_item(song.media, None, None, world);
        };
        let id = world.new_id();
        let refs = vec![Added { media: song.media.clone(), item_id: None }];
        let Song { media, title, sub, duration, art } = song;
        let whole = Whole { media, title, by: sub, art, youtube: None, parent: None, tracks: vec![], chapters, speed: None };
        let block = block_or_episode(whole, duration, &id);
        let to = rules::added(session, how, &id, block, world.now(), world);
        let told = Told::Add { refs, how, start: None, from: None, of: None, shuffle: None, listen: None };
        self.log_as(vec![(id, told, None)], world);
        self.hold(to);
    }

    /// Whether what a person chose to play is still to come from the server.
    pub(super) fn waits_for_item(&self) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.plays && matches!(asked.what, Wanted::Item(_)))
    }

    /// The server cannot be asked now. What a person chose is given up, and what is known plays.
    pub(super) fn is_unreached(&mut self, world: &mut dyn World) {
        (self.away, self.doubts) = (true, false);
        self.plays_chosen(world);
        if self.waits_for_item() {
            self.gives_up(Notice::Unreached, world);
        }
        if self.now.as_ref().is_some_and(|now| now.stage == Stage::Asking) {
            self.plays_unasked(world);
        }
        self.goes_without(world);
        // Also when it is not waited for any more, as after a pause.
        if let Some(picked) = &self.picked {
            self.effects.push(Effect::TakeBack(picked.id.clone()));
        }
    }

    pub(super) fn gives_up(&mut self, notice: Notice, world: &mut dyn World) {
        let mut is_passed = false;
        if let Some(asked) = &mut self.asked {
            is_passed = std::mem::take(&mut asked.is_passed);
            (asked.what, asked.plays, asked.chosen) = (Wanted::Nothing, false, None);
            if let Some(picked) = self.picked.as_ref().filter(|_| std::mem::take(&mut asked.picks)) {
                self.effects.push(Effect::TakeBack(picked.id.clone()));
            }
        }
        // What played meanwhile had come to its end, or was to be left.
        if (is_passed || self.now.as_ref().is_some_and(|now| now.stage == Stage::Ended)) && self.go_on(world) {
            self.playing = true;
            self.begin(world);
        }
        self.notice = Some(notice);
    }

    /// Nobody said whether the current book or episode was heard elsewhere since.
    fn plays_unasked(&mut self, world: &mut dyn World) {
        if let Some(now) = self.now.as_ref().filter(|now| now.is_spoken()) {
            world.notes(&now.named().media, Noted::Apart);
        }
        self.plays_as_known(world);
    }

    pub(super) fn plays_as_known(&mut self, world: &mut dyn World) {
        if self.resumes_held() {
            return;
        }
        let Some(now) = &self.now else { return };
        if self.sound(&now.entry, now.position, world).is_some() {
            self.begin(world);
        } else {
            self.halt(Notice::Unreached, world);
        }
    }

    // ── Its place ───────────────────────────────────────────────────────────

    /// Plays the current item, once the server has said whether it was heard elsewhere since.
    pub(super) fn begin_where_it_was_left(&mut self, world: &mut dyn World) {
        let place = self.session.as_ref().and_then(|session| session.queues.spoken.position);
        let is_old = place.is_some_and(|place| world.now() - place.taken_at > PLACE_KEEPS);
        match self.now.as_mut().filter(|now| now.is_spoken() && (self.settled.is_none() || is_old && !now.unsaid)) {
            Some(now) if self.playing => {
                // What the engine has of it may be all that can be had, so that is kept while the server is away.
                now.is_held = self.away && now.stage == Stage::Open;
                now.stage = Stage::Asking;
                self.asks_for_it(PLACE_TAKES);
            }
            _ => self.begin(world),
        }
    }

    /// The server is to say where the current item is. After `within`, it plays as it is known.
    pub(super) fn asks_for_it(&mut self, within: Duration) {
        self.turn += 1;
        if !self.now.as_ref().is_some_and(|now| now.is_held) {
            self.loaded = None;
            self.effects.push(Effect::Stop);
        }
        self.effects.push(Effect::ReadSession { after: Duration::ZERO });
        self.effects.push(Effect::Wake { after: within, turn: self.turn });
    }

    pub(super) fn has_waited(&mut self, world: &mut dyn World) {
        if !self.asked.as_ref().and_then(|asked| asked.chosen.as_ref()).is_some_and(Chosen::is_the_servers) {
            self.plays_chosen(world);
        }
        let since = self.asked.as_ref().filter(|_| self.waits_for_item()).map(|asked| asked.since);
        if since.is_some_and(|since| world.now() - since >= ANSWER_WITHIN) {
            self.gives_up(Notice::Unreached, world);
        }
        let streams = self.now.as_ref().and_then(|now| now.sound.as_ref()).is_some_and(|sound| sound.streamed);
        match self.now.as_ref().map(|now| now.stage) {
            Some(Stage::Waiting) => self.begin(world),
            Some(Stage::Asking) => self.plays_unasked(world),
            Some(Stage::Opening) if self.away && streams => self.leaves_it_queued(world),
            _ => {}
        }
    }

    /// The server has the current item at `theirs`, and this device had it at `ours`. What sounds stays where it is.
    pub(super) fn takes_place(&mut self, theirs: Option<Position>, ours: Option<Position>, world: &mut dyn World) {
        let playing = self.playing;
        let Some(now) = self.now.as_mut().filter(|now| now.is_spoken()) else { return };
        let asks = now.stage == Stage::Asking;
        let is_newer = theirs.is_none_or(|theirs| ours.is_none_or(|ours| theirs.taken_at > ours.taken_at));
        let there = start_of(&now.entry);
        let differs = (there - now.position).abs() > 1.0;
        if (asks || !playing && now.stage != Stage::Ended) && is_newer && differs {
            let media = now.named().media.clone();
            now.position = there;
            if now.in_engine() {
                now.stage = Stage::Idle;
                self.loaded = None;
                self.effects.push(Effect::Stop);
            }
            self.moved = true;
            world.notes(&media, Noted::Moved(theirs));
        }
        if asks && playing && (differs && is_newer || !self.resumes_held()) {
            self.begin(world);
        }
    }

    /// The current book or episode cannot play on. It stays, with its place.
    pub(super) fn halt(&mut self, notice: Notice, world: &mut dyn World) {
        (self.playing, self.loaded) = (false, None);
        if let Some(now) = &mut self.now {
            (now.stage, now.tries) = (Stage::Idle, 0);
        }
        self.say_position(true, world);
        self.notice = Some(notice);
        self.effects.push(Effect::Stop);
    }

    /// Whether the current item is paused for so long that it may have been heard elsewhere.
    pub(super) fn is_long_paused(&self, world: &dyn World) -> bool {
        let place = self.session.as_ref().and_then(|session| session.queues.spoken.position);
        let is_old = place.is_some_and(|place| world.now() - place.taken_at > PLACE_KEEPS);
        is_old && self.now.as_ref().is_some_and(|now| now.is_spoken() && now.stage == Stage::Open)
    }

    pub(super) fn waits_to_try(&self) -> &'static [Duration] {
        if self.now.as_ref().is_some_and(Now::is_spoken) { &TRY_AGAIN_SPOKEN } else { &TRY_AGAIN }
    }

    // ── Its record ──────────────────────────────────────────────────────────

    /// Has the server open the one record that this listen goes into, and say all there is of a book.
    pub(super) fn keeps_record(&mut self, world: &dyn World) {
        let Some(now) = self.now.as_ref().filter(|now| now.is_spoken()) else { return };
        let media = &now.named().media;
        let has = self.record.as_ref().is_some_and(|record| {
            record.media == *media && !record.failed && world.now() - record.told <= RECORD_KEEPS
        });
        // One that failed is asked for again once the server answers something else.
        if has || self.record.as_ref().is_some_and(|record| record.media == *media && record.failed) {
            return;
        }
        self.record = Some(Record { media: media.clone(), told: world.now(), failed: false });
        self.effects.push(Effect::Plan(media.clone()));
    }

    pub(super) fn is_told(&mut self, now: i64) {
        if let Some(record) = &mut self.record {
            record.told = now;
        }
    }

    pub(super) fn is_planned(&mut self, media: Media, plan: Planned, world: &mut dyn World) {
        let Some(record) = self.record.as_mut().filter(|record| record.media == media) else { return };
        match plan {
            Planned::Whole(whole) => {
                world.notes(&media, Noted::Whole(&whole));
                // The advertisements put in may be others than in the file on this device, and so the length.
                let kept = if media.is_from_feed() { world.downloaded(&media).map(|kept| kept.whole) } else { None };
                self.whole = Some(kept.unwrap_or(*whole));
            }
            Planned::Unreached => record.failed = true,
            Planned::Refused => {}
        }
    }

    pub(super) fn tries_record_again(&mut self) {
        self.record.take_if(|record| record.failed);
    }
}
