//! Books and podcasts in the player.

use super::super::super::line::{Chapter, Skip, SkipKind};
use super::*;

/// A book of two files, 100 and 80 seconds long, and four chapters. The second one ends with the first file, and the
/// fourth begins in the middle of the second.
pub(super) fn book() -> Whole {
    let track = |offset: f64, duration: f64| Track {
        url: format!("/api/media/abs:book/tracks/{offset}"),
        mime: "audio/mpeg".into(),
        duration,
        offset,
        title: None,
        sub: None,
    };
    let chapter = |title: &str, start: f64, end: f64| Chapter { title: title.into(), start, end };
    Whole {
        media: Media { source: "abs".into(), id: "book".into() },
        title: "Tale".into(),
        by: Some("Ann".into()),
        art: None,
        youtube: None,
        parent: None,
        tracks: vec![track(0.0, 100.0), track(100.0, 80.0)],
        chapters: vec![
            chapter("one", 0.0, 40.0),
            chapter("two", 40.0, 100.0),
            chapter("three", 100.0, 150.0),
            chapter("four", 150.0, 180.0),
        ],
        speed: None,
    }
}

fn chapter(n: usize) -> Entry {
    book().entry(n, format!("c{n}")).unwrap()
}

/// The book is on its chapter `n`, `at` seconds in, and `next` plays after it, and then its other chapters.
pub(super) fn on_chapter(n: usize, at: f64, next: Vec<Entry>) -> Session {
    let rest: Vec<Entry> = (n + 1..4).map(chapter).collect();
    let all = [next, rest].concat();
    let current = Entry { start_at: at, ..chapter(n) };
    let mut session = with_spoken(session_of(None, vec![], all.clone()), Some(current), all);
    session.active = QueueType::Spoken;
    session.queues.spoken.position = Some(Position { ms: (at * 1000.0) as u64, taken_at: 0 });
    session
}

pub(super) fn episode(title: &str) -> Entry {
    spoken(title)
}

/// `Bench::with`, brief.
pub(super) fn begun(session: Session) -> Bench {
    Bench { is_brief: true, ..Bench::with(session) }
}

/// A song plays, with `queued` after it.
fn singing(queued: &[&str]) -> Bench {
    Bench { is_brief: true, ..Bench::plays(queue_with(queued, &[])) }
}

impl Bench {
    /// The book plays from `at`, on its chapter `n`, planned.
    pub(super) fn reads(n: usize, at: f64, next: Vec<Entry>) -> Bench {
        let mut bench = begun(on_chapter(n, at, next));
        bench.taps(Tap::Play);
        bench.is_in(at);
        bench.is_planned();
        bench
    }

    fn is_planned(&mut self) {
        let plan = Planned::Whole(Box::new(book()));
        self.does(Event::Planned { media: book().media, plan });
    }

    /// The engine plays the book, `at` seconds from its start.
    pub(super) fn is_in(&mut self, at: f64) -> Vec<String> {
        let (file, from) = if at < 100.0 { ("book", 0.0) } else { ("book@100", 100.0) };
        self.world.now += 1000;
        self.does(Event::Position { path: address(file), at: at - from, listened: 1.0 })
    }

    pub(super) fn at(&self) -> f64 {
        self.shown.as_ref().unwrap().position
    }

    fn skips(&mut self, by: f64) -> Vec<String> {
        self.taps(Tap::Skip { by })
    }

    fn places(&self) -> Vec<(u64, bool)> {
        let told = self.told.iter();
        told.filter_map(|t| if let Told::Position { ms, back_to, .. } = t { Some((*ms, back_to.is_some())) } else { None })
            .collect()
    }
}

// ── From chapter to chapter ─────────────────────────────────────────────────

#[test]
fn a_book_plays_from_where_the_person_is_in_it() {
    let mut bench = begun(on_chapter(1, 72.5, vec![]));
    assert_eq!(bench.taps(Tap::Play), ["play book from 72.5"]);
    let mut bench = begun(on_chapter(3, 160.0, vec![]));
    assert_eq!(bench.taps(Tap::Play), ["play book@100 from 60"]);
}

#[test]
fn a_seek_past_the_end_of_a_file_that_is_shorter_than_was_said_ends_it_even_as_it_opens() {
    let mut bench = begun(on_chapter(3, 155.0, vec![]));
    bench.taps(Tap::Play);
    assert_eq!(bench.taps(Tap::Seek { to: 175.0 }), ["seek 75"]);
    // The file has only 65 seconds.
    bench.does(Event::Position { path: address("book@100"), at: 65.0, listened: 0.0 });
    bench.does(Event::Finished);
    assert_eq!(bench.state(), (false, false));
}

#[test]
fn a_chapter_ends_in_the_middle_of_a_file_and_the_engine_hears_nothing_of_it() {
    let mut bench = Bench::reads(0, 38.0, vec![]);
    let begun = bench.shown.as_ref().unwrap().begun;
    assert_eq!(bench.is_in(39.9), [""; 0]);
    assert_eq!(bench.is_in(40.05), [""; 0]);
    assert_eq!((bench.now(), bench.state(), bench.at()), ("two", (true, false), 40.05));
    assert_eq!(bench.told(), ["c0 at 40000, 3 heard, paused", "started book"]);
    assert_eq!(bench.shown.as_ref().unwrap().begun, begun);
    // Its place is told on.
    bench.taps(Tap::Pause);
    assert_eq!(bench.told(), [""; 0]);
    bench.taps(Tap::Play);
    bench.is_in(41.0);
    bench.taps(Tap::Pause);
    assert_eq!(bench.told(), ["c1 at 41000, 1 heard, paused"]);
}

#[test]
fn the_next_file_of_a_book_is_ready_before_this_one_ends() {
    let mut bench = begun(on_chapter(0, 38.0, vec![]));
    bench.taps(Tap::Play);
    // Over the chapter that ends with the file.
    assert_eq!(bench.is_in(38.0), ["plan abs:book", "load book@100"]);
    bench.is_in(40.0);
    bench.is_in(99.9);
    assert_eq!(bench.advances("book@100"), ["load nothing"; 0]);
    assert_eq!((bench.now(), bench.at()), ("three", 100.0));
    assert_eq!(bench.told(), ["c1 at 100000, 1 heard, paused", "started book"]);
    assert_eq!(bench.is_in(101.0), [""; 0]);
    assert_eq!(bench.at(), 100.0);
}

#[test]
fn a_file_that_had_not_been_ready_is_begun_as_the_one_before_ends() {
    let mut bench = Bench::reads(1, 90.0, vec![]);
    bench.player.loaded = None;
    bench.is_in(99.8);
    assert_eq!(bench.does(Event::Finished)[0], "play book@100 from 0");
    assert_eq!(bench.now(), "three");
}

#[test]
fn a_chapter_goes_on_into_the_next_file() {
    let mut whole = book();
    whole.chapters[1].end = 120.0;
    whole.chapters[2].start = 120.0;
    let mut session = on_chapter(1, 90.0, vec![]);
    let long = whole.entry(1, "c1".into()).unwrap();
    session.currents.spoken = Some(Entry { start_at: 90.0, ..long });
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    assert_eq!(bench.is_in(90.0), ["plan abs:book", "load book@100"]);
    bench.is_in(99.9);
    bench.advances("book@100");
    assert_eq!((bench.now(), bench.told()), ("two", vec![]));
    bench.is_in(110.0);
    bench.taps(Tap::Pause);
    assert_eq!(bench.places(), [(110_000, false)]);
}

#[test]
fn what_was_put_next_plays_after_the_chapter() {
    let mut bench = Bench::reads(0, 38.0, vec![episode("talk")]);
    assert_eq!(bench.is_in(40.0), ["play talk from 0"]);
    assert_eq!(bench.told(), ["c0 at 40000, 2 heard, paused", "started talk"]);
    // Then the book goes on where the next chapter begins.
    bench.hears("talk", 59.0);
    bench.does(Event::Finished);
    assert_eq!((bench.now(), bench.at()), ("two", 40.0));
}

#[test]
fn after_a_song_put_next_the_book_goes_on_where_its_next_chapter_begins() {
    let mut bench = Bench::reads(1, 90.0, vec![]);
    bench.taps(Tap::PlayNext { songs: vec![listed("x")], page: None });
    bench.is_in(99.9);
    assert_eq!(bench.does(Event::Finished), ["play x from 0"]);
    bench.hears("x", 1.0);
    assert_eq!(bench.taps(Tap::Switch { queue: QueueType::Spoken }), ["play book@100 from 0"]);
    assert_eq!((bench.now(), bench.at()), ("three", 100.0));
    // And that chapter ends where it does.
    bench.is_in(149.9);
    bench.is_in(150.1);
    assert_eq!(bench.now(), "four");
}

#[test]
fn of_a_chapter_that_is_only_listed_the_server_says_where_it_begins() {
    let listed = |n: usize| Entry::bare(chapter(n).item, QueueType::Spoken);
    let mut session = with_spoken(queue_with(&[], &[]), None, vec![listed(2), listed(3)]);
    session.queues.spoken.position = Some(Position { ms: 90_000, taken_at: 5 });
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    bench.hears("a", 1.0);
    assert_eq!(bench.taps(Tap::Switch { queue: QueueType::Spoken }), ["stop", "read in 0", "wake in 30"]);
    let mut session = on_chapter(2, 100.0, vec![]);
    session.queues.spoken.position = Some(Position { ms: 100_000, taken_at: 5 });
    assert_eq!(bench.answers(session)[0], "play book@100 from 0");
    assert_eq!((bench.now(), bench.at()), ("three", 100.0));
}

#[test]
fn a_song_is_not_made_ready_behind_a_book_nor_the_other_way_round() {
    let mut session = on_chapter(3, 175.0, vec![]);
    session.upcoming = vec![song("b")];
    session.queues.music.user = vec![song("b").item];
    let mut bench = Bench::reads(3, 175.0, vec![]);
    bench.answers(session);
    assert_eq!(bench.is_in(179.0), [""; 0]);
    let mut session = queue_with(&[], &[]);
    session.upcoming = vec![episode("talk")];
    session.queues.spoken.user = vec![Item { called: true, ..episode("talk").item }];
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    assert_eq!(bench.hears("a", 1.0), [""; 0]);
    assert_eq!(bench.does(Event::Finished), ["play talk from 0"]);
}

#[test]
fn the_player_stops_after_a_chapter_in_the_middle_of_a_file() {
    let mut bench = Bench::reads(0, 38.0, vec![]);
    bench.taps(Tap::StopAfterThis { on: true });
    assert_eq!(bench.is_in(40.0), ["stop"]);
    assert_eq!((bench.now(), bench.state(), bench.at()), ("two", (false, false), 40.0));
    assert_eq!(bench.taps(Tap::Play), ["play book from 40"]);
}

#[test]
fn a_book_at_its_end_counts_as_heard_to_the_end_and_play_starts_it_again() {
    let mut bench = Bench::reads(3, 170.0, vec![]);
    bench.is_in(179.8);
    bench.does(Event::Finished);
    assert_eq!(bench.places(), [(180_000, false)]);
    assert!(!bench.state().0);
    assert_eq!(bench.taps(Tap::Play), ["play book from 0"]);
    assert_eq!((bench.now(), bench.at()), ("one", 0.0));
}

#[test]
fn a_file_that_broke_off_plays_on_from_there_once() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    assert_eq!(bench.does(Event::Finished), ["play book from 50"]);
    bench.is_in(50.2);
    // The file is only that long.
    assert_eq!(bench.does(Event::Finished)[0], "play book@100 from 0");
}

#[test]
fn a_chapter_that_ends_a_moment_before_its_file_ends_with_it() {
    let mut whole = book();
    whole.chapters[1].end = 99.8;
    let mut session = on_chapter(1, 90.0, vec![]);
    session.currents.spoken = Some(Entry { start_at: 90.0, ..whole.entry(1, "c1".into()).unwrap() });
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    bench.is_in(90.0);
    assert_eq!(bench.is_in(99.9), [""; 0]);
    assert_eq!(bench.now(), "two");
    bench.advances("book@100");
    assert_eq!(bench.now(), "three");
}

#[test]
fn the_next_file_is_not_ready_when_the_player_is_to_stop_first() {
    let mut bench = Bench::reads(1, 90.0, vec![]);
    assert_eq!(bench.taps(Tap::StopAfterThis { on: true }), ["unload"]);
}

// ── Seeking ─────────────────────────────────────────────────────────────────

#[test]
fn a_seek_goes_anywhere_in_the_book() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    assert_eq!(bench.taps(Tap::Seek { to: 60.0 }), ["seek 60"]);
    assert_eq!(bench.told(), ["c1 at 60000, 1 heard"]);
    // On over a chapter in another file.
    assert_eq!(bench.taps(Tap::Seek { to: 160.0 }), ["play book@100 from 60"]);
    assert_eq!((bench.now(), bench.at()), ("four", 160.0));
    assert_eq!(bench.told(), ["started book", "c3 at 160000, 0 heard"]);
    assert_eq!(bench.next(), [""; 0]);
    bench.is_in(160.0);
    // Back over two. It is no play, and they wait again.
    assert_eq!(bench.taps(Tap::Seek { to: 50.0 }), ["play book from 50"]);
    assert_eq!((bench.now(), bench.at(), bench.next()), ("two", 50.0, vec!["three", "four"]));
    assert_eq!(bench.places(), [(160_000, false), (50_000, true), (50_000, false)]);
    let Told::Position { item_id, back_to: Some(id), .. } = &bench.told[1] else { panic!() };
    assert_eq!(item_id, "c3");
    assert!(matches!(&bench.told[2], Told::Position { item_id, .. } if item_id == id));
    // Within the file, the engine only seeks.
    bench.is_in(50.0);
    assert_eq!(bench.taps(Tap::Seek { to: 10.0 }), ["seek 10"]);
    assert_eq!((bench.now(), bench.next()), ("one", vec!["two", "three", "four"]));
}

#[test]
fn a_seek_over_what_was_put_next_leaves_it_queued() {
    for style in [Style::Youtube, Style::Spotify, Style::Auralis] {
        let session = Session { style, ..on_chapter(0, 30.0, vec![episode("talk")]) };
        let mut bench = begun(session);
        bench.taps(Tap::Play);
        bench.is_in(30.0);
        bench.is_planned();
        assert_eq!(bench.taps(Tap::Seek { to: 60.0 }), ["seek 60", "load talk"]);
        // A seek is no play: it is the same entry that goes on, and the server is told no more than where.
        assert!(matches!(&bench.told[..], [_, Told::Started(named), _] if named.item_id == "c1"), "{:?}", bench.told);
        assert_eq!((bench.now(), bench.next()), ("two", vec!["talk", "three", "four"]));
        assert_eq!(bench.taps(Tap::Seek { to: 10.0 }), ["seek 10", "unload"]);
        assert_eq!((bench.now(), bench.next()), ("one", vec!["talk", "two", "three", "four"]));
    }
}

#[test]
fn a_chapter_chosen_in_the_queue_leaves_out_what_was_before_it() {
    let mut bench = Bench::reads(0, 30.0, vec![episode("talk")]);
    bench.taps(jump("c2"));
    assert_eq!((bench.now(), bench.next()), ("three", vec!["four"]));
    // Only started, it would be a seek, which leaves the episode queued.
    assert!(matches!(&bench.told[1], Told::Jump { item_id, .. } if item_id == "c2"), "{:?}", bench.told);

    let mut bench = Bench::reads(0, 30.0, vec![]);
    bench.taps(Tap::Next);
    assert!(matches!(&bench.told[1], Told::Started(named) if named.item_id == "c1"), "{:?}", bench.told);
}

/// The session as `talk` is played at once with the book on its chapter `n`, `at` seconds in.
fn after_talk(n: usize, at: f64) -> Session {
    let block = Block::loose(Kind::Episode, vec![episode("talk")]);
    rules::added(&on_chapter(n, at, vec![]), How::Now, "", block, 0, &mut Bench::plays(queue_with(&[], &[])).world)
}

#[test]
fn a_chapter_cut_short_goes_on_where_it_was_left_unless_it_was_nearly_over() {
    let titles = |session: &Session| {
        let left = session.upcoming.iter().map(|entry| format!("{} {}", entry.item.title, entry.start_at));
        left.collect::<Vec<_>>()
    };
    assert_eq!(titles(&after_talk(1, 69.0)), ["two 69", "three 100", "four 150"]);
    assert_eq!(titles(&after_talk(1, 70.0)), ["three 100", "four 150"]);
    // Its own end counts, not that of its file.
    assert_eq!(titles(&after_talk(0, 9.0)), ["one 9", "two 40", "three 100", "four 150"]);
    assert_eq!(titles(&after_talk(0, 10.0)), ["two 40", "three 100", "four 150"]);
    let went_on = rules::gone_on(&after_talk(1, 69.0)).unwrap();
    assert_eq!(went_on.queues.spoken.position.map(|position| position.ms), Some(69_000));

    // Back takes it up there too, and it waits no longer.
    let again = Entry { start_at: 69.0, ..book().entry(1, "again".into()).unwrap() };
    let back = rules::gone_back(&after_talk(1, 69.0), again);
    assert_eq!(back.queues.spoken.position.map(|position| position.ms), Some(69_000));
    assert_eq!(titles(&back), ["talk 0", "three 100", "four 150"]);
}

#[test]
fn quick_skips_add_up_while_the_engine_seeks() {
    let mut bench = Bench::reads(1, 45.0, vec![]);
    assert_eq!(bench.skips(30.0), ["seek 75"]);
    // The engine still says where it was.
    bench.is_in(45.5);
    assert_eq!(bench.skips(-15.0), ["seek 60"]);
    bench.is_in(60.2);
    assert_eq!(bench.skips(30.0), ["seek 90.2"]);
    // Neither end is gone past.
    bench.skips(1000.0);
    assert_eq!(bench.at(), 179.0);
    bench.skips(-1000.0);
    assert_eq!((bench.at(), bench.now()), (0.0, "one"));
}

#[test]
fn a_seek_the_engine_never_made_is_not_waited_for_long() {
    let mut bench = Bench::reads(1, 45.0, vec![]);
    bench.taps(Tap::Seek { to: 75.0 });
    bench.is_in(46.0);
    assert_eq!(bench.at(), 75.0);
    bench.world.now += 3000;
    bench.is_in(49.0);
    bench.taps(Tap::Pause);
    assert_eq!(bench.at(), 49.0);
}

#[test]
fn a_paused_book_stays_paused_over_a_seek() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.taps(Tap::Pause);
    assert_eq!(bench.taps(Tap::Seek { to: 160.0 }), ["stop"]);
    assert_eq!((bench.state(), bench.at()), ((false, false), 160.0));
    assert_eq!(bench.told(), ["started book", "c3 at 160000, 0 heard, paused"]);
    assert_eq!(bench.taps(Tap::Play), ["play book@100 from 60"]);
}

#[test]
fn next_and_back_go_by_chapters() {
    let mut bench = Bench::reads(1, 60.0, vec![]);
    assert_eq!(bench.taps(Tap::Back), ["seek 40"]);
    assert_eq!(bench.taps(Tap::Back), ["seek 0"]);
    assert_eq!(bench.now(), "one");
    bench.is_in(0.0);
    assert_eq!(bench.taps(Tap::Next)[0], "play book from 40");
    assert_eq!(bench.now(), "two");
}

#[test]
fn before_its_plan_a_book_is_only_its_chapter() {
    let mut bench = begun(on_chapter(1, 50.0, vec![]));
    bench.taps(Tap::Play);
    bench.is_in(50.0);
    bench.taps(Tap::Seek { to: 10.0 });
    assert_eq!(bench.at(), 40.0);
    bench.taps(Tap::Seek { to: 150.0 });
    assert_eq!((bench.now(), bench.at()), ("two", 99.0));
}

// ── What a person chooses ───────────────────────────────────────────────────

fn play_item(id: &str, from: Option<f64>) -> Tap {
    let source = if id == "book" { "abs" } else { "jellyfin" };
    Tap::PlayItem { media: Media { source: source.into(), id: id.into() }, from, of: None }
}

#[test]
fn an_episode_plays_once_the_server_has_said_where_and_music_sounds_until_then() {
    let mut bench = singing(&["b", "c"]);
    bench.hears("a", 20.0);
    assert_eq!(bench.taps(play_item("songtalk", None)), ["wake in 30", "unload"]);
    assert_eq!(bench.told(), ["a at 20000, 2 heard", "add 1 now"]);
    assert_eq!(bench.state(), (true, true));
    let mut session = with_spoken(queue_with(&["b"], &[]), Some(Entry { start_at: 30.0, ..episode("talk") }), vec![]);
    session.active = QueueType::Spoken;
    session.queues.music.position = Some(Position { ms: 20_000, taken_at: 0 });
    assert_eq!(bench.answers(session), ["play talk from 30"]);
    bench.hears("talk", 31.0);
    // The song waits with its place.
    assert_eq!(bench.taps(Tap::Switch { queue: QueueType::Music }), ["play a from 20"]);
    assert_eq!(bench.told()[1], "switch");
    bench.hears("a", 21.0);
    // And so does the episode, which needs no word of the server now.
    assert_eq!(bench.taps(play_item("songtalk", None)), ["play talk from 31"]);
}

#[test]
fn a_song_that_ends_first_waits_for_what_was_chosen() {
    let mut bench = singing(&["b", "c"]);
    bench.taps(play_item("songtalk", None));
    assert_eq!(bench.does(Event::Finished), ["stop"]);
    let mut session = with_spoken(queue_with(&["b"], &[]), Some(episode("talk")), vec![]);
    session.active = QueueType::Spoken;
    assert_eq!(bench.answers(session), ["play talk from 0"]);
}

#[test]
fn what_cannot_be_asked_for_is_given_up_and_the_music_goes_on() {
    let mut bench = singing(&["b", "c"]);
    bench.taps(play_item("songtalk", None));
    // The next song is not on this device.
    assert_eq!(bench.does(Event::Unreached), [""; 0]);
    assert_eq!((bench.notice(), bench.state()), (Some(Notice::Unreached), (true, false)));
    // The server goes there later, and is told what plays.
    let mut session = with_spoken(queue_with(&["b"], &[]), Some(episode("talk")), vec![]);
    session.active = QueueType::Spoken;
    bench.answers(session);
    assert_eq!((bench.now(), bench.state(), bench.told()), ("a", (true, false), vec!["started a".to_string()]));
    // One that the song ended before goes on with the next.
    let mut bench = singing(&["b", "c"]);
    bench.taps(play_item("songtalk", None));
    bench.does(Event::Finished);
    bench.world.now += 30_000;
    assert_eq!(bench.wakes(), ["play b from 0"]);
}

#[test]
fn an_episode_that_is_gone_is_said_to_be() {
    let mut bench = singing(&["b", "c"]);
    bench.taps(play_item("songtalk", None));
    bench.answers(queue_with(&["b"], &[]));
    assert_eq!((bench.notice(), bench.now(), bench.state()), (Some(Notice::Gone), "a", (true, false)));
}

#[test]
fn of_a_show_the_server_picks_the_episode() {
    let mut bench = singing(&["b"]);
    let show = Media { source: "abs".into(), id: "show".into() };
    let of = Of { kind: OfKind::Show, media: Some(show.clone()), list: None, at: None, sort: None, seed: None };
    bench.taps(Tap::PlayItem { media: show, from: None, of: Some(of) });
    let mut session = with_spoken(queue_with(&["b"], &[]), Some(episode("talk")), vec![]);
    session.active = QueueType::Spoken;
    assert_eq!(bench.answers(session), ["play talk from 0"]);
}

#[test]
fn audion_s_queue_does_not_go_on_with_a_book() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.player.lend(true);
    assert_eq!(bench.does(Event::LetGo { sounds: true, clear: false }), ["stop"]);
    assert_eq!(bench.player.adopted(), Adopted { sounds: false, ended: false, playing: false, position: 50.0 });
}

#[test]
fn a_chapter_of_the_book_that_plays_is_a_seek() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    assert_eq!(bench.taps(play_item("book", Some(150.0))), ["play book@100 from 50"]);
    assert_eq!(bench.told(), ["c1 at 50000, 1 heard", "started book", "c3 at 150000, 0 heard"]);
}

#[test]
fn an_episode_put_last_waits_and_plays_once_the_server_has_said_how() {
    let mut bench = singing(&[]);
    let item = listed("talk");
    bench.taps(Tap::QueueItem { item, chapters: vec![], how: How::End });
    assert_eq!((bench.told(), bench.next()), (vec!["add 1 end".to_string()], vec!["talk"]));
    // Its place is not known here, so it is not begun at its start.
    assert_eq!(bench.does(Event::Finished), ["stop", "read in 0", "wake in 30"]);
    assert_eq!((bench.now(), bench.state()), ("talk", (true, true)));
    let current = Entry { item: Item { ..bench.player.now.as_ref().unwrap().entry.item.clone() }, start_at: 30.0, ..episode("talk") };
    let mut session = with_spoken(session_of(None, vec![], vec![]), Some(current), vec![]);
    session.active = QueueType::Spoken;
    session.queues.spoken.position = Some(Position { ms: 30_000, taken_at: 0 });
    assert_eq!(bench.answers(session), ["play talk from 30"]);
}

#[test]
fn a_book_put_next_goes_in_with_all_its_chapters() {
    let mut bench = singing(&["b"]);
    let Whole { media, title, by: sub, chapters, .. } = book();
    let item = Song { media, title, sub, duration: Some(180.0), art: None };
    bench.taps(Tap::QueueItem { item, chapters, how: How::Next });
    assert_eq!(bench.told(), ["add 1 next"]);
    assert!(bench.next().windows(4).any(|w| w == ["one", "two", "three", "four"]), "{:?}", bench.next());
}

// ── Its speed ───────────────────────────────────────────────────────────────

fn speed(of: &str, rate: f64) -> Speed {
    Speed { of: Media { source: "abs".into(), id: of.into() }, rate }
}

/// An episode of `show`, which the person plays at `rate`.
fn episode_of(show: &str, title: &str, rate: f64) -> Entry {
    Entry { speed: Some(speed(show, rate)), ..episode(title) }
}

/// `current` is on, and `next` follows it.
fn listening(current: Entry, next: Vec<Entry>) -> Session {
    let mut session = with_spoken(session_of(None, vec![], next.clone()), Some(current), next);
    session.active = QueueType::Spoken;
    session
}

fn shown_speed(bench: &Bench) -> Option<Speed> {
    bench.shown.as_ref().unwrap().speed.clone()
}

#[test]
fn each_show_plays_at_its_own_speed() {
    let next = vec![episode_of("slow", "b", 1.0), episode_of("fast", "c", 1.5)];
    let mut bench = begun(listening(episode_of("fast", "a", 1.5), next));
    assert_eq!(bench.taps(Tap::Play), ["play a from 0 at 1.5x"]);
    assert!(bench.hears("a", 59.0).contains(&"load b".to_string()));
    // The engine goes on by itself, and is told how fast.
    assert!(bench.advances("b").contains(&"at 1x".to_string()));
    assert_eq!(shown_speed(&bench), Some(speed("slow", 1.0)));
    bench.hears("b", 1.0);
    assert_eq!(bench.taps(Tap::Next), ["play c from 0 at 1.5x"]);
}

#[test]
fn a_speed_chosen_is_kept_for_that_show_only_and_told() {
    let next = vec![episode_of("slow", "b", 1.0), episode_of("fast", "c", 1.5)];
    let mut bench = begun(listening(episode_of("fast", "a", 1.5), next));
    bench.taps(Tap::Play);
    bench.hears("a", 5.0);
    assert!(bench.does(Event::PlayAt(speed("fast", 2.0))).contains(&"at 2x".to_string()));
    assert_eq!(bench.told, [Told::Speed(speed("fast", 2.0))]);
    assert_eq!(shown_speed(&bench), Some(speed("fast", 2.0)));
    assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
    bench.hears("b", 5.0);
    assert_eq!(bench.taps(Tap::Next), ["play c from 0 at 2x"]);
}

#[test]
fn a_speed_chosen_on_another_device_is_taken_up_as_it_plays() {
    let mut bench = begun(listening(episode_of("show", "a", 1.0), vec![]));
    bench.taps(Tap::Play);
    bench.hears("a", 5.0);
    let mut session = listening(episode_of("show", "a", 1.75), vec![]);
    session.queues.spoken.position = Some(Position { ms: 5_000, taken_at: 0 });
    assert_eq!(bench.answers(session), ["at 1.75x"]);
}

#[test]
fn a_book_keeps_its_speed_through_all_its_chapters_and_when_the_app_starts_again() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    let whole = Whole { speed: Some(speed("book", 1.0)), ..book() };
    bench.player.whole = Some(whole.clone());
    bench.player.now.as_mut().unwrap().entry.speed = whole.speed.clone();
    bench.does(Event::PlayAt(speed("book", 1.25)));
    assert_eq!(bench.player.whole.as_ref().unwrap().speed, Some(speed("book", 1.25)));
    let kept = serde_json::to_string(&bench.player.whole).unwrap();
    assert_eq!(serde_json::from_str::<Option<Whole>>(&kept).unwrap().unwrap().entry(3, "c3".into()).unwrap().speed, Some(speed("book", 1.25)));
}

#[test]
fn music_has_no_speed_of_its_own_and_what_the_server_does_not_say_is_normal() {
    let mut bench = singing(&["b"]);
    assert_eq!(shown_speed(&bench), None);
    assert_eq!(bench.taps(Tap::Next), ["play b from 0"]);
    let mut bench = begun(listening(episode("a"), vec![]));
    assert_eq!(bench.taps(Tap::Play), ["play a from 0"]);
}

// ── Its place ───────────────────────────────────────────────────────────────

/// The app starts again.
fn restarted(bench: &Bench, after: i64) -> Bench {
    let kept = serde_json::to_string(&bench.player.kept(&bench.world).unwrap()).unwrap();
    let mut again = Bench { is_brief: true, ..Bench::default() };
    again.world.now = bench.world.now + after;
    again.does(Event::SignedIn { kept: Some(serde_json::from_str(&kept).unwrap()) });
    again
}

fn elsewhere(at: f64, taken_at: i64) -> Session {
    let mut session = on_chapter(1, at, vec![]);
    session.queues.spoken.position.as_mut().unwrap().taken_at = taken_at;
    session
}

#[test]
fn after_a_restart_the_server_is_asked_where_the_person_is() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.taps(Tap::Pause);
    let mut again = restarted(&bench, 1000);
    assert_eq!(again.taps(Tap::Play), ["stop", "read in 0", "wake in 2"]);
    assert_eq!(again.state(), (true, true));
    assert_eq!(again.answers(elsewhere(80.0, again.world.now)), ["play book from 80"]);
    // Without an answer it plays from where it was here.
    let mut again = restarted(&bench, 1000);
    again.taps(Tap::Play);
    assert_eq!(again.wakes(), ["play book from 50"]);
    let mut again = restarted(&bench, 1000);
    again.taps(Tap::Play);
    assert_eq!(again.does(Event::Unreached), ["play book from 50"]);
    // The page can seek all over it at once.
    assert_eq!(again.shown.as_ref().unwrap().whole.as_ref().unwrap().length, 180.0);
}

#[test]
fn a_page_played_on_is_told_with_the_place_heard_elsewhere_since() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.taps(Tap::Pause);
    let mut again = restarted(&bench, 1000);
    let media = Media { source: "abs".into(), id: "book".into() };
    let of = Of {
        kind: OfKind::Show, media: None, list: None, at: None, sort: Some("random".into()), seed: Some(7),
    };
    again.taps(Tap::PlayItem { media, from: None, of: Some(of) });
    let from = |bench: &Bench| bench.told.iter().find_map(|told| match told {
        Told::Add { from, .. } => *from,
        _ => None,
    });
    assert_eq!(from(&again), None);
    again.answers(elsewhere(80.0, again.world.now));
    assert_eq!(from(&again), Some(80_000));
}

#[test]
fn a_place_the_server_has_not_heard_of_is_not_lost() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.taps(Tap::Pause);
    bench.taps(Tap::Play);
    bench.is_in(55.0);
    // It died there.
    let mut again = restarted(&bench, 1000);
    assert_eq!(again.answers(elsewhere(50.0, 1)), [""; 0]);
    assert_eq!(again.taps(Tap::Play), ["play book from 55"]);
}

#[test]
fn what_was_heard_elsewhere_after_the_app_died_is_not_gone_back_from() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.is_in(55.0);
    let mut again = restarted(&bench, 90_000);
    again.answers(elsewhere(80.0, again.world.now - 10_000));
    assert_eq!(again.taps(Tap::Play), ["play book from 80"]);
}

#[test]
fn a_chapter_that_nobody_can_say_how_to_play_is_not_waited_for_for_ever() {
    let only_listed = Entry::bare(episode("talk").item, QueueType::Spoken);
    let mut session = with_spoken(session_of(None, vec![], vec![]), Some(only_listed.clone()), vec![]);
    (session.active, session.currents.spoken) = (QueueType::Spoken, None);
    let mut bench = Bench { is_brief: true, ..Bench::default() };
    bench.does(Event::SignedIn { kept: None });
    bench.answers(session);
    bench.player.settled = None;
    bench.taps(Tap::Play);
    assert_eq!(bench.wakes(), ["stop"]);
    assert_eq!((bench.notice(), bench.state()), (Some(Notice::Unreached), (false, false)));
}

#[test]
fn after_a_long_pause_the_server_is_asked_too() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.taps(Tap::Pause);
    bench.world.now += 30_000;
    assert_eq!(bench.taps(Tap::Play), ["resume"]);
    bench.is_in(50.5);
    bench.taps(Tap::Pause);
    bench.world.now += 100_000;
    assert_eq!(bench.taps(Tap::Play), ["stop", "read in 0", "wake in 2"]);
    assert_eq!(bench.answers(elsewhere(50.5, 1)), ["play book from 50.5"]);
}

#[test]
fn no_answer_moves_a_book_that_plays() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    bench.world.now += 1000;
    assert_eq!(bench.answers(elsewhere(80.0, bench.world.now + 5)), [""; 0]);
    assert_eq!(bench.at(), 50.0);
    // Nor when the server knows this one's place.
    bench.taps(Tap::Seek { to: 60.0 });
    assert_eq!(bench.answers(elsewhere(80.0, bench.world.now + 5)), [""; 0]);
    assert_eq!(bench.at(), 60.0);
    // Paused, it is where it was left last.
    bench.taps(Tap::Pause);
    bench.answers(elsewhere(80.0, bench.world.now + 6));
    assert_eq!(bench.at(), 80.0);
}

#[test]
fn a_place_only_shown_is_not_told() {
    let mut bench = begun(on_chapter(1, 50.0, vec![]));
    bench.taps(Tap::Switch { queue: QueueType::Music });
    assert_eq!(bench.told(), ["switch"]);
}

#[test]
fn a_stream_that_fails_is_tried_for_long_and_then_waits_with_its_place() {
    let mut bench = Bench::reads(1, 50.0, vec![]);
    for wait in ["wake in 2", "wake in 11", "wake in 30", "wake in 60"] {
        let does = bench.fails("book", "timed out");
        assert_eq!(does[..2], ["stop", wait]);
        // Whether the server is there is asked once.
        assert_eq!(does.len(), if wait == "wake in 2" { 3 } else { 2 });
        assert_eq!(bench.wakes(), ["play book from 50"]);
    }
    bench.is_in(58.0);
    for _ in 0..4 {
        bench.fails("book", "timed out");
        bench.wakes();
    }
    bench.told();
    bench.fails("book", "timed out");
    let halted = |title: &str, for_good| Some(Notice::Halted { title: title.into(), for_good });
    assert_eq!((bench.notice(), bench.at(), bench.now()), (halted("two", false), 58.0, "two"));
    // One that cannot be decoded is not left for a chapter that cannot either.
    assert_eq!(bench.taps(Tap::Play)[0], "play book from 58");
    bench.fails("book", "No audio track found");
    assert_eq!((bench.notice(), bench.now()), (halted("two", true), "two"));
    // An episode is, for the next.
    let mut session = with_spoken(session_of(None, vec![], vec![episode("next")]), Some(episode("talk")), vec![episode("next")]);
    session.active = QueueType::Spoken;
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    assert_eq!(bench.fails("talk", "No audio track found"), ["stop", "play next from 0"]);
}

#[test]
fn a_book_that_broke_off_goes_on_from_there_and_the_server_hears_where_it_stopped() {
    let mut bench = Bench::reads(2, 101.0, vec![]);
    for at in 102..130 {
        bench.is_in(at.into());
    }
    bench.breaks_off("book@100", 9.0, 1.0);
    bench.does(Event::Failed { message: "Stream I/O error".into() });
    assert_eq!(bench.at(), 109.0);
    assert_eq!(bench.wakes(), ["play book@100 from 9"]);
    for _ in 0..3 {
        bench.is_in(110.0);
        bench.fails("book@100", "timed out");
        bench.wakes();
    }
    bench.is_in(112.0);
    bench.fails("book@100", "timed out");
    assert_eq!(bench.told(), ["c2 at 112000, 4 heard, paused"]);
}

// ── Its record ──────────────────────────────────────────────────────────────

#[test]
fn a_listen_has_one_record() {
    let mut bench = begun(on_chapter(0, 30.0, vec![]));
    bench.taps(Tap::Play);
    assert!(bench.is_in(30.0).contains(&"plan abs:book".to_string()));
    bench.does(Event::Planned { media: book().media, plan: Planned::Unreached });
    assert_eq!(bench.is_in(31.0), [""; 0]);
    // Asked for again once the server answers.
    bench.answers(on_chapter(0, 30.0, vec![]));
    assert_eq!(bench.is_in(32.0), ["plan abs:book"]);
    bench.is_planned();
    bench.is_in(41.0);
    assert_eq!(bench.is_in(42.0), [""; 0]);
    bench.taps(Tap::Pause);
    bench.world.now += 51 * 60 * 1000;
    bench.taps(Tap::Play);
    bench.wakes();
    assert_eq!(bench.is_in(42.0)[0], "plan abs:book");
    // Another has its own.
    bench.is_planned();
    let mut session = with_spoken(session_of(None, vec![], vec![]), Some(episode("talk")), vec![]);
    session.active = QueueType::Spoken;
    bench.taps(play_item("songtalk", None));
    bench.answers(session);
    assert_eq!(bench.hears("talk", 1.0), ["plan jellyfin:songtalk"]);
}

#[test]
fn a_book_is_shown_whole() {
    let bench = Bench::reads(1, 50.0, vec![]);
    let sign = bench.player.sign().unwrap();
    assert_eq!((sign.title.as_str(), sign.artist.as_deref()), ("Tale", Some("two")));
    assert_eq!((sign.duration, sign.position, sign.skips_by_time), (Some(180.0), 50.0, true));
    let shown = bench.shown.as_ref().unwrap();
    let whole = shown.whole.as_ref().unwrap();
    assert_eq!((whole.length, whole.chapters.len(), shown.ends), (180.0, 4, Some(100.0)));
}

#[test]
fn back_from_an_episode_goes_to_where_the_one_before_was_left() {
    let mut session = with_spoken(session_of(None, vec![], vec![episode("next")]), Some(episode("talk")), vec![episode("next")]);
    session.active = QueueType::Spoken;
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    bench.hears("talk", 20.0);
    bench.taps(Tap::Next);
    bench.hears("next", 1.0);
    assert_eq!(bench.taps(Tap::Back)[0], "play talk from 20");
}

// ── What it passes over ─────────────────────────────────────────────────────

/// An episode of 600 seconds plays from `at`, with these parts to pass over.
fn talks(at: f64, parts: &[(f64, f64)]) -> Bench {
    let mut talk = Entry { start_at: at, ..episode("talk") };
    talk.item.duration = Some(600.0);
    for track in talk.tracks.iter_mut().flatten() {
        track.duration = 600.0;
    }
    let media = talk.item.named.media.clone();
    let mut session = with_spoken(session_of(None, vec![], vec![]), Some(talk), vec![]);
    session.active = QueueType::Spoken;
    let mut bench = begun(session);
    bench.taps(Tap::Play);
    bench.goes(at);
    let skips = parts.iter().map(|&(start, end)| Skip { kind: SkipKind::Sponsor, start, end, asks: false }).collect();
    bench.does(Event::Skips { media, skips, size: None });
    bench
}

impl Bench {
    /// The engine plays the episode `at` this second.
    fn goes(&mut self, at: f64) -> Vec<String> {
        self.world.now += 4000;
        self.does(Event::Position { path: address("talk"), at, listened: 1.0 })
    }
}

#[test]
fn a_part_is_passed_over_as_the_episode_comes_to_it_and_the_server_hears_the_place_after_it() {
    let mut bench = talks(90.0, &[(100.0, 160.0), (300.0, 301.0)]);
    assert_eq!(bench.goes(99.9), [""; 0]);
    assert_eq!(bench.goes(100.1), ["seek 160"]);
    assert_eq!((bench.at(), bench.notice()), (160.0, Some(Notice::Passed { what: SkipKind::Sponsor, seconds: 60.0, to: 160.0 })));
    assert!(bench.told()[0].contains("at 160000"));
    assert_eq!(bench.goes(161.0), [""; 0]);
    // Not worth a jump.
    assert_eq!(bench.goes(300.2), [""; 0]);
}

#[test]
fn a_part_that_asks_plays_until_the_person_says_so_and_the_page_has_it() {
    let mut bench = talks(90.0, &[]);
    let media = bench.player.now.as_ref().unwrap().named().media.clone();
    let part = Skip { kind: SkipKind::Sponsor, start: 100.0, end: 160.0, asks: true };
    bench.does(Event::Skips { media, skips: vec![part], size: Some(7) });
    assert_eq!(bench.goes(100.1), [""; 0]);
    assert_eq!(bench.player.snapshot().unwrap().asks, [part]);
}

#[test]
fn an_episode_that_begins_with_such_a_part_or_was_left_in_it_goes_on_after_it() {
    let mut bench = talks(0.0, &[(0.0, 30.0)]);
    assert_eq!(bench.goes(0.2), ["seek 30"]);
    let mut bench = talks(20.0, &[(0.0, 30.0)]);
    assert_eq!(bench.goes(20.2), ["seek 30"]);
}

#[test]
fn whoever_goes_back_into_a_part_hears_it_and_from_before_it_or_ahead_it_is_passed_over() {
    let mut bench = talks(90.0, &[(100.0, 160.0)]);
    bench.goes(100.1);
    bench.goes(165.0);
    assert_eq!(bench.taps(Tap::Skip { by: -30.0 }), ["seek 135"]);
    assert_eq!(bench.goes(135.0), [""; 0]);
    assert_eq!(bench.taps(Tap::Skip { by: -15.0 }), ["seek 120"]);
    assert_eq!(bench.goes(150.0), [""; 0]);
    bench.goes(170.0);
    assert_eq!(bench.taps(Tap::Seek { to: 100.5 }), ["seek 100.5"]);
    assert_eq!(bench.goes(100.6), ["seek 160"]);
    bench.goes(165.0);
    bench.taps(Tap::Seek { to: 95.0 });
    bench.goes(95.0);
    assert_eq!(bench.taps(Tap::Skip { by: 15.0 }), ["seek 110"]);
    assert_eq!(bench.goes(110.1), ["seek 160"]);
}

#[test]
fn a_part_the_engine_does_not_get_past_is_not_tried_again_and_the_last_one_ends_the_episode() {
    let mut bench = talks(90.0, &[(100.0, 160.0), (590.0, 600.0)]);
    bench.goes(100.1);
    assert_eq!(bench.goes(150.0), [""; 0]);
    bench.goes(170.0);
    assert_eq!(bench.goes(590.1), ["seek 599"]);
    assert_eq!(bench.goes(599.1), [""; 0]);
    bench.does(Event::Finished);
    assert_eq!(bench.state(), (false, false));
}

#[test]
fn a_part_gone_back_into_plays_also_when_the_engine_is_slow_to_go_there() {
    let mut bench = talks(90.0, &[(100.0, 160.0)]);
    bench.goes(100.1);
    bench.goes(165.0);
    assert_eq!(bench.taps(Tap::Seek { to: 135.0 }), ["seek 135"]);
    assert_eq!(bench.goes(165.1), [""; 0]);
    assert_eq!(bench.goes(135.0), [""; 0]);
    assert_eq!(bench.taps(Tap::Skip { by: 10.0 }), ["seek 145"]);
    assert_eq!(bench.goes(145.0), [""; 0]);
    // Once it was left it is passed over again.
    bench.goes(170.0);
    bench.taps(Tap::Seek { to: 90.0 });
    bench.goes(90.0);
    assert_eq!(bench.goes(100.1), ["seek 160"]);
}

/// The book plays from 35, in its first chapter, with a part to pass over from 38 to 50. The chapter ends at 40.
fn reads_over_an_end(next: Vec<Entry>) -> Bench {
    let mut bench = Bench::reads(0, 35.0, next);
    let skips = vec![Skip { kind: SkipKind::Sponsor, start: 38.0, end: 50.0, asks: false }];
    bench.does(Event::Skips { media: book().media, skips, size: None });
    bench
}

#[test]
fn a_part_that_goes_on_into_the_next_chapter_is_passed_over_whole() {
    let mut bench = reads_over_an_end(vec![]);
    assert_eq!(bench.is_in(38.1), ["seek 50"]);
    assert_eq!((bench.now(), bench.at(), bench.state().0), ("two", 50.0, true));
    assert_eq!(bench.notice(), Some(Notice::Passed { what: SkipKind::Sponsor, seconds: 12.0, to: 50.0 }));
}

#[test]
fn a_part_over_the_end_of_a_chapter_does_not_jump_over_a_stop_there_or_what_was_put_next() {
    let mut bench = reads_over_an_end(vec![]);
    bench.taps(Tap::StopAfterThis { on: true });
    bench.is_in(38.1);
    assert_eq!((bench.now(), bench.at(), bench.state().0), ("two", 40.0, false));
    // The rest of it is passed over once it plays on.
    bench.taps(Tap::Play);
    assert!(bench.is_in(40.1).contains(&"seek 50".to_string()));

    let mut bench = reads_over_an_end(vec![episode("talk")]);
    bench.is_in(38.1);
    assert_eq!(bench.now(), "talk");
}

#[test]
fn nothing_is_passed_over_while_paused_or_in_another_episode() {
    let mut bench = talks(90.0, &[(100.0, 160.0)]);
    bench.taps(Tap::Pause);
    assert_eq!(bench.does(Event::Position { path: address("talk"), at: 110.0, listened: 0.0 }), [""; 0]);
    let mut bench = talks(90.0, &[(100.0, 160.0)]);
    let skips = vec![Skip { kind: SkipKind::Sponsor, start: 100.0, end: 200.0, asks: false }];
    bench.does(Event::Skips { media: episode("other").item.named.media, skips, size: None });
    assert_eq!(bench.goes(110.0), [""; 0]);
}
