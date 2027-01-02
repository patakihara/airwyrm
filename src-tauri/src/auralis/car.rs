//! The person's podcasts and books in a car's menu, beside Audion's music there (`android_auto`). The server says what
//! there is. The car asks before the network answers and without the page, so what it was last shown is kept on the
//! phone and shown first. What has changed since then follows.
//!
//! A book is `<ref>`, an episode out of its show's list `<ref> of <show's ref>`, and a show `show:<ref>`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures::StreamExt;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::files::{file_of, read_kept, write_private};
use super::library::Ref;
use super::{AURALIS, Auralis, outside, refusal};

pub const CONTINUE: &str = "cat:home:continue";
pub const PODCASTS: &str = "cat:podcasts";
pub const BOOKS: &str = "cat:books";
/// The books and episodes on this phone, which play with no connection.
pub const DOWNLOADS: &str = "cat:home:downloads";
const SHOW: &str = "show:";

/// How long a car waits for a list that was never shown on this phone, and for a search.
const WAITS: Duration = Duration::from_secs(8);
/// A list is not asked for again so soon. Its change has the car ask here again.
const ASKS_AGAIN_AFTER: Duration = Duration::from_secs(20);
/// As many as Audion shows of its own longest list. More may not fit in what Android passes on at once.
const MOST: usize = 200;
/// How many episodes are shown before the first one not played, when the list is cut.
const BEFORE: usize = 10;

static COPIES: Mutex<Option<Copies>> = Mutex::new(None);
static ASKED: Mutex<Option<HashMap<String, Instant>>> = Mutex::new(None);

/// One line of the menu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Row {
    id: String,
    title: String,
    sub: Option<String>,
    /// As the server has it, `/api/media/...` or an address elsewhere.
    art: Option<String>,
    /// It holds others, and does not play by itself.
    opens: bool,
    /// The heading it stands under.
    group: Option<String>,
    /// 1 once played.
    progress: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
enum Shelf {
    Continue,
    Podcasts,
    Books,
    Show(String),
}

impl Shelf {
    fn of(node: &str) -> Option<Shelf> {
        Some(match node {
            CONTINUE => Shelf::Continue,
            PODCASTS => Shelf::Podcasts,
            BOOKS => Shelf::Books,
            _ => Shelf::Show(node.strip_prefix(SHOW)?.to_string()),
        })
    }
}

// ── What the car asks ───────────────────────────────────────────────────────

/// Whether there is anyone whose podcasts and books to show.
pub fn is_signed_in() -> bool {
    who().is_some()
}

/// What is in `node`, as `AudionLibraryBridge.kt` reads it. None when that is none of these lists. May wait for the
/// network.
pub fn children(node: &str) -> Option<String> {
    if node == DOWNLOADS {
        return Some(shown(downloads()));
    }
    let shelf = Shelf::of(node)?;
    let Some(who) = who() else { return Some("[]".into()) };
    let mut rows = with_copies(&who, |copies| copies.rows.get(node).cloned());
    if let Some(me) = AURALIS.get().filter(|_| is_due(node) || rows.is_none()) {
        let (done, fresh) = crossbeam::channel::bounded(1);
        tauri::async_runtime::spawn(refresh(me, who, shelf, node.to_string(), done));
        if rows.is_none() {
            rows = fresh.recv_timeout(WAITS).ok();
        }
    }
    Some(shown(rows.unwrap_or_default()))
}

/// The books, podcasts and episodes that match `query`: as the server ranks them, or without it those in the lists
/// shown before. May wait for the network.
pub fn search(query: &str) -> String {
    let query: String = query.trim().chars().take(200).collect();
    let Some(who) = who().filter(|_| !query.is_empty()) else { return "[]".into() };
    let found = AURALIS.get().and_then(|me| {
        let (done, found) = crossbeam::channel::bounded(1);
        let path = format!(
            "/api/search?q={}&from=library&kinds=book&kinds=show&kinds=episode&remember=no",
            urlencoding::encode(&query)
        );
        tauri::async_runtime::spawn(async move {
            match get(me, &path).await {
                Ok(answer) => {
                    let rows = found_rows(&answer);
                    let _ = done.send(rows.clone());
                    save_covers(me, &rows).await;
                }
                Err(e) => tracing::warn!("[AURALIS] the car's search failed: {e}"),
            }
        });
        found.recv_timeout(WAITS).ok()
    });
    shown(found.unwrap_or_else(|| with_copies(&who, |copies| copies.search(&query))))
}

/// What is on this phone, last added first. None of it needs the network, nor do the covers.
fn downloads() -> Vec<Row> {
    let Some(me) = AURALIS.get() else { return vec![] };
    let dir = dir();
    let row = |item: super::offline::Shown| {
        let key = item.media.key();
        let art = item.art.unwrap_or_else(|| key.clone());
        if let Some((dir, cover)) = dir.as_deref().zip(item.cover) {
            let file = cover_file(dir, &art);
            if !file.exists() {
                let _ = std::fs::create_dir_all(covers(dir)).and_then(|()| std::fs::copy(cover, file));
            }
        }
        Row { id: key, title: item.title, sub: item.sub, art: Some(art), progress: item.heard, ..Row::default() }
    };
    me.shelf.whole_ones(me).into_iter().rev().take(MOST).map(row).collect()
}

/// Has the car ask again for what is in `node`, if it shows that.
pub(super) fn tell_changed(node: &str) {
    outside::tell(json!({ "type": "children", "id": node }));
}

/// Takes away what is kept of `who`, who signed out.
pub(super) fn forget(who: &str) {
    let mut copies = COPIES.lock().unwrap();
    if copies.as_ref().is_some_and(|copies| copies.who == who) {
        *copies = None;
    }
    if let Some(dir) = dir() {
        let _ = std::fs::remove_file(file_of(&dir, "car", who));
        let _ = std::fs::remove_dir_all(covers(&dir));
    }
}

/// Who is signed in, by the name their lists are kept under.
pub(super) fn who() -> Option<String> {
    let saved = AURALIS.get()?.saved();
    saved.token?;
    Some(saved.person.or(saved.username).unwrap_or_default())
}

/// The app's own folder.
fn dir() -> Option<PathBuf> {
    Some(AURALIS.get()?.file.parent()?.to_path_buf())
}

/// Whether it is time to ask the server for `node`, which is then noted as done.
fn is_due(node: &str) -> bool {
    let mut asked = ASKED.lock().unwrap();
    let asked = asked.get_or_insert_default();
    let is_due = asked.get(node).is_none_or(|at| at.elapsed() >= ASKS_AGAIN_AFTER);
    if is_due {
        asked.insert(node.to_string(), Instant::now());
    }
    is_due
}

// ── What the server has ─────────────────────────────────────────────────────

async fn refresh(
    me: &'static Auralis,
    whose: String,
    shelf: Shelf,
    node: String,
    done: crossbeam::channel::Sender<Vec<Row>>,
) {
    let rows = match fetch(me, &shelf).await {
        Ok(rows) => rows,
        Err(e) => return tracing::warn!("[AURALIS] the car's {node} stays as it was: {e}"),
    };
    // Unless they signed out meanwhile.
    if who().as_ref() != Some(&whose) {
        return;
    }
    let is_new = with_copies(&whose, |copies| copies.keep(&node, rows.clone()));
    // The car that waits for it has it now. One that was shown the last copy asks again.
    if done.send(rows.clone()).is_err() && is_new {
        tell_changed(&node);
    }
    if save_covers(me, &rows).await {
        tell_changed(&node);
    }
}

async fn fetch(me: &Auralis, shelf: &Shelf) -> Result<Vec<Row>, String> {
    let list = |path: &'static str, group| async move {
        let (list, feed) = tokio::join!(get(me, path), get(me, "/api/feed"));
        let list = list?;
        // What to go on with is worth having, and the list stands without it.
        let feed = feed.unwrap_or_else(|e| {
            tracing::warn!("[AURALIS] the car's list has nothing to go on with: {e}");
            Value::Null
        });
        Ok::<_, String>(list_rows(&list, &feed, group))
    };
    match shelf {
        Shelf::Continue => Ok(feed_rows(&get(me, "/api/feed").await?)),
        Shelf::Podcasts => list("/api/library/podcasts?sort=title", "Podcasts").await,
        Shelf::Books => list("/api/library/books?sort=title", "Books").await,
        Shelf::Show(show) => Ok(show_rows(show, &get(me, &format!("/api/items/{}", urlencoding::encode(show))).await?)),
    }
}

async fn get(me: &Auralis, path: &str) -> Result<Value, String> {
    match me.call(Method::GET, path, None).await? {
        (200, answer) => Ok(answer),
        (status, answer) => Err(refusal(status, &answer)),
    }
}

/// What is read of a book, a show or an episode, wherever the server names one.
#[derive(Deserialize)]
struct Card {
    #[serde(rename = "ref")]
    id: Ref,
    #[serde(default)]
    kind: String,
    title: String,
    sub: Option<String>,
    art: Option<String>,
    progress: Option<f64>,
    #[serde(default)]
    youtube: bool,
}

impl Card {
    fn row(self, group: Option<&str>) -> Row {
        let opens = self.kind == "show";
        let sub = if self.youtube { joined(["YouTube".into()].into_iter().chain(self.sub)) } else { self.sub };
        Row {
            id: format!("{}{}", if opens { SHOW } else { "" }, self.id.key()),
            title: self.title,
            sub,
            art: self.art,
            opens,
            group: group.map(str::to_string),
            progress: self.progress.filter(|_| !opens),
        }
    }
}

/// The items of `list` that can be read. One of a kind this app does not know takes none of the others with it.
fn read<T: for<'a> Deserialize<'a>>(list: &Value) -> impl Iterator<Item = T> {
    list.as_array().into_iter().flatten().filter_map(|item| T::deserialize(item).ok())
}

fn joined(parts: impl IntoIterator<Item = String>) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().collect();
    if parts.is_empty() { None } else { Some(parts.join(" • ")) }
}

/// The books and episodes to go on with.
fn feed_rows(feed: &Value) -> Vec<Row> {
    let mut seen = HashSet::new();
    let shelves = feed["shelves"].as_array().into_iter().flatten();
    let cards = shelves.flat_map(|shelf| read::<Card>(&shelf["items"]));
    cards.map(|card| card.row(None)).filter(|row| seen.insert(row.id.clone())).collect()
}

/// A list of the library, with what of it to go on with on top.
fn list_rows(list: &Value, feed: &Value, group: &str) -> Vec<Row> {
    let all: Vec<Row> = read::<Card>(&list["items"]).map(|card| card.row(Some(group))).collect();
    let is_books = group == "Books";
    let shelves = feed["shelves"].as_array().into_iter().flatten();
    let cards = shelves.flat_map(|shelf| read::<Card>(&shelf["items"]));
    let mut seen = HashSet::new();
    let first = cards.filter(|card| (card.kind == "book") == is_books).map(|card| card.row(Some("Continue Listening")));
    first.chain(all).filter(|row| seen.insert(row.id.clone())).take(MOST).collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Episode {
    #[serde(rename = "ref")]
    id: Ref,
    title: String,
    published_at: Option<i64>,
    duration: Option<f64>,
    progress: Option<f64>,
    #[serde(default)]
    finished: bool,
}

/// A show's episodes, in the order the person has them in.
fn show_rows(show: &str, answer: &Value) -> Vec<Row> {
    let art = answer["art"].as_str().map(str::to_string);
    let episodes: Vec<Episode> = read(&answer["episodes"]).collect();
    // Of a long show heard from its beginning, the part that is next is shown.
    let next = episodes.iter().position(|episode| !episode.finished).unwrap_or(0);
    let from = if episodes.len() <= MOST || next < MOST / 2 { 0 } else { next - BEFORE };
    let row = |episode: Episode| {
        let progress = if episode.finished { Some(1.0) } else { episode.progress };
        let day = episode.published_at.and_then(chrono::DateTime::from_timestamp_millis);
        let day = day.map(|day| day.with_timezone(&chrono::Local).format("%-d %b %Y").to_string());
        let length = episode.duration.filter(|length| *length > 0.0).map(|length| match progress {
            Some(done) if done > 0.0 && done < 1.0 => format!("{} left", minutes(length * (1.0 - done))),
            _ => minutes(length),
        });
        Row {
            id: format!("{} of {show}", episode.id.key()),
            title: episode.title,
            sub: joined(day.into_iter().chain(length)),
            art: art.clone(),
            progress,
            ..Row::default()
        }
    };
    episodes.into_iter().skip(from).take(MOST).map(row).collect()
}

fn minutes(seconds: f64) -> String {
    let minutes = (seconds / 60.0).ceil() as u64;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// What a search found in the library.
fn found_rows(answer: &Value) -> Vec<Row> {
    #[derive(Deserialize)]
    struct Parent {
        #[serde(rename = "ref")]
        id: Ref,
        title: String,
    }
    #[derive(Deserialize)]
    struct Found {
        #[serde(rename = "ref")]
        id: Ref,
        kind: String,
        title: String,
        #[serde(default)]
        creators: Vec<String>,
        parent: Option<Parent>,
        art: Option<String>,
    }
    let row = |found: Found| {
        let key = found.id.key();
        let by = Some(found.creators.join(", ")).filter(|by| !by.is_empty());
        let (id, what, by) = match (found.kind.as_str(), found.parent) {
            ("book", _) => (key, "Book", by),
            ("show", _) => (format!("{SHOW}{key}"), "Podcast", by),
            ("episode", Some(show)) => (format!("{key} of {}", show.id.key()), "Episode", Some(show.title)),
            ("episode", None) => (key, "Episode", by),
            _ => return None,
        };
        let sub = joined([what.to_string()].into_iter().chain(by));
        Some(Row { opens: found.kind == "show", id, title: found.title, sub, art: found.art, ..Row::default() })
    };
    read(&answer["results"]).filter_map(row).collect()
}

// ── What is kept on the phone ───────────────────────────────────────────────

/// The lists one person was last shown, by their place in the menu.
struct Copies {
    who: String,
    file: Option<PathBuf>,
    rows: HashMap<String, Vec<Row>>,
}

fn with_copies<T>(who: &str, then: impl FnOnce(&mut Copies) -> T) -> T {
    let mut copies = COPIES.lock().unwrap();
    if copies.as_ref().is_none_or(|copies| copies.who != who) {
        *copies = Some(Copies::open(who, dir().as_deref()));
    }
    then(copies.as_mut().expect("just opened"))
}

impl Copies {
    fn open(who: &str, dir: Option<&Path>) -> Copies {
        let file = dir.map(|dir| file_of(dir, "car", who));
        let kept = file.as_deref().map(read_kept).unwrap_or_default();
        Copies { who: who.into(), file, rows: serde_json::from_value(kept).unwrap_or_default() }
    }

    /// Whether that changed anything.
    fn keep(&mut self, node: &str, rows: Vec<Row>) -> bool {
        if self.rows.get(node) == Some(&rows) {
            return false;
        }
        if node == PODCASTS {
            // A show that is gone from the list takes its episodes with it.
            self.rows.retain(|node, _| !node.starts_with(SHOW) || rows.iter().any(|row| row.id == *node));
        }
        self.rows.insert(node.to_string(), rows);
        if let Some(Err(e)) = self.file.as_deref().map(|file| write_private(file, &self.rows)) {
            tracing::warn!("[AURALIS] the car's lists could not be kept: {e}");
        }
        true
    }

    fn search(&self, query: &str) -> Vec<Row> {
        let query = query.to_lowercase();
        let mut nodes: Vec<&String> = self.rows.keys().collect();
        // The library's own lists first, by name before the shows'.
        nodes.sort_by_key(|node| (node.starts_with(SHOW), node.as_str()));
        let mut seen = HashSet::new();
        let rows = nodes.into_iter().flat_map(|node| &self.rows[node]);
        let found = rows.filter(|row| row.title.to_lowercase().contains(&query));
        // An episode is one, with its show named or not.
        let found = found.filter(|row| seen.insert(row.id.split(" of ").next().map(str::to_string)));
        found.take(30).map(|row| Row { group: None, ..row.clone() }).collect()
    }
}

/// `rows` as `AudionLibraryBridge.kt` reads them.
fn shown(rows: Vec<Row>) -> String {
    let dir = dir();
    let cover = |art: &str| Some(cover_file(dir.as_deref()?, art)).filter(|file| file.exists());
    let node = |row: &Row| {
        json!({
            "id": row.id,
            "title": row.title,
            "subtitle": row.sub,
            "browsable": row.opens,
            "art_path": row.art.as_deref().and_then(cover),
            "group": row.group,
            "progress": row.progress,
        })
    };
    Value::from_iter(rows.iter().map(node)).to_string()
}

/// A car loads no address, only what the app hands it as a file. Android's own cache folder is among those it may hand
/// out (`file_paths.xml`), and Android empties it when it needs the room.
fn covers(dir: &Path) -> PathBuf {
    dir.join("cache").join("auralis-covers")
}

fn cover_file(dir: &Path, art: &str) -> PathBuf {
    covers(dir).join(format!("{}.jpg", super::base64url(&Sha256::digest(art))))
}

/// Saves the covers of `rows` that are not here yet. Whether any was.
async fn save_covers(me: &Auralis, rows: &[Row]) -> bool {
    let Some(dir) = dir() else { return false };
    let missing: HashSet<String> = rows.iter().filter_map(|row| row.art.clone()).collect();
    let missing = missing.into_iter().map(|art| (cover_file(&dir, &art), art)).filter(|(file, _)| !file.exists());
    let saved = futures::stream::iter(missing.collect::<Vec<_>>())
        .map(|(file, art)| async move { save_cover(me, &file, &art).await.is_some() })
        .buffer_unordered(4)
        .filter(|saved| std::future::ready(*saved))
        .count()
        .await;
    saved > 0
}

/// The file of the picture `art`, fetched if it is not here. None when it does not come.
pub(super) async fn cover_of(me: &Auralis, art: &str) -> Option<String> {
    let file = cover_file(&dir()?, art);
    if !file.exists() {
        save_cover(me, &file, art).await?;
    }
    Some(file.to_string_lossy().into_owned())
}

async fn save_cover(me: &Auralis, file: &Path, art: &str) -> Option<()> {
    let saved = me.saved();
    let request = if art.starts_with("/api/") {
        me.media.get(format!("{}{art}", saved.server)).query(&[("size", "medium")]).bearer_auth(saved.token?)
    } else {
        me.media.get(art)
    };
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response.bytes().await.ok()?;
    std::fs::create_dir_all(file.parent()?).ok()?;
    let next = file.with_extension(format!("{}.new", uuid::Uuid::new_v4()));
    std::fs::write(&next, &bytes).and_then(|()| std::fs::rename(&next, file)).ok()
}

#[cfg(test)]
mod tests {
    use super::super::files::tests::Folder;
    use super::*;

    fn card(kind: &str, id: &str, title: &str) -> Value {
        json!({ "ref": { "source": "abs", "id": id }, "kind": kind, "title": title, "sub": "Someone",
            "art": format!("/api/media/abs:{id}/art"), "progress": null })
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.id.as_str()).collect()
    }

    fn feed() -> Value {
        json!({ "shelves": [
            { "id": "up-next", "items": [card("episode", "e1", "One"), card("book", "b2", "Two")] },
            { "id": "second-recent", "items": [card("book", "b2", "Two")] },
        ] })
    }

    #[test]
    fn a_node_is_one_of_these_lists_or_audion_s() {
        assert_eq!(Shelf::of("cat:podcasts"), Some(Shelf::Podcasts));
        assert_eq!(Shelf::of("show:abs:s"), Some(Shelf::Show("abs:s".into())));
        for own in ["root", "cat:home", "cat:recents", "album:1", "track:1"] {
            assert_eq!(Shelf::of(own), None, "{own}");
        }
    }

    #[test]
    fn what_to_go_on_with_comes_once_and_first_in_its_own_list() {
        assert_eq!(ids(&feed_rows(&feed())), ["abs:e1", "abs:b2"]);
        let books = json!({ "items": [card("book", "b1", "A"), card("book", "b2", "Two"), { "kind": "book" }] });
        let rows = list_rows(&books, &feed(), "Books");
        assert_eq!(ids(&rows), ["abs:b2", "abs:b1"]);
        assert_eq!((rows[0].group.as_deref(), rows[1].group.as_deref()), (Some("Continue Listening"), Some("Books")));
        let shows = json!({ "items": [card("show", "s1", "Show")] });
        let rows = list_rows(&shows, &feed(), "Podcasts");
        assert_eq!(ids(&rows), ["abs:e1", "show:abs:s1"]);
        assert!(!rows[0].opens && rows[1].opens);
        // The list stands without the feed.
        assert_eq!(ids(&list_rows(&shows, &Value::Null, "Podcasts")), ["show:abs:s1"]);
    }

    fn episode(n: usize, finished: bool) -> Value {
        json!({ "ref": { "source": "abs", "id": format!("e{n}") }, "title": format!("{n}"),
            "publishedAt": 1_766_750_400_000_i64, "duration": 3900.0, "progress": null, "finished": finished })
    }

    #[test]
    fn an_episode_says_its_day_its_length_and_what_is_left_of_it() {
        let mut under_way = episode(2, false);
        under_way["progress"] = json!(0.5);
        let show = json!({ "art": "/art", "episodes": [episode(1, true), under_way, episode(3, false)] });
        let rows = show_rows("abs:s", &show);
        assert_eq!(rows[0].id, "abs:e1 of abs:s");
        assert_eq!(rows[0].sub.as_deref(), Some("26 Dec 2025 • 1 h 5 min"));
        assert_eq!(rows[1].sub.as_deref(), Some("26 Dec 2025 • 33 min left"));
        assert_eq!(rows.iter().map(|row| row.progress).collect::<Vec<_>>(), [Some(1.0), Some(0.5), None]);
        assert!(rows.iter().all(|row| row.art.as_deref() == Some("/art") && !row.opens));
    }

    #[test]
    fn of_a_long_show_the_part_that_is_next_is_shown() {
        let of = |heard: usize, all: usize| {
            let episodes: Vec<Value> = (0..all).map(|n| episode(n, n < heard)).collect();
            let rows = show_rows("abs:s", &json!({ "episodes": episodes }));
            (rows[0].title.clone(), rows.len())
        };
        assert_eq!(of(0, 500), ("0".into(), 200));
        assert_eq!(of(300, 500), ("290".into(), 200));
        assert_eq!(of(490, 500), ("480".into(), 20));
        assert_eq!(of(150, 180), ("0".into(), 180));
        assert_eq!(of(500, 500), ("0".into(), 200));
    }

    #[test]
    fn a_search_says_what_each_thing_found_is() {
        let result = |kind: &str, parent: Value| {
            json!({ "ref": { "source": "abs", "id": kind }, "kind": kind, "title": "x", "creators": ["Her"],
                "parent": parent, "art": null })
        };
        let show = json!({ "ref": { "source": "abs", "id": "s" }, "title": "Show" });
        let rows = found_rows(&json!({ "results": [
            result("book", Value::Null),
            result("show", Value::Null),
            result("episode", show),
            result("author", Value::Null),
        ] }));
        assert_eq!(ids(&rows), ["abs:book", "show:abs:show", "abs:episode of abs:s"]);
        let subs: Vec<_> = rows.iter().map(|row| row.sub.as_deref().unwrap()).collect();
        assert_eq!(subs, ["Book • Her", "Podcast • Her", "Episode • Show"]);
    }

    #[test]
    fn the_lists_are_kept_for_the_next_start_and_searched_without_the_server() {
        let folder = Folder::new();
        let row = |id: &str, title: &str| Row { id: id.into(), title: title.into(), ..Row::default() };
        let mut copies = Copies::open("kara", Some(&folder.0));
        assert!(copies.keep(PODCASTS, vec![row("show:abs:s", "The Show"), row("abs:e", "An Episode")]));
        assert!(!copies.keep(PODCASTS, vec![row("show:abs:s", "The Show"), row("abs:e", "An Episode")]));
        assert!(copies.keep("show:abs:s", vec![row("abs:e of abs:s", "An Episode")]));
        let mut copies = Copies::open("kara", Some(&folder.0));
        assert_eq!(ids(&copies.search("SHOW")), ["show:abs:s"]);
        assert_eq!(ids(&copies.search("episode")), ["abs:e"]);
        assert!(Copies::open("mel", Some(&folder.0)).rows.is_empty());
        // The show is no longer followed.
        copies.keep(PODCASTS, vec![]);
        assert!(!copies.rows.contains_key("show:abs:s"));
    }
}
