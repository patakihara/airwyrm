//! What is outside the page: the buttons of the notification, the lock screen, a headset and a car, what Android says
//! of the sound's other users, and what all of those show. The page is needed for none of it. `android.rs` carries it
//! to and from Android, and `shell.rs` acts on it.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::line::{Media, Repeat};
use super::queue::Tap;

/// In a book or an episode, Next and Back go by this many seconds, as in `play.ts`.
const FORWARD: f64 = 15.0;
const BACK: f64 = 30.0;
/// By how many seconds what is shown may be off, and for how long. The place jumps about while the engine seeks.
const MAY_STRAY: f64 = 1.5;
const MAY_STRAY_FOR: Duration = Duration::from_secs(1);

/// Something pressed outside the page, or what becomes of the sound there.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Play,
    Pause,
    PlayPause,
    Next,
    Back,
    /// Pauses, and puts the notification away.
    Stop,
    Seek(f64),
    Shuffle(bool),
    Repeat(Repeat),
    /// A song of the library, by its id there.
    Track(i64),
    /// A book or an episode, as a car names it, and the show whose list it was tapped in.
    Item { media: Media, show: Option<Media> },
    /// Another app, or a call, has the sound. It gives it back only when that is `for_now`.
    FocusLost { for_now: bool },
    FocusGained,
    /// The headphones are gone.
    Unplugged,
}

/// How the ref of a book, a show or an episode begins.
const SPOKEN: &str = "abs:";

fn spoken(key: &str) -> Option<Media> {
    let (source, id) = key.split_once(':').filter(|(_, id)| key.starts_with(SPOKEN) && !id.is_empty())?;
    Some(Media { source: source.into(), id: id.into() })
}

impl Press {
    /// As `AuralisPlayer.kt` and the service name them.
    pub fn read(name: &str) -> Option<Press> {
        let (what, more) = name.split_once(' ').unwrap_or((name, ""));
        Some(match (what, more) {
            ("play", "") => Press::Play,
            ("play", item) if item.starts_with(SPOKEN) => {
                let (media, show) = item.split_once(" of ").map_or((item, None), |(media, show)| (media, Some(show)));
                let show = match show {
                    Some(show) => Some(spoken(show)?),
                    None => None,
                };
                Press::Item { media: spoken(media)?, show }
            }
            ("pause", "") => Press::Pause,
            ("playPause", "") => Press::PlayPause,
            ("next", "") => Press::Next,
            ("back", "") => Press::Back,
            ("stop", "") => Press::Stop,
            ("seek", to) => Press::Seek(to.parse().ok().filter(|to: &f64| to.is_finite())?),
            ("shuffle", "on") => Press::Shuffle(true),
            ("shuffle", "off") => Press::Shuffle(false),
            ("repeat", "none") => Press::Repeat(Repeat::Off),
            ("repeat", "one") => Press::Repeat(Repeat::One),
            ("repeat", "all") => Press::Repeat(Repeat::Queue),
            ("play", id) => Press::Track(id.strip_prefix("track:")?.parse().ok()?),
            ("focusLost", "") => Press::FocusLost { for_now: false },
            ("focusLost", "forNow") => Press::FocusLost { for_now: true },
            ("focusGained", "") => Press::FocusGained,
            ("unplugged", "") => Press::Unplugged,
            _ => return None,
        })
    }

    /// What a button does while `sign` is shown. None for what is no button of the player's.
    pub fn tap(self, sign: Option<&Sign>) -> Option<Tap> {
        let plays = sign.is_some_and(|sign| sign.playing);
        let by_time = sign.is_some_and(|sign| sign.skips_by_time);
        Some(match self {
            Press::Play => Tap::Play,
            Press::Pause => Tap::Pause,
            Press::PlayPause if plays => Tap::Pause,
            Press::PlayPause => Tap::Play,
            Press::Next if by_time => Tap::Skip { by: FORWARD },
            Press::Next => Tap::Next,
            Press::Back if by_time => Tap::Skip { by: -BACK },
            Press::Back => Tap::Back,
            Press::Stop => Tap::Stop,
            Press::Seek(to) => Tap::Seek { to },
            Press::Shuffle(on) => Tap::Shuffle { on },
            Press::Repeat(mode) => Tap::Repeat { mode },
            Press::Track(_) | Press::Item { .. } | Press::FocusLost { .. } | Press::FocusGained | Press::Unplugged => return None,
        })
    }
}

/// What is shown outside the page. Its position is that of the moment: Android counts on from it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sign {
    #[serde(skip)]
    pub media: Media,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// The player has it as `/api/media/...`, Android as an address or a file.
    pub art: Option<String>,
    /// In seconds.
    pub duration: Option<f64>,
    pub position: f64,
    /// It plays, or is about to.
    pub playing: bool,
    /// Whether the place moves on. Not while a song is opened or waits to be tried again.
    pub moves: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// A book or an episode: Next and Back go by seconds.
    pub skips_by_time: bool,
    pub speed: f64,
}

impl Sign {
    /// Where it is once this was shown for `passed`.
    fn position_after(&self, passed: Duration) -> f64 {
        let moves = self.playing && self.moves;
        self.position + if moves { passed.as_secs_f64() * self.speed } else { 0.0 }
    }
}

/// What was shown last, so that only what is news is shown.
#[derive(Default)]
pub struct Board {
    /// None while something else is shown there, or nobody knows what.
    last: Option<Option<(Sign, Instant)>>,
    strays_since: Option<Instant>,
}

impl Board {
    /// What to show at `now`, if `sign` is not what is there already. `placed` when its position is not only what the
    /// engine says of itself, but where the player went to.
    pub fn news(&mut self, sign: Option<Sign>, now: Instant, placed: bool) -> Option<Option<Sign>> {
        let is_there = match (&self.last, &sign) {
            (Some(None), None) => true,
            (Some(Some((last, at))), Some(sign)) => {
                let position = last.position_after(now.saturating_duration_since(*at));
                let is_same = *last == Sign { position: last.position, ..sign.clone() };
                let strays = (sign.position - position).abs() > MAY_STRAY;
                self.strays_since = self.strays_since.filter(|_| strays).or(strays.then_some(now));
                is_same && self.strays_since.is_none_or(|since| !placed && now - since < MAY_STRAY_FOR)
            }
            _ => false,
        };
        if is_there {
            return None;
        }
        self.strays_since = None;
        self.last = Some(sign.clone().map(|sign| (sign, now)));
        Some(sign)
    }

    /// Something else may be shown there from now on.
    pub fn forget(&mut self) {
        *self = Board::default();
    }

    /// Whether something of the player's is there.
    pub fn is_up(&self) -> bool {
        matches!(self.last, Some(Some(_)))
    }
}

/// Whose the buttons outside the page are, and what is shown there: Auralis's queue's, or the page's and Audion's own
/// player's as ever. Asked from Android's main thread, so nothing here waits.
#[derive(Default)]
pub struct Desk {
    /// The page controls another device, and shows what that plays.
    pub elsewhere: AtomicBool,
    is_ducked: AtomicBool,
}

impl Desk {
    /// Whether what is shown outside the page comes from here. `plays` is whether this queue has the engine.
    pub fn writes(&self, plays: bool) -> bool {
        plays && !self.elsewhere.load(Relaxed)
    }

    /// Whether `press` is for this queue. `owns` is whether it could have the engine.
    pub fn takes(&self, press: &Press, plays: bool, owns: bool) -> bool {
        match press {
            Press::Track(_) | Press::Item { .. } => owns && !self.elsewhere.load(Relaxed),
            _ => self.writes(plays),
        }
    }

    /// Whether it is this queue's sound that is to be lower for a moment.
    pub fn ducks(&self, plays: bool) -> bool {
        let ducks = self.writes(plays);
        self.is_ducked.fetch_or(ducks, Relaxed);
        ducks
    }

    /// Whether the sound was made lower here, whoever has the engine by now.
    pub fn unducks(&self) -> bool {
        self.is_ducked.swap(false, Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(title: &str, position: f64) -> Sign {
        Sign {
            media: Media { source: "jellyfin".into(), id: title.into() },
            title: title.into(),
            artist: None,
            album: None,
            art: None,
            duration: Some(200.0),
            position,
            playing: true,
            moves: true,
            shuffle: false,
            repeat: Repeat::Off,
            skips_by_time: false,
            speed: 1.0,
        }
    }

    #[test]
    fn each_press_is_read_by_its_name_and_any_other_is_not() {
        let abs = |id: &str| Media { source: "abs".into(), id: id.into() };
        let names = [
            ("play", Press::Play),
            ("pause", Press::Pause),
            ("playPause", Press::PlayPause),
            ("next", Press::Next),
            ("back", Press::Back),
            ("stop", Press::Stop),
            ("seek 12.5", Press::Seek(12.5)),
            ("shuffle on", Press::Shuffle(true)),
            ("shuffle off", Press::Shuffle(false)),
            ("repeat none", Press::Repeat(Repeat::Off)),
            ("repeat one", Press::Repeat(Repeat::One)),
            ("repeat all", Press::Repeat(Repeat::Queue)),
            ("play track:7", Press::Track(7)),
            ("play abs:b/1", Press::Item { media: abs("b/1"), show: None }),
            ("play abs:e of abs:s", Press::Item { media: abs("e"), show: Some(abs("s")) }),
            ("focusLost", Press::FocusLost { for_now: false }),
            ("focusLost forNow", Press::FocusLost { for_now: true }),
            ("focusGained", Press::FocusGained),
            ("unplugged", Press::Unplugged),
        ];
        for (name, press) in names {
            assert_eq!(Press::read(name), Some(press));
        }
        let others = ["", "love", "seek", "seek x", "seek NaN", "shuffle", "play album:7", "play track:x", "next 2"];
        for name in others.into_iter().chain(["play abs:", "play show:abs:s", "play abs:e of x", "play jellyfin:a"]) {
            assert_eq!(Press::read(name), None, "{name}");
        }
    }

    #[test]
    fn the_one_button_for_play_and_pause_goes_by_what_is_shown() {
        assert_eq!(Press::PlayPause.tap(Some(&sign("a", 0.0))), Some(Tap::Pause));
        assert_eq!(Press::PlayPause.tap(Some(&Sign { playing: false, ..sign("a", 0.0) })), Some(Tap::Play));
        assert_eq!(Press::PlayPause.tap(None), Some(Tap::Play));
    }

    #[test]
    fn next_and_back_go_by_song_and_in_a_book_by_seconds_and_no_further_than_its_ends() {
        assert_eq!(Press::Next.tap(Some(&sign("a", 40.0))), Some(Tap::Next));
        assert_eq!(Press::Back.tap(Some(&sign("a", 40.0))), Some(Tap::Back));
        let book = |position| Sign { skips_by_time: true, ..sign("book", position) };
        assert_eq!(Press::Next.tap(Some(&book(40.0))), Some(Tap::Skip { by: 15.0 }));
        assert_eq!(Press::Back.tap(Some(&book(40.0))), Some(Tap::Skip { by: -30.0 }));
    }

    #[test]
    fn a_song_that_plays_on_is_shown_once_and_every_change_of_it_again() {
        let (mut board, start) = (Board::default(), Instant::now());
        let after = |seconds: f64| start + Duration::from_secs_f64(seconds);
        assert!(board.news(Some(sign("a", 0.0)), start, false).is_some());
        assert!(board.is_up());
        for at in [0.1, 5.0, 60.0] {
            assert_eq!(board.news(Some(sign("a", at)), after(at), false), None);
        }
        let paused = Sign { playing: false, ..sign("a", 60.0) };
        assert_eq!(board.news(Some(paused.clone()), after(60.0), false), Some(Some(paused.clone())));
        // Paused, it stays where it is.
        assert_eq!(board.news(Some(paused), after(90.0), false), None);
        assert!(board.news(Some(sign("b", 0.0)), after(91.0), false).is_some());
        assert!(board.news(Some(Sign { shuffle: true, ..sign("b", 0.0) }), after(91.0), false).is_some());
        assert_eq!(board.news(None, after(92.0), false), Some(None));
        assert!(!board.is_up());
        assert_eq!(board.news(None, after(93.0), false), None);
    }

    #[test]
    fn the_place_is_shown_again_once_it_is_elsewhere_for_a_while() {
        let (mut board, start) = (Board::default(), Instant::now());
        let after = |seconds: f64| start + Duration::from_secs_f64(seconds);
        board.news(Some(sign("a", 0.0)), start, false);
        // As it is for a moment while the engine seeks.
        assert_eq!(board.news(Some(sign("a", 90.0)), after(1.0), false), None);
        assert_eq!(board.news(Some(sign("a", 1.2)), after(1.2), false), None);
        // Unless the player went there.
        assert!(board.news(Some(sign("a", 90.0)), after(1.3), true).is_some());
        assert!(board.news(Some(sign("a", 1.3)), after(1.3), true).is_some());
        // The song began anew, or the sound stood still.
        assert_eq!(board.news(Some(sign("a", 5.0)), after(10.0), false), None);
        assert_eq!(board.news(Some(sign("a", 6.0)), after(11.0), false), Some(Some(sign("a", 6.0))));
        assert_eq!(board.news(Some(sign("a", 7.0)), after(12.0), false), None);
        // A place that does not move on stays where it was shown.
        let opens = Sign { moves: false, ..sign("b", 0.0) };
        board.news(Some(opens.clone()), after(13.0), false);
        assert_eq!(board.news(Some(opens), after(30.0), false), None);
        // Twice as fast, it moves on twice as fast.
        board.news(Some(Sign { speed: 2.0, ..sign("c", 0.0) }), after(31.0), false);
        assert_eq!(board.news(Some(Sign { speed: 2.0, ..sign("c", 20.0) }), after(41.0), false), None);
    }

    #[test]
    fn all_is_shown_again_after_something_else_was_there() {
        let (mut board, now) = (Board::default(), Instant::now());
        assert_eq!(board.news(None, now, false), Some(None));
        board.news(Some(sign("a", 0.0)), now, false);
        board.forget();
        assert!(board.news(Some(sign("a", 0.0)), now, false).is_some());
    }

    #[test]
    fn one_alone_shows_what_plays_and_has_the_buttons() {
        let desk = Desk::default();
        assert!(desk.writes(true) && desk.takes(&Press::Next, true, true));
        // The switch is off, or Audion's queue plays.
        assert!(!desk.writes(false) && !desk.takes(&Press::Next, false, true));
        // The page controls another device.
        desk.elsewhere.store(true, Relaxed);
        assert!(!desk.writes(true) && !desk.takes(&Press::Next, true, true) && !desk.takes(&Press::Track(1), true, true));
    }

    #[test]
    fn a_song_tapped_in_a_car_is_taken_while_audion_s_queue_plays_too() {
        let desk = Desk::default();
        assert!(desk.takes(&Press::Track(1), false, true));
        assert!(!desk.takes(&Press::Track(1), false, false));
    }

    #[test]
    fn the_sound_that_was_made_lower_here_is_made_louder_here_whoever_plays() {
        let desk = Desk::default();
        assert!(!desk.unducks());
        assert!(!desk.ducks(false) && !desk.unducks());
        assert!(desk.ducks(true) && desk.ducks(true));
        assert!(desk.unducks() && !desk.unducks());
    }
}
