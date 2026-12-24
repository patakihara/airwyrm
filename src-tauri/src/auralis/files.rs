//! What is kept here of a person, each in a file only this app can read.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

/// Writes `file` whole, or leaves it as it was.
pub(super) fn write_private(file: &Path, saved: &impl Serialize) -> std::io::Result<()> {
    let next = file.with_extension("json.new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut written = options.open(&next)?;
    std::io::Write::write_all(&mut written, &serde_json::to_vec_pretty(saved)?)?;
    // On the disk before it takes the old one's place, or a phone that dies now may be left with neither.
    written.sync_all()?;
    drop(written);
    std::fs::rename(next, file)
}

/// The file that keeps `what` of `who`, whose name may hold anything.
pub(super) fn file_of(dir: &Path, what: &str, who: &str) -> PathBuf {
    let mut name = String::new();
    for byte in who.bytes() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'-' => name.push(byte as char),
            _ => name.push_str(&format!("_{byte:02x}")),
        }
    }
    dir.join(format!("auralis-{what}-{name}.json"))
}

/// What `file` holds, or null. One that cannot be read is put aside, so that what is written next does not take
/// its place.
pub(super) fn read_kept(file: &Path) -> Value {
    let read = match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.to_string()),
    };
    read.unwrap_or_else(|e| {
        tracing::error!("[AURALIS] a file kept here could not be read: {e}");
        let _ = std::fs::rename(file, file.with_extension("json.unread"));
        Value::Null
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    /// A folder of a test's own, gone with it.
    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new() -> Folder {
            let dir = std::env::temp_dir().join(format!("airwyrm-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        /// The names of the files in it.
        pub(crate) fn files(&self) -> Vec<String> {
            let files = std::fs::read_dir(&self.0).unwrap();
            let mut names: Vec<String> =
                files.map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn each_person_has_a_file_of_their_own_inside_the_folder() {
        let dir = Path::new("/app");
        assert_eq!(file_of(dir, "plays", "20f2-ab"), dir.join("auralis-plays-20f2-ab.json"));
        // Neither a name that is a path nor one that differs only in its case ends up in another's file.
        assert_eq!(file_of(dir, "plays", "../K"), dir.join("auralis-plays-_2e_2e_2f_4b.json"));
        assert_ne!(file_of(dir, "plays", "K"), file_of(dir, "plays", "k"));
    }

    #[test]
    fn a_file_half_written_leaves_the_last_whole_one() {
        let folder = Folder::new();
        let file = folder.0.join("auralis-plays-kara.json");
        write_private(&file, &json!({ "waiting": [1] })).unwrap();
        // The app died as it wrote the next one.
        std::fs::write(file.with_extension("json.new"), "{ \"waiting\": [1, ").unwrap();
        assert_eq!(read_kept(&file), json!({ "waiting": [1] }));
        write_private(&file, &json!({ "waiting": [1, 2] })).unwrap();
        assert_eq!(read_kept(&file), json!({ "waiting": [1, 2] }));
        assert_eq!(folder.files(), ["auralis-plays-kara.json"]);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_put_aside_and_not_written_over() {
        let folder = Folder::new();
        let file = folder.0.join("auralis-plays-kara.json");
        assert_eq!(read_kept(&file), Value::Null);
        std::fs::write(&file, "half").unwrap();
        assert_eq!(read_kept(&file), Value::Null);
        write_private(&file, &json!({})).unwrap();
        assert_eq!(folder.files(), ["auralis-plays-kara.json", "auralis-plays-kara.json.unread"]);
    }
}
