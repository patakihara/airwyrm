//! The player while the server is away.

use super::super::super::line::{Context, Group};
use super::spoken::*;
use super::*;

const UNREACHED: &str = "HTTP status server error (502 Bad Gateway) for url (http://127.0.0.1/x)";

impl Bench {
    /// a plays with `queued` after it, of all of which only `on_phone` are on this device, and the server is away.
    fn cut_off(queued: &[&str], on_phone: &[&'static str]) -> Bench {
        Bench::cut_off_in(queue_with(queued, &[]), on_phone)
    }

    fn cut_off_in(session: Session, on_phone: &[&'static str]) -> Bench {
        let mut bench = Bench { is_brief: true, ..Bench::with(session) };
        bench.world.on_phone = on_phone.to_vec();
        bench.taps(Tap::Play);
        bench.hears("a", 1.0);
        bench.loses_the_server();
        bench
    }

    /// The server is away before the engine had got anything of the next song.
    fn loses_the_server(&mut self) -> Vec<String> {
        self.player.loaded = None;
        self.does(Event::Unreached)
    }

    /// The song `title` plays well to its end, with nothing loaded.
    fn ends(&mut self, title: &str) -> Vec<String> {
        self.hears_on(title, 0, 6);
        self.does(Event::Finished)
    }

    fn ends_the_episode(&mut self) -> Vec<String> {
        self.hears("e", 59.0);
        self.does(Event::Finished)
    }

    /// The server answers, and has the session as it is here.
    fn returns(&mut self) -> Vec<String> {
        let session = self.player.session.clone().unwrap();
        self.answers(session)
    }
}

fn waits(title: &str) -> Option<Notice> {
    Some(Notice::Waits { title: title.into() })
}

fn offline(title: &str) -> Option<Notice> {
    Some(Notice::Offline { title: title.into() })
}

// ── On through what is on this device ───────────────────────────────────────

#[test]
fn what_is_not_on_this_device_is_passed_over_and_stays_queued() {
    let mut bench = Bench::cut_off(&["b", "c", "d", "e"], &["a", "d"]);
    assert_eq!(bench.ends("a"), ["play d from 0"]);
    // It is put before those it passes, and only then has started, so that they are not taken for skipped.
    assert_eq!(bench.told(), ["a at 6000, 7 heard, paused", "move", "started d"]);
    assert!(matches!(&bench.told[1], Told::Move { item_id, before: Some(before) } if item_id == "d" && before == "b"));
    assert_eq!((bench.now(), bench.next()), ("d", vec!["b", "c", "e"]));
    assert_eq!(bench.notice(), waits("b"));
}

#[test]
fn that_songs_wait_is_said_once_until_the_server_was_there_again() {
    let mut bench = Bench::cut_off(&["b", "c", "d", "e", "f"], &["a", "c", "d", "f"]);
    bench.ends("a");
    assert_eq!(bench.notice(), waits("b"));
    bench.ends("c");
    assert_eq!((bench.now(), bench.notice()), ("d", None));
    bench.returns();
    bench.loses_the_server();
    bench.ends("d");
    assert_eq!((bench.now(), bench.notice()), ("f", waits("b")));
}

#[test]
fn the_next_one_on_this_device_is_loaded_ahead_and_goes_past_the_others_too() {
    let mut bench = Bench::playing();
    bench.world.on_phone = vec!["c"];
    assert_eq!(bench.loses_the_server(), ["load c"]);
    bench.advances("c");
    assert_eq!(bench.told()[1..], ["move", "started c"]);
    assert_eq!((bench.now(), bench.next()), ("c", vec!["b", "d", "p"]));
    // Back in its order as soon as it can be had.
    assert_eq!(bench.returns(), ["load b"]);
}

#[test]
fn what_the_engine_loaded_before_is_on_this_device() {
    let mut bench = Bench::playing();
    assert_eq!(bench.does(Event::Unreached), [""; 0]);
    bench.advances("b");
    assert_eq!((bench.now(), bench.told()[1..].to_vec()), ("b", vec!["started b".to_string()]));
    // The one after it is not.
    assert!(bench.player.loaded.is_none());
}

#[test]
fn a_song_that_breaks_off_plays_again_after_the_one_that_takes_its_place() {
    let mut bench = Bench::cut_off(&["b", "c"], &["c"]);
    bench.hears("a", 40.0);
    assert_eq!(bench.does(broken_off()), ["stop", "play c from 0"]);
    assert_eq!(bench.told(), ["a at 40000, 2 heard, paused", "move", "started c", "add 1 next"]);
    assert_eq!((bench.now(), bench.next(), bench.notice()), ("c", vec!["a", "b"], waits("b")));
    assert_eq!(bench.state(), (true, true));
}

#[test]
fn it_plays_again_before_all_that_was_put_next_too() {
    let mut session = queue_with(&["b", "c"], &[]);
    session.style = Style::Auralis;
    session.queues.music.user.iter_mut().for_each(|item| item.asked = Some(super::super::super::line::Put::Next));
    let mut bench = Bench::cut_off_in(session, &["c"]);
    bench.does(broken_off());
    assert_eq!(bench.told()[1..], ["move", "started c", "add 1 next", "move"]);
    assert_eq!((bench.now(), bench.next()), ("c", vec!["a", "b"]));
}

#[test]
fn a_song_chosen_that_cannot_be_had_waits_behind_what_can() {
    let mut bench = Bench::cut_off(&[], &["z"]);
    let taps = play_whole(&["w", "x", "y", "z"], 1, Page::Album(1));
    // The network may be back, so it is tried.
    assert_eq!(bench.taps(taps), ["play x from 0"]);
    assert_eq!(bench.fails("x", UNREACHED), ["stop", "play z from 0"]);
    assert_eq!((bench.now(), bench.next()), ("z", vec!["x", "y"]));
}

#[test]
fn with_no_word_of_the_server_yet_it_is_asked_and_then_gone_on_without() {
    let mut bench = Bench { is_brief: true, ..Bench::playing() };
    bench.world.on_phone = vec!["d"];
    bench.taps(Tap::Next);
    assert_eq!(bench.fails("b", UNREACHED), ["stop", "wake in 2", "read in 0"]);
    let turn = bench.player.turn;
    assert_eq!(bench.does(Event::Unreached), ["play d from 0"]);
    assert_eq!((bench.now(), bench.next()), ("d", vec!["b", "c", "p"]));
    assert_eq!(bench.does(Event::Woken { turn }), [""; 0]);
}

#[test]
fn a_server_that_says_nothing_through_all_tries_is_away() {
    let mut bench = Bench { is_brief: true, ..Bench::playing() };
    bench.world.on_phone = vec!["c"];
    bench.taps(Tap::Next);
    for _ in 0..2 {
        bench.fails("b", UNREACHED);
        bench.wakes();
    }
    assert_eq!(bench.fails("b", UNREACHED), ["stop", "play c from 0"]);
    assert_eq!((bench.now(), bench.next(), bench.notice()), ("c", vec!["b", "d", "p"], waits("b")));
}

#[test]
fn a_song_that_takes_long_to_open_is_not_waited_for_once_the_server_is_away() {
    let mut bench = Bench { is_brief: true, ..Bench::playing() };
    bench.world.on_phone = vec!["c"];
    bench.taps(Tap::Next);
    assert_eq!(bench.does(Event::Unreached), ["wake in 5"]);
    assert_eq!(bench.wakes(), ["play c from 0"]);
    assert_eq!(bench.next(), ["b", "d", "p"]);
    // One that opened by then plays on.
    let mut bench = Bench { is_brief: true, ..Bench::playing() };
    bench.taps(Tap::Next);
    bench.does(Event::Unreached);
    bench.hears("b", 0.5);
    assert_eq!(bench.wakes(), [""; 0]);
    assert_eq!(bench.now(), "b");
    // And one paused meanwhile does not have another play.
    bench.returns();
    bench.taps(Tap::Next);
    bench.does(Event::Unreached);
    bench.taps(Tap::Pause);
    bench.world.on_phone = vec!["d"];
    assert_eq!(bench.wakes(), ["stop"]);
    assert_eq!((bench.now(), bench.state()), ("c", (false, false)));
}

#[test]
fn a_song_that_is_broken_is_no_reason_to_queue_it_again() {
    let mut bench = Bench::cut_off(&["b", "c", "d"], &["b", "d"]);
    bench.taps(Tap::Next);
    assert_eq!(bench.fails("b", "Permission denied"), ["stop", "play d from 0"]);
    assert_eq!(bench.next(), ["c"]);
}

#[test]
fn next_and_back_go_by_what_is_on_this_device() {
    let mut bench = Bench::cut_off(&["b", "c", "d"], &["a", "c", "d"]);
    assert_eq!(bench.taps(Tap::Next), ["play c from 0"]);
    bench.hears("c", 1.0);
    assert_eq!(bench.taps(Tap::Back), ["play a from 0"]);
    assert_eq!(bench.next(), ["c", "b", "d"]);
    // What cannot be had again is not gone back to, nor is the server asked what was.
    let mut bench = Bench::cut_off(&["b", "c"], &["b"]);
    bench.taps(Tap::Next);
    bench.hears("b", 2.0);
    assert_eq!(bench.taps(Tap::Back), ["seek 0"]);
    assert_eq!((bench.now(), bench.told()), ("b", vec!["b at 0, 1 heard".to_string()]));
}

#[test]
fn a_back_that_the_server_never_answered_begins_the_song_anew() {
    let mut bench = Bench { is_brief: true, ..Bench::playing() };
    bench.world.on_phone = vec!["b"];
    bench.hears("a", 2.0);
    bench.taps(Tap::Back);
    assert_eq!(bench.told(), ["a at 2000, 2 heard, paused", "back"]);
    assert!(bench.does(Event::Unreached).contains(&"seek 0".to_string()));
    assert_eq!((bench.now(), bench.state()), ("a", (true, false)));
    // The server went back once it heard of that, and is told what plays.
    bench.answers(queue_with(&["b"], &[]).clone_with_current("x"));
    assert_eq!((bench.now(), bench.told()), ("a", vec!["started a".to_string()]));
}

impl Session {
    fn clone_with_current(mut self, title: &str) -> Session {
        self.queues.music.current = Some(song(title).item);
        self.currents.music = Some(song(title));
        self
    }
}

// ── Where nothing is left ───────────────────────────────────────────────────

#[test]
fn with_nothing_left_a_song_by_chance_plays_and_the_queue_waits() {
    let mut bench = Bench::cut_off(&["b", "c"], &["a", "x", "y"]);
    bench.world.by_chance = vec!["a", "x", "y"];
    assert_eq!(bench.ends("a"), ["play x from 0"]);
    assert_eq!(bench.told(), ["a at 6000, 7 heard, paused", "add 1 now"]);
    assert_eq!((bench.now(), bench.next(), bench.notice()), ("x", vec!["b", "c"], waits("b")));
    assert_eq!(bench.ends("x"), ["play y from 0"]);
    // Back in its order once it can be had.
    assert_eq!(bench.hears("y", 1.0), [""; 0]);
    assert_eq!(bench.returns(), ["load b"]);
}

#[test]
fn what_back_was_pressed_on_waits_too_when_one_by_chance_plays() {
    let mut bench = Bench { is_brief: true, ..Bench::playing() };
    bench.world.on_phone = vec!["a", "x"];
    bench.world.by_chance = vec!["x"];
    // b had streamed.
    bench.advances("b");
    bench.hears("b", 1.0);
    bench.loses_the_server();
    bench.taps(Tap::Back);
    assert_eq!((bench.now(), bench.next()), ("a", vec!["b", "c", "d", "p"]));
    assert_eq!(bench.ends("a"), ["play x from 0"]);
    assert_eq!((bench.now(), bench.next()), ("x", vec!["b", "c", "d"]));
    // A pick of Autoplay's that is on this device is no other.
    let mut bench = Bench { is_brief: true, ..Bench::plays(queue_with(&["b"], &["p"])) };
    bench.world.on_phone = vec!["a", "p"];
    bench.advances("b");
    bench.hears("b", 1.0);
    bench.loses_the_server();
    bench.taps(Tap::Back);
    assert_eq!(bench.ends("a"), ["play p from 0"]);
    assert_eq!((bench.now(), bench.next()), ("p", vec!["b"]));
}

#[test]
fn next_plays_one_by_chance_too_and_one_that_breaks_gives_way_to_it() {
    let mut bench = Bench::cut_off(&["b"], &["x"]);
    bench.world.by_chance = vec!["x"];
    assert_eq!(bench.taps(Tap::Next), ["play x from 0"]);
    let mut bench = Bench::cut_off(&["b"], &["x"]);
    bench.world.by_chance = vec!["x"];
    assert_eq!(bench.does(broken_off()), ["stop", "play x from 0"]);
    assert_eq!(bench.next(), ["a", "b"]);
}

#[test]
fn with_autoplay_off_it_pauses_and_says_why_and_the_next_press_plays_on() {
    let mut bench = Bench::cut_off(&["b", "c"], &["a"]);
    assert_eq!(bench.ends("a"), ["stop"]);
    assert_eq!((bench.now(), bench.state(), bench.notice()), ("a", (false, false), offline("a")));
    assert!(!bench.player.is_to_play());
    // It is there again, and nothing starts by itself.
    assert_eq!(bench.returns(), [""; 0]);
    assert_eq!(bench.state(), (false, false));
    assert_eq!(bench.taps(Tap::Play), ["play b from 0"]);
    assert_eq!(bench.next(), ["c"]);
}

#[test]
fn a_press_while_it_is_still_away_asks_and_then_says_so_again() {
    let mut bench = Bench::cut_off(&["b"], &["a"]);
    bench.ends("a");
    assert_eq!(bench.taps(Tap::Play), ["read in 0"]);
    assert_eq!(bench.notice(), None);
    assert_eq!(bench.does(Event::Unreached), [""; 0]);
    assert_eq!((bench.state(), bench.notice()), ((false, false), offline("a")));
    assert!(!bench.player.is_to_play());
    // This time it answers.
    bench.taps(Tap::Play);
    assert_eq!(bench.returns(), ["play b from 0"]);
}

#[test]
fn the_end_of_the_queue_with_no_word_of_the_server_yet_is_decided_once_there_is() {
    let mut bench = Bench { is_brief: true, ..Bench::plays(queue_with(&[], &[])) };
    bench.world.by_chance = vec!["x"];
    assert_eq!(bench.does(Event::Finished), ["stop", "read in 0"]);
    assert_eq!(bench.does(Event::Unreached), ["play x from 0"]);
    let mut bench = Bench { is_brief: true, ..Bench::plays(queue_with(&[], &[])) };
    bench.does(Event::Finished);
    assert_eq!(bench.does(Event::Unreached), [""; 0]);
    assert_eq!((bench.state(), bench.notice()), ((false, false), offline("a")));
    // With nothing waiting, a press plays the last song once more.
    bench.world.on_phone = vec!["a"];
    assert_eq!(bench.taps(Tap::Play), ["play a from 0"]);
}

#[test]
fn a_song_that_breaks_off_with_nothing_to_take_its_place_keeps_it() {
    let mut bench = Bench::cut_off(&["b"], &[]);
    bench.hears("a", 40.0);
    assert_eq!(bench.does(broken_off()), ["stop", "stop"]);
    assert_eq!((bench.now(), bench.state(), bench.notice()), ("a", (false, false), offline("a")));
    bench.returns();
    assert_eq!(bench.taps(Tap::Play), ["play a from 40"]);
}

#[test]
fn it_stops_after_this_one_and_nothing_takes_its_place() {
    let mut bench = Bench::cut_off(&["b"], &["a", "x"]);
    bench.world.by_chance = vec!["x"];
    bench.taps(Tap::StopAfterThis { on: true });
    bench.ends("a");
    assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
    // Nor when that comes out only then.
    let mut bench = Bench { is_brief: true, ..Bench::plays(queue_with(&[], &[])) };
    bench.world.by_chance = vec!["x"];
    bench.taps(Tap::StopAfterThis { on: true });
    assert_eq!(bench.does(Event::Finished), ["stop", "read in 0"]);
    assert_eq!(bench.does(Event::Unreached), [""; 0]);
    assert_eq!((bench.now(), bench.state()), ("a", (false, false)));
}

#[test]
fn a_song_of_autoplay_s_is_told_as_played_now_and_is_not_queued_when_it_breaks() {
    let mut bench = Bench::cut_off_in(queue_with(&["b"], &["p", "q"]), &["a", "p"]);
    assert_eq!(bench.ends("a"), ["play p from 0"]);
    // Started, it would take b with it.
    assert_eq!(bench.told()[1..], ["add 1 now"]);
    assert_eq!((bench.now(), bench.next()), ("p", vec!["b"]));
    // One that streams.
    let mut bench = Bench { is_brief: true, ..Bench::plays(queue_with(&[], &["p", "q"])) };
    bench.world.on_phone = vec!["q"];
    bench.advances("p");
    bench.does(Event::Unreached);
    assert_eq!(bench.does(broken_off()), ["stop", "play q from 0"]);
    assert_eq!(bench.next(), [""; 0]);
}

// ── Repeat, and the two queues ──────────────────────────────────────────────

#[test]
fn a_queue_that_repeats_goes_round_through_what_there_is() {
    let mut bench = Bench::cut_off(&["b", "c", "d"], &["a", "c"]);
    bench.world.by_chance = vec!["x"];
    bench.taps(one(Repeat::Queue));
    bench.ends("a");
    assert_eq!((bench.now(), bench.next()), ("c", vec!["b", "d", "a", "c"]));
    assert_eq!(bench.ends("c"), ["play a from 0"]);
    assert_eq!((bench.now(), bench.next()), ("a", vec!["b", "d", "c", "a"]));
    // The only one there is plays over and over, and those that wait are not passed over by that.
    let mut bench = Bench::cut_off(&["b"], &["a"]);
    bench.taps(one(Repeat::Queue));
    let begun = bench.shown.as_ref().unwrap().begun;
    assert_eq!(bench.ends("a"), ["play a from 0"]);
    assert_eq!((bench.told(), bench.next()), (vec!["a at 6000, 7 heard, paused".to_string()], vec!["b", "a"]));
    assert_eq!((bench.shown.as_ref().unwrap().begun, bench.shown.as_ref().unwrap().position), (begun + 1, 0.0));
    assert_eq!(bench.over(), ["a from -1000, 7 to 6"]);
    // With none, it does not go on to any other.
    let mut bench = Bench::cut_off(&["b"], &["x"]);
    bench.world.by_chance = vec!["x"];
    bench.taps(one(Repeat::Queue));
    bench.does(broken_off());
    assert_eq!((bench.now(), bench.state(), bench.notice()), ("a", (false, false), offline("a")));
}

#[test]
fn music_goes_on_past_an_episode_put_next_that_cannot_be_had() {
    let mut session = with_spoken(queue_with(&["b", "c"], &[]), None, vec![episode("e")]);
    session.switch_after_current = Some(QueueType::Spoken);
    session.upcoming = vec![episode("e")];
    let mut bench = Bench::cut_off_in(session, &["a", "b"]);
    assert_eq!(bench.ends("a"), ["play b from 0"]);
    assert_eq!(bench.told()[1..], ["started b"]);
    // It still comes next.
    assert_eq!((bench.now(), bench.next()), ("b", vec!["e"]));
    // Nor is one waited for that only the server knows the place of.
    let mut bench = Bench::cut_off(&["b"], &["a", "b"]);
    bench.taps(Tap::QueueItem { item: listed("talk"), chapters: vec![], how: How::Next });
    assert_eq!(bench.ends("a"), ["play b from 0"]);
    assert!(bench.player.session.as_ref().unwrap().queues.spoken.rest().next().is_some());
}

#[test]
fn music_called_over_once_the_podcasts_are_done_comes_before_those_that_cannot_be_had() {
    let mut called = song("b");
    called.item.called = true;
    let mut session = with_spoken(session_of(None, vec![called.clone()], vec![]), Some(episode("e")), vec![episode("f")]);
    session.active = QueueType::Spoken;
    session.switch_at_end = Some(QueueType::Music);
    session.upcoming = vec![episode("f"), called];
    let mut bench = begun(session);
    bench.world.on_phone = vec!["b"];
    bench.taps(Tap::Play);
    bench.hears("e", 1.0);
    bench.loses_the_server();
    assert_eq!(bench.ends_the_episode(), ["play b from 0"]);
    assert_eq!(bench.now(), "b");
    assert!(bench.player.session.as_ref().unwrap().queues.spoken.holds("f"));
}

#[test]
fn a_song_among_those_of_an_album_stays_one_of_it() {
    let mut session = queue_with(&[], &[]);
    session.style = Style::Auralis;
    let of = |title: &str| Item { group: Some("g".into()), ..song(title).item };
    let music = &mut session.queues.music;
    music.current.as_mut().unwrap().group = Some("g".into());
    music.groups = vec![Group { id: "g".into(), from: None, shuffled: false }];
    music.context = Some(Context { group: "g".into(), from: None, items: ["b", "c", "d"].map(of).to_vec() });
    session.upcoming = ["b", "c", "d"].map(song).to_vec();
    let mut bench = Bench::cut_off_in(session, &["a", "c"]);
    bench.ends("a");
    let music = &bench.player.session.as_ref().unwrap().queues.music;
    assert_eq!(music.current.as_ref().unwrap().group.as_deref(), Some("g"));
    assert_eq!(bench.next(), ["b", "d"]);
}

// ── Books and podcasts ──────────────────────────────────────────────────────

#[test]
fn a_book_plays_on_through_the_file_it_has_and_then_waits_for_the_next() {
    let mut bench = Bench::reads(0, 38.0, vec![]);
    bench.world.on_phone = vec!["a"];
    bench.world.by_chance = vec!["a"];
    assert_eq!(bench.loses_the_server(), [""; 0]);
    bench.is_in(40.05);
    assert_eq!((bench.now(), bench.state()), ("two", (true, false)));
    bench.is_in(99.9);
    assert_eq!(bench.does(Event::Finished), ["play book@100 from 0"]);
    for after in [2, 11, 30, 60] {
        assert_eq!(bench.fails("book@100", UNREACHED), ["stop".to_string(), format!("wake in {after}")]);
        bench.wakes();
    }
    bench.fails("book@100", UNREACHED);
    assert_eq!((bench.now(), bench.at(), bench.state()), ("three", 100.0, (false, false)));
    assert_eq!(bench.notice(), Some(Notice::Halted { title: "three".into(), for_good: false }));
}

#[test]
fn a_file_that_cannot_be_had_is_not_asked_for_ahead() {
    for away in [false, true] {
        let tracks = Some(book().tracks);
        let whole = Entry { start_at: 38.0, end_at: Some(180.0), tracks, ..on_chapter(0, 38.0, vec![]).currents.spoken.unwrap() };
        let mut session = with_spoken(session_of(None, vec![], vec![]), Some(whole), vec![]);
        session.active = QueueType::Spoken;
        let mut bench = begun(session);
        if away {
            bench.does(Event::Unreached);
        }
        bench.taps(Tap::Play);
        assert_eq!(bench.is_in(38.0).contains(&"load book@100".to_string()), !away);
    }
}

#[test]
fn a_book_that_waits_plays_as_soon_as_the_server_is_there() {
    let mut bench = Bench::reads(0, 38.0, vec![]);
    bench.does(Event::Unreached);
    assert_eq!(bench.does(broken_off()), ["stop", "wake in 2"]);
    let session = on_chapter(0, 38.0, vec![]);
    assert!(bench.answers(session).contains(&"play book from 38".to_string()));
    // A stream that fails while the server is there keeps to its waits.
    bench.is_in(39.0);
    assert_eq!(bench.does(broken_off())[..2], ["stop", "wake in 11"]);
    assert_eq!(bench.answers(on_chapter(0, 38.0, vec![])), [""; 0]);
}

#[test]
fn an_episode_that_ends_leaves_the_next_queued_and_music_alone() {
    let session = with_spoken(session_of(Some(song("a")), vec![], vec![]), Some(episode("e")), vec![episode("f")]);
    let mut bench = begun(Session { active: QueueType::Spoken, upcoming: vec![episode("f")], ..session });
    bench.world.on_phone = vec!["a"];
    bench.world.by_chance = vec!["a"];
    bench.taps(Tap::Play);
    bench.hears("e", 1.0);
    bench.loses_the_server();
    assert_eq!(bench.ends_the_episode(), ["stop"]);
    assert_eq!((bench.now(), bench.next(), bench.notice()), ("e", vec!["f"], offline("e")));
    bench.returns();
    assert_eq!(bench.taps(Tap::Play), ["play f from 0"]);
}

#[test]
fn what_the_engine_has_of_a_book_is_kept_while_the_server_is_asked_for_its_place() {
    let mut bench = Bench::reads(0, 20.0, vec![]);
    bench.does(Event::Unreached);
    bench.taps(Tap::Pause);
    bench.world.now += 10 * 60 * 1000;
    // It is asked as ever, for no longer than two seconds, and the engine lets go of nothing.
    assert_eq!(bench.taps(Tap::Play), ["read in 0", "wake in 2"]);
    assert_eq!(bench.does(Event::Unreached), ["resume"]);
    assert_eq!((bench.at(), bench.state()), (20.0, (true, false)));
    // Nor does a pause meanwhile.
    bench.taps(Tap::Pause);
    bench.world.now += 10 * 60 * 1000;
    bench.taps(Tap::Play);
    bench.taps(Tap::Pause);
    assert_eq!(bench.wakes(), [""; 0]);
    assert_eq!(bench.state(), (false, false));
    bench.taps(Tap::Play);
    assert_eq!(bench.does(Event::Unreached), ["resume"]);
    bench.taps(Tap::Pause);
    bench.world.now += 10 * 60 * 1000;
    // Heard further elsewhere meanwhile, it plays from there.
    bench.taps(Tap::Play);
    let mut session = on_chapter(0, 30.0, vec![]);
    session.queues.spoken.position = Some(Position { ms: 30_000, taken_at: bench.world.now });
    assert_eq!(bench.answers(session), ["play book from 30"]);
}
