//! Joins a song's file with the song it was downloaded from, where a scan of the folder took the note of it away: the
//! file is a song of its own then, and Auralis's streams beside it.
//!
//! Only a sure match counts. The file lies in the folder downloads go to, under the name a download of that song
//! gets, with the song's title, artist, album, number and length, and no other file or song fits as well.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, Transaction, params};

use super::library::SOURCE;
use crate::db::{Database, queries};

/// How many seconds a file's length may differ from what Auralis says.
const LENGTH: i32 = 2;

struct Song {
    id: i64,
    path: String,
    title: String,
    artist: String,
    album: String,
    number: Option<i32>,
    duration: i32,
}

pub(super) fn rejoin_all(db: &Database, folder: &str) -> Result<usize, String> {
    let mut conn = db.conn.lock().map_err(|e| e.to_string())?;
    let mut all = || -> rusqlite::Result<usize> {
        let tx = conn.transaction()?;
        let joined = rejoin(&tx, folder)?;
        tx.commit()?;
        Ok(joined)
    };
    all().map_err(|e| e.to_string())
}

/// Joins what surely belongs together and says how many songs that were. `folder` is where downloads go.
fn rejoin(tx: &Transaction, folder: &str) -> rusqlite::Result<usize> {
    let folder = Path::new(folder);
    let real = folder.canonicalize().unwrap_or_else(|_| folder.into());
    let files: Vec<Song> = songs(tx, "external_id IS NULL AND COALESCE(source_type, 'local') = 'local'")?
        .into_iter()
        .filter(|file| Path::new(&file.path).parent().is_some_and(|at| at == folder || at == real))
        .filter(|file| Path::new(&file.path).is_file())
        .collect();
    if files.is_empty() {
        return Ok(0);
    }
    let mut streams: HashMap<String, Vec<Song>> = HashMap::new();
    for song in songs(tx, &format!("external_id IS NOT NULL AND source_type = '{SOURCE}'"))? {
        streams.entry(file_name(&song)).or_default().push(song);
    }
    let mut fits: HashMap<i64, Vec<&Song>> = HashMap::new();
    for file in &files {
        let name = Path::new(&file.path).file_stem().and_then(|name| name.to_str()).unwrap_or_default();
        let mut same = streams.get(name).into_iter().flatten().filter(|song| is_same(file, song));
        if let (Some(song), None) = (same.next(), same.next()) {
            fits.entry(song.id).or_default().push(file);
        }
    }
    let mut joined = 0;
    for (song, files) in fits {
        if let [file] = files[..] {
            join(tx, song, file)?;
            joined += 1;
        }
    }
    Ok(joined)
}

fn songs(conn: &Connection, which: &str) -> rusqlite::Result<Vec<Song>> {
    conn.prepare(&format!(
        "SELECT id, path, title, artist, album, track_number, duration FROM tracks
         WHERE title <> '' AND artist <> '' AND album <> '' AND duration > 0 AND {which}",
    ))?
    .query_map([], |row| {
        Ok(Song {
            id: row.get(0)?,
            path: row.get(1)?,
            title: row.get(2)?,
            artist: row.get(3)?,
            album: row.get(4)?,
            number: row.get(5)?,
            duration: row.get(6)?,
        })
    })?
    .collect()
}

/// The name `generateFilename` in `downloadService.ts` gives a song's file, without its ending.
fn file_name(song: &Song) -> String {
    let safe = |name: &str| name.replace(['<', '>', ':', '"', '/', '\\', '|', '?', '*'], "_").trim().to_string();
    format!("{} - {}", safe(&song.artist), safe(&song.title))
}

fn is_same(file: &Song, song: &Song) -> bool {
    written(&file.title) == written(&song.title)
        && written(&file.artist) == written(&song.artist)
        && written(&file.album) == written(&song.album)
        && (file.number.is_none() || song.number.is_none() || file.number == song.number)
        && (file.duration - song.duration).abs() <= LENGTH
}

/// A name as a download may write it in a tag, which leaves out some signs, such as a curly quote.
fn written(name: &str) -> String {
    let kept: String = name.chars().filter(|c| c.is_ascii() || c.is_alphanumeric() || c.is_whitespace()).collect();
    kept.trim().to_string()
}

/// The song Auralis knows takes the file, with what was read from it, and the plays, playlists and likes of both.
fn join(tx: &Transaction, song: i64, file: &Song) -> rusqlite::Result<()> {
    // No two rows may have the same one.
    let file_id: Option<String> = tx.query_row("SELECT file_id FROM tracks WHERE id = ?1", [file.id], |row| row.get(0))?;
    tx.execute("UPDATE tracks SET file_id = NULL WHERE id = ?1", [file.id])?;
    tx.execute(
        "UPDATE tracks SET
            (format, bitrate, content_hash, musicbrainz_recording_id, metadata_json, mtime, size,
             replay_gain_track_db, replay_gain_track_peak, replay_gain_album_db, replay_gain_album_peak, date_added, file_id)
            = (SELECT format, bitrate, content_hash, musicbrainz_recording_id, metadata_json, mtime, size,
                 replay_gain_track_db, replay_gain_track_peak, replay_gain_album_db, replay_gain_album_peak,
                 MIN(COALESCE(date_added, tracks.date_added), COALESCE(tracks.date_added, date_added)), ?3
               FROM tracks AS file WHERE file.id = ?1)
         WHERE id = ?2",
        params![file.id, song, file_id],
    )?;
    queries::update_track_after_download(tx, song, &file.path)
}

#[cfg(test)]
mod tests {
    use super::super::files::tests::Folder;
    use super::*;

    struct Phone {
        folder: Folder,
        conn: Connection,
    }

    impl Phone {
        fn new() -> Phone {
            let conn = Connection::open_in_memory().unwrap();
            crate::db::schema::init_schema(&conn).unwrap();
            conn.execute_batch("INSERT INTO albums (id, name, artist) VALUES (1, 'Moss', 'Kara');").unwrap();
            Phone { folder: Folder::new(), conn }
        }

        fn at(&self, name: &str) -> String {
            self.folder.0.join(name).to_str().unwrap().into()
        }

        /// A file whose row a scan wrote anew, as the versions with the fault left it.
        fn file(&self, id: i64, name: &str, title: &str, duration: i32) {
            std::fs::write(self.folder.0.join(name), "sound").unwrap();
            self.conn
                .execute(
                    "INSERT INTO tracks (id, path, title, artist, album, album_id, track_number, duration, format, mtime, date_added,
                                         file_id, content_hash)
                     VALUES (?1, ?2, ?3, 'Kara', 'Moss', 1, 2, ?4, 'Flac', 5, '2026-11-01 10:00:00', 'dev:' || ?1, 'hash')",
                    params![id, self.at(name), title, duration],
                )
                .unwrap();
        }

        fn stream(&self, id: i64, key: &str, title: &str, album: &str, duration: i32) {
            self.conn
                .execute(
                    "INSERT INTO tracks (id, path, title, artist, album, album_id, track_number, duration, source_type,
                                         external_id, cover_url, date_added)
                     VALUES (?1, 'auralis://' || ?2, ?3, 'Kara', ?4, 1, 2, ?5, 'auralis', ?2, 'auralis-cover://m', '2026-12-01 10:00:00')",
                    params![id, key, title, album, duration],
                )
                .unwrap();
        }

        fn rejoin(&mut self) -> usize {
            let folder = self.folder.0.to_str().unwrap().to_string();
            let tx = self.conn.transaction().unwrap();
            let joined = rejoin(&tx, &folder).unwrap();
            tx.commit().unwrap();
            joined
        }

        fn ids(&self) -> Vec<i64> {
            let mut rows = self.conn.prepare("SELECT id FROM tracks ORDER BY id").unwrap();
            rows.query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        }
    }

    #[test]
    fn a_download_that_lost_its_song_is_that_song_again_with_all_that_was_kept_of_both() {
        let mut phone = Phone::new();
        phone.file(3, "Kara - Rain_ Again.flac", "Rain: Again", 201);
        phone.stream(8, "jellyfin:a", "Rain: Again", "Moss", 202);
        phone.conn.execute_batch(
            "INSERT INTO playlists (id, name) VALUES (1, 'Mine'), (2, 'Both');
             INSERT INTO playlist_tracks (playlist_id, track_id, position) VALUES (1, 3, 4), (2, 3, 0), (2, 8, 1);
             INSERT INTO play_history (track_id, album_id) VALUES (3, 1), (3, 1), (8, 1);
             INSERT INTO liked_tracks (track_id) VALUES (3);",
        )
        .unwrap();

        assert_eq!(phone.rejoin(), 1);
        assert_eq!(phone.ids(), [8]);
        let song = queries::get_track_by_id(&phone.conn, 8).unwrap().unwrap();
        assert_eq!(song.external_id.as_deref(), Some("jellyfin:a"));
        assert_eq!(song.path, phone.at("Kara - Rain_ Again.flac"));
        assert_eq!(song.local_src.as_deref(), Some(&*song.path));
        assert_eq!((song.source_type.as_deref(), song.format.as_deref()), (Some("local"), Some("Flac")));
        let one = |sql: &str| phone.conn.query_row(sql, [], |row| row.get::<_, String>(0)).unwrap();
        assert_eq!(one("SELECT date_added FROM tracks"), "2026-11-01 10:00:00");
        assert_eq!(one("SELECT mtime || ' ' || file_id FROM tracks"), "5 dev:3");
        assert_eq!(one("SELECT group_concat(track_id) FROM play_history"), "8,8,8");
        assert_eq!(one("SELECT group_concat(playlist_id || ':' || track_id) FROM playlist_tracks"), "1:8,2:8");
        assert_eq!(one("SELECT CAST(track_id AS TEXT) FROM liked_tracks"), "8");

        assert_eq!(phone.rejoin(), 0);
        assert_eq!(phone.ids(), [8]);
    }

    #[test]
    fn a_tag_that_lacks_a_sign_the_download_leaves_out_is_the_songs_still() {
        let mut phone = Phone::new();
        phone.file(3, "Kara - Don\u{2019}t.mp3", "Dont", 100);
        phone.stream(8, "jellyfin:a", "Don\u{2019}t", "Moss", 100);
        assert_eq!(phone.rejoin(), 1);
    }

    #[test]
    fn what_is_not_sure_stays_as_it_is() {
        // Another length, another album, another name of the file.
        let mut phone = Phone::new();
        phone.file(1, "Kara - One.mp3", "One", 100);
        phone.stream(11, "jellyfin:1", "One", "Moss", 103);
        phone.file(2, "Kara - Two.mp3", "Two", 100);
        phone.stream(12, "jellyfin:2", "Two", "Moss, live", 100);
        phone.file(3, "03 Three.mp3", "Three", 100);
        phone.stream(13, "jellyfin:3", "Three", "Moss", 100);
        // Two songs one file could be, and two files one song could have.
        phone.file(4, "Kara - Four.mp3", "Four", 100);
        phone.stream(14, "jellyfin:4", "Four", "Moss", 100);
        phone.stream(15, "jellyfin:5", "Four", "Moss", 101);
        phone.file(5, "Kara - Six.mp3", "Six", 100);
        phone.file(6, "Kara - Six.flac", "Six", 100);
        phone.stream(16, "jellyfin:6", "Six", "Moss", 100);
        // A file that is gone.
        phone.file(7, "Kara - Seven.mp3", "Seven", 100);
        std::fs::remove_file(phone.at("Kara - Seven.mp3")).unwrap();
        phone.stream(17, "jellyfin:7", "Seven", "Moss", 100);
        let before = phone.ids();
        assert_eq!(phone.rejoin(), 0);
        assert_eq!(phone.ids(), before);
    }

    #[test]
    fn a_file_outside_the_folder_of_downloads_is_ones_own() {
        let mut phone = Phone::new();
        std::fs::create_dir(phone.folder.0.join("Mine")).unwrap();
        phone.file(1, "Mine/Kara - One.mp3", "One", 100);
        phone.stream(11, "jellyfin:1", "One", "Moss", 100);
        assert_eq!(phone.rejoin(), 0);
        assert_eq!(phone.ids(), [1, 11]);
    }
}
