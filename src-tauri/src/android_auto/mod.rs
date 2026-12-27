// android auto / aaos browse-tree interpreter
//
// this module is what the kotlin-side MediaBrowserServiceCompat calls into:
// give it a node id, get back that node's children as a flat, display-ready list 
// everything about the tree's shape (which categories exist, what counts as "home", how ids are formed) lives here
//
// not yet wired to any ipc => kotlin calling into these functions directly
// (bypassing the webview/js hop) is the next step, not this one
//
// id scheme:
//   root                     => the 3 tabs: home, recents, library
//                               signed in to auralis: home, podcasts, books, library (auto shows 4 at most)
//   cat:home                 => home sections (favorites / top artists / top albums),
//                               signed in to auralis with what to continue and recents before them
//   cat:home:continue, cat:home:downloads, cat:podcasts, cat:books, show:<ref>
//                            => auralis's own, see auralis::car, which answers before this module is asked
//   cat:home:favorites       => liked tracks                         (leaves: track:<id>)
//   cat:home:top_artists     => this month's most-played artists     (leaves: artist:<name>)
//   cat:home:top_albums      => this month's most-played albums      (leaves: album:<id>)
//   cat:recents              => last 15 played tracks, dedupe-by-bump (leaves: track:<id>)
//   cat:library              => the 4 chips: tracks / albums / artists / playlists
//   cat:library:tracks       => full track list, paginated
//   cat:library:albums       => every album                          (leaves: album:<id>)
//   cat:library:artists      => every artist                         (leaves: artist:<name>)
//   cat:library:playlists    => every playlist                       (leaves: playlist:<id>)
//   album:<id>               => that album's tracks                  (leaves: track:<id>)
//   artist:<name>            => that artist's tracks                 (leaves: track:<id>)
//   playlist:<id>            => that playlist's tracks               (leaves: track:<id>)
//   track:<id>               => leaf, not browsable, resolved via resolve_leaf() to play it

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::auralis::car;
use crate::db::{albums, likes, playlists, stats, tracks};
use crate::db::models::{Album, Artist, Playlist, Track};

#[cfg(target_os = "android")]
pub mod jni_bridge;


/// how many rows a single onLoadChildren response returns for the wider lists
/// this is a safety cap, not a real pagination scheme
const HOME_SECTION_LIMIT: i32 = 15;
const RECENTS_LIMIT: i32 = 15;
const LIBRARY_PAGE_LIMIT: i32 = 200;
const SEARCH_LIMIT: i32 = 30;

#[derive(Debug, Clone, Serialize)]
pub struct BrowseNode {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub browsable: bool,
    /// raw local path or remote url (not resolved to a content:// uri here,)
    /// see the module doc comment on why that resolution happens in kotlin
    pub art_path: Option<String>,
}

fn category(id: &str, title: &str) -> BrowseNode {
    BrowseNode { id: id.into(), title: title.into(), subtitle: None, browsable: true, art_path: None }
}

/// top of the tree (the 3 tabs, or 4 with auralis's podcasts and books)
fn root_children(has_auralis: bool) -> Vec<BrowseNode> {
    let mut tabs = vec![category("cat:home", "Home")];
    if has_auralis {
        tabs.extend([category(car::PODCASTS, "Podcasts"), category(car::BOOKS, "Books")]);
    } else {
        tabs.push(category("cat:recents", "Recents"));
    }
    tabs.push(category("cat:library", "Library"));
    tabs
}

fn home_children(has_auralis: bool) -> Vec<BrowseNode> {
    let mut sections = vec![];
    if has_auralis {
        sections.extend([category(car::CONTINUE, "Continue Listening"), category("cat:recents", "Recents"), category(car::DOWNLOADS, "Downloads")]);
    }
    sections.extend([
        category("cat:home:top_artists", "Top Artists"),
        category("cat:home:top_albums", "Most Played Albums"),
    ]);
    sections
}

fn library_children() -> Vec<BrowseNode> {
    vec![
        BrowseNode { id: "cat:library:tracks".into(), title: "Tracks".into(), subtitle: None, browsable: true, art_path: None },
        BrowseNode { id: "cat:library:albums".into(), title: "Albums".into(), subtitle: None, browsable: true, art_path: None },
        BrowseNode { id: "cat:library:artists".into(), title: "Artists".into(), subtitle: None, browsable: true, art_path: None },
        BrowseNode { id: "cat:library:playlists".into(), title: "Playlists".into(), subtitle: None, browsable: true, art_path: None },
    ]
}

// model => node conversions ==================================================

fn track_node(t: &Track) -> BrowseNode {
    BrowseNode {
        id: format!("track:{}", t.id),
        title: t.title.clone().unwrap_or_else(|| "Unknown Title".into()),
        subtitle: t.artist.clone(),
        browsable: false,
        art_path: t.track_cover_path.clone().or_else(|| t.cover_url.clone()),
    }
}

fn album_node(a: &Album) -> BrowseNode {
    BrowseNode {
        id: format!("album:{}", a.id),
        title: a.name.clone(),
        subtitle: a.artist.clone(),
        browsable: true,
        art_path: a.art_path.clone(),
    }
}

fn artist_node(a: &Artist) -> BrowseNode {
    BrowseNode {
        // name-based id for now => see the artist-id note in db::artists
        id: format!("artist:{}", a.name),
        title: a.name.clone(),
        subtitle: format!("{} tracks", a.track_count).into(),
        browsable: true,
        art_path: None,
    }
}

fn playlist_node(p: &Playlist) -> BrowseNode {
    BrowseNode {
        id: format!("playlist:{}", p.id),
        title: p.name.clone(),
        subtitle: None,
        browsable: true,
        art_path: p.cover_url.clone(),
    }
}

// the dispatcher =============================================================

/// resolves a node id to its children
/// errors bubble up as rusqlite::Result
/// so the caller decides how to translate a query failure into an empty vs. retried browse response
pub fn resolve_children(conn: &Connection, node_id: &str) -> rusqlite::Result<Vec<BrowseNode>> {
    if node_id == "root" {
        return Ok(root_children(car::is_signed_in()));
    }
    if node_id == "cat:home" {
        return Ok(home_children(car::is_signed_in()));
    }
    if node_id == "cat:library" {
        return Ok(library_children());
    }

    if node_id == "cat:home:favorites" {
        let tracks = likes::get_liked_tracks(conn)?;
        return Ok(tracks.iter().take(HOME_SECTION_LIMIT as usize).map(track_node).collect());
    }
    if node_id == "cat:home:top_artists" {
        let artists = stats::get_top_artists(conn, HOME_SECTION_LIMIT)?;
        return Ok(artists.iter().map(|a| BrowseNode {
            id: format!("artist:{}", a.artist),
            title: a.artist.clone(),
            subtitle: Some(format!("{} plays this month", a.play_count)),
            browsable: true,
            art_path: None,
        }).collect());
    }
    if node_id == "cat:home:top_albums" {
        let albums = stats::get_top_albums(conn, HOME_SECTION_LIMIT)?;
        return Ok(albums.iter().map(|a| album_node(&a.album)).collect());
    }

    if node_id == "cat:recents" {
        let tracks = stats::get_recently_played(conn, RECENTS_LIMIT)?;
        return Ok(tracks.iter().map(track_node).collect());
    }

    if node_id == "cat:library:tracks" {
        let tracks = tracks::get_tracks_paginated(conn, LIBRARY_PAGE_LIMIT, 0)?;
        return Ok(tracks.iter().map(track_node).collect());
    }
    if node_id == "cat:library:albums" {
        let albums = albums::get_all_albums_lightweight(conn)?;
        return Ok(albums.iter().map(album_node).collect());
    }
    if node_id == "cat:library:artists" {
        let artists = albums::get_all_artists(conn)?;
        return Ok(artists.iter().map(artist_node).collect());
    }
    if node_id == "cat:library:playlists" {
        let playlists = playlists::get_all_playlists(conn)?;
        return Ok(playlists.iter().map(playlist_node).collect());
    }

    if let Some(id) = node_id.strip_prefix("album:") {
        let album_id: i64 = match id.parse() { Ok(v) => v, Err(_) => return Ok(vec![]) };
        let tracks = albums::get_tracks_by_album(conn, album_id)?;
        return Ok(tracks.iter().map(track_node).collect());
    }
    if let Some(name) = node_id.strip_prefix("artist:") {
        let tracks = albums::get_tracks_by_artist(conn, name)?;
        return Ok(tracks.iter().map(track_node).collect());
    }
    if let Some(id) = node_id.strip_prefix("playlist:") {
        let playlist_id: i64 = match id.parse() { Ok(v) => v, Err(_) => return Ok(vec![]) };
        let tracks = playlists::get_playlist_tracks(conn, playlist_id)?;
        return Ok(tracks.iter().map(track_node).collect());
    }

    // track:<id> and anything unrecognized are leaves => no children
    Ok(vec![])
}

/// gives songs and albums the cover their album has on this device, unless they have one that can be shown =>
/// the list of albums comes without, and auralis's songs name theirs by an address only the page knows
pub fn with_covers(conn: &Connection, mut nodes: Vec<BrowseNode>) -> Vec<BrowseNode> {
    let cover = |node: &BrowseNode| -> rusqlite::Result<Option<String>> {
        let (kind, id) = node.id.split_once(':').unwrap_or_default();
        let sql = match kind {
            "album" => "SELECT art_path FROM albums WHERE id = ?1",
            "track" => "SELECT a.art_path FROM tracks t JOIN albums a ON a.id = t.album_id WHERE t.id = ?1",
            _ => return Ok(None),
        };
        conn.prepare_cached(sql)?.query_row([id], |row| row.get(0)).optional().map(Option::flatten)
    };
    let shows = |art: &str| art.starts_with("http") || std::path::Path::new(art).exists();
    for node in nodes.iter_mut().filter(|node| !node.art_path.as_deref().is_some_and(shows)) {
        node.art_path = cover(node).unwrap_or_else(|e| {
            tracing::warn!("[android_auto] no cover for {}: {e}", node.id);
            None
        });
    }
    nodes
}

/// which library chip a search is scoped to, matching the 4 chips in cat:library
pub enum SearchScope {
    Tracks,
    Albums,
    Artists,
    Playlists,
}

/// scoped search => a query only ever searches within the one type the user is currently browsing
pub fn search_scoped(conn: &Connection, scope: SearchScope, query: &str) -> rusqlite::Result<Vec<BrowseNode>> {
    if query.trim().is_empty() {
        return Ok(vec![]);
    }
    match scope {
        SearchScope::Tracks => {
            let tracks = tracks::search_tracks(conn, query, SEARCH_LIMIT, 0)?;
            Ok(tracks.iter().map(track_node).collect())
        }
        SearchScope::Albums => {
            let albums = albums::search_albums_by_name(conn, query, SEARCH_LIMIT)?;
            Ok(albums.iter().map(album_node).collect())
        }
        SearchScope::Artists => {
            let artists = albums::search_artists_by_name(conn, query, SEARCH_LIMIT)?;
            Ok(artists.iter().map(artist_node).collect())
        }
        SearchScope::Playlists => {
            let playlists = playlists::search_playlists_by_name(conn, query, SEARCH_LIMIT)?;
            Ok(playlists.iter().map(playlist_node).collect())
        }
    }
}

/// resolves a single track leaf id to the underlying track,
/// for when auto/ bluetooth asks to play a specific media id directly rather than browsing to it first (e.g. resuming a session, or a voice action)
pub fn resolve_leaf(conn: &Connection, node_id: &str) -> rusqlite::Result<Option<Track>> {
    if let Some(id) = node_id.strip_prefix("track:") {
        let track_id: i64 = match id.parse() { Ok(v) => v, Err(_) => return Ok(None) };
        return tracks::get_track_by_id(conn, track_id);
    }
    Ok(None)
}

/// (onPlayFromMediaId only gives us the tapped id, not which list it came from),
/// so the choice is the track's own album
/// falls back to a single track queue for tracks with no album_id
///
/// returns (queue, index of the tapped track within it)
pub fn resolve_playback_context(conn: &Connection, track: &Track) -> rusqlite::Result<(Vec<Track>, usize)> {
    if let Some(album_id) = track.album_id {
        let album_tracks = albums::get_tracks_by_album(conn, album_id)?;
        if let Some(idx) = album_tracks.iter().position(|t| t.id == track.id) {
            return Ok((album_tracks, idx));
        }
    }
    Ok((vec![track.clone()], 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_and_albums_have_the_cover_of_the_album() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::schema::init_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO albums (id, name, art_path) VALUES (1, 'One', '/covers/1.jpg'), (2, 'Two', NULL);
             INSERT INTO tracks (id, path, title, content_hash, album_id) VALUES
               (1, '/a', 'a', '1', 1), (2, '/b', 'b', '2', 2), (3, '/c', 'c', '3', NULL);",
        )
        .unwrap();
        let node = |id: &str, art: Option<&str>| BrowseNode { art_path: art.map(Into::into), ..category(id, "x") };
        let nodes = vec![
            node("album:1", None),
            node("track:1", Some("auralis-cover://jellyfin:one")),
            node("track:1", Some("https://elsewhere/art")),
            node("track:2", None),
            node("track:3", Some("/gone.jpg")),
            node("artist:album:1", None),
        ];
        let covers: Vec<_> = with_covers(&conn, nodes).into_iter().map(|node| node.art_path).collect();
        let covers: Vec<_> = covers.iter().map(Option::as_deref).collect();
        let one = Some("/covers/1.jpg");
        assert_eq!(covers, [one, one, Some("https://elsewhere/art"), None, None, None]);
    }

    #[test]
    fn podcasts_and_books_take_the_place_of_recents_which_moves_to_home() {
        let ids = |nodes: Vec<BrowseNode>| nodes.into_iter().map(|node| node.id).collect::<Vec<_>>().join(" ");
        assert_eq!(ids(root_children(false)), "cat:home cat:recents cat:library");
        assert_eq!(ids(root_children(true)), "cat:home cat:podcasts cat:books cat:library");
        assert!(!ids(home_children(false)).contains("cat:recents"));
        assert!(ids(home_children(true)).starts_with("cat:home:continue cat:recents "));
    }
}
