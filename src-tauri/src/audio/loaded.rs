//! What a stream has loaded, and where it loads now. The reader of `stream-download` gives nothing any more once its
//! download broke off, not even what is there. This has it still, so that the sound goes on as far as it was loaded.
//! That reader also waits for a place the download has turned away from, until all before it is there. So what plays
//! reads from here, and asks for a place itself (`HttpMediaSource::load`).

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use stream_download::storage::temp::tempfile::{self, NamedTempFile};
use stream_download::storage::StorageProvider;

/// The parts of the file that were written, and a way to read them.
#[derive(Default)]
struct Parts {
    ranges: Vec<Range<u64>>,
    file: Option<File>,
    /// Where the next bytes go.
    writing: u64,
}

#[derive(Clone, Default)]
pub struct Loaded(Arc<(Mutex<Parts>, Condvar)>);

impl Loaded {
    fn parts(&self) -> MutexGuard<'_, Parts> {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, new: Range<u64>) {
        let mut parts = self.parts();
        parts.writing = new.end;
        match parts.ranges.iter_mut().find(|range| range.end == new.start) {
            Some(range) => range.end = new.end,
            None => parts.ranges.push(new),
        }
        self.0.1.notify_all();
    }

    fn turn_to(&self, at: u64) {
        self.parts().writing = at;
        self.0.1.notify_all();
    }

    /// Where what is there from `at` on ends, which is `at` when nothing is, and where the next bytes loaded go. Both
    /// at one moment: a piece that lands between two looks would put the download past the end it is at.
    pub fn end_and_writing(&self, at: u64) -> (u64, u64) {
        let parts = self.parts();
        let mut end = at;
        while let Some(further) = parts.ranges.iter().filter(|range| range.contains(&end)).map(|range| range.end).max() {
            end = further;
        }
        (end, parts.writing)
    }

    /// Waits until more is there, or for `most`.
    pub fn wait(&self, most: Duration) {
        drop(self.0.1.wait_timeout(self.parts(), most));
    }

    /// Whether what comes at `at` is there, or the end of what is.
    pub fn reaches(&self, at: u64) -> bool {
        self.parts().ranges.iter().any(|range| range.start <= at && at <= range.end)
    }

    /// Reads from `at` as much as is there. None if nothing is.
    pub fn read(&self, at: u64, into: &mut [u8]) -> Option<usize> {
        let mut parts = self.parts();
        let end = parts.ranges.iter().filter(|range| range.contains(&at)).map(|range| range.end).max()?;
        let most = into.len().min((end - at) as usize);
        let file = parts.file.as_mut()?;
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read(&mut into[..most]).ok().filter(|&n| n > 0)
    }
}

/// Keeps a stream in a temporary file, and `loaded` in step with it.
pub struct LoadedStorage {
    pub dir: Option<PathBuf>,
    pub loaded: Loaded,
}

impl StorageProvider for LoadedStorage {
    type Reader = BufReader<NamedTempFile>;
    type Writer = Writer;

    fn into_reader_writer(self, _content_length: Option<u64>) -> io::Result<(Self::Reader, Self::Writer)> {
        let file = match self.dir {
            Some(dir) => tempfile::Builder::new().tempfile_in(dir)?,
            None => NamedTempFile::new()?,
        };
        self.loaded.parts().file = Some(file.reopen()?);
        let writer = Writer { file: file.reopen()?, at: 0, loaded: self.loaded };
        Ok((BufReader::new(file), writer))
    }
}

pub struct Writer {
    file: File,
    at: u64,
    loaded: Loaded,
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.file.write(bytes)?;
        self.loaded.add(self.at..self.at + n as u64);
        self.at += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for Writer {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = self.file.seek(to)?;
        self.loaded.turn_to(self.at);
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::super::stream_source::open_media_source;
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const WHOLE: usize = 1_000_000;
    const SENT: usize = 600_000;

    fn byte(at: usize) -> u8 {
        (at % 251) as u8
    }

    /// Sends the first part of a file, and is gone.
    fn breaks_off() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/episode.mp3", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut to, _) = listener.accept().unwrap();
            drop(listener);
            let _ = to.read(&mut [0; 4096]);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {WHOLE}\r\nContent-Type: audio/mpeg\r\nAccept-Ranges: bytes\r\n\r\n"
            );
            let _ = to.write_all(head.as_bytes());
            let _ = to.write_all(&(0..SENT).map(byte).collect::<Vec<_>>());
            let _ = to.flush();
            std::thread::sleep(Duration::from_millis(300));
        });
        url
    }

    #[test]
    fn a_stream_that_broke_off_is_read_as_far_as_it_was_loaded() {
        let mut source = open_media_source(&breaks_off()).unwrap();
        let mut some = vec![0; 1000];
        source.read_exact(&mut some).unwrap();
        // Until the server is known to be gone.
        std::thread::sleep(Duration::from_secs(2));

        let mut read = some;
        let mut buffer = [0; 50_000];
        let ended = loop {
            match source.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(n) => read.extend_from_slice(&buffer[..n]),
                Err(e) => break Err(e),
            }
        };
        assert_eq!(read.len(), SENT);
        assert!(read.iter().enumerate().all(|(at, &b)| b == byte(at)));
        assert!(ended.is_err(), "it is not taken for the end of the file");

        assert_eq!(source.seek(SeekFrom::Start(5000)).unwrap(), 5000);
        source.read_exact(&mut buffer[..10]).unwrap();
        assert_eq!(buffer[0], byte(5000));
        assert!(source.seek(SeekFrom::Start(SENT as u64 + 5000)).is_err());
    }

    const LONG: usize = 8_000_000;

    /// Sends what is asked of a file, a megabyte a second.
    fn slow() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/book.m4b", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut to in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut asked = [0; 4096];
                    let n = to.read(&mut asked).unwrap_or(0);
                    let asked = String::from_utf8_lossy(&asked[..n]).to_ascii_lowercase();
                    let range = asked.split("range: bytes=").nth(1).and_then(|rest| rest.lines().next()?.split_once('-'));
                    let (from, end) = range.map_or((0, LONG), |(from, last)| {
                        (from.trim().parse().unwrap(), last.trim().parse::<usize>().map_or(LONG, |last| last + 1))
                    });
                    let head = if range.is_some() {
                        format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{LONG}\r\n", end - 1)
                    } else {
                        "HTTP/1.1 200 OK\r\n".to_string()
                    };
                    let head = format!("{head}Content-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n", end - from);
                    let _ = to.write_all(head.as_bytes());
                    for part in (from..end).map(byte).collect::<Vec<_>>().chunks(20_000) {
                        if to.write_all(part).is_err() {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                });
            }
        });
        url
    }

    /// Sends a whole file as fast as it can, and counts how often it was asked. What part was asked for it only heeds
    /// if it `ranges`.
    fn fast(ranges: bool) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/song.mp3", listener.local_addr().unwrap());
        let asks = Arc::new(AtomicUsize::new(0));
        let count = asks.clone();
        std::thread::spawn(move || {
            for mut to in listener.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut asked = [0; 4096];
                    let n = to.read(&mut asked).unwrap_or(0);
                    let asked = String::from_utf8_lossy(&asked[..n]).to_ascii_lowercase();
                    let from = asked.split("range: bytes=").nth(1).and_then(|rest| rest.split('-').next()?.parse().ok());
                    let (from, head) = match from.filter(|_| ranges) {
                        Some(from) => (from, format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{WHOLE}", WHOLE - 1)),
                        None => (0, "200 OK".to_string()),
                    };
                    let accepts = if ranges { "Accept-Ranges: bytes\r\n" } else { "" };
                    let much = WHOLE - from;
                    let _ = to.write_all(
                        format!("HTTP/1.1 {head}\r\nContent-Length: {much}\r\n{accepts}Connection: close\r\n\r\n").as_bytes(),
                    );
                    let _ = to.write_all(&(from..WHOLE).map(byte).collect::<Vec<_>>());
                });
            }
        });
        (url, asks)
    }

    /// The reader is as fast as the download here, so that pieces land while it looks.
    #[test]
    fn a_file_read_from_start_to_end_is_asked_for_once() {
        for ranges in [true, false] {
            for _ in 0..40 {
                let (url, asks) = fast(ranges);
                let mut source = open_media_source(&url).unwrap();
                assert_reads(&mut source, 0, WHOLE);
                assert_eq!(source.read(&mut [0; 10]).unwrap(), 0, "it is longer than it was");
                assert_eq!(asks.load(Ordering::SeqCst), 1);
            }
        }
    }

    /// It would send the start of the file for any other place, so the download goes on until it is there.
    #[test]
    fn a_jump_on_a_server_that_cannot_give_a_part_waits_for_the_right_bytes() {
        let (url, asks) = fast(false);
        let mut source = open_media_source(&url).unwrap();
        assert_reads(&mut source, 0, 1000);
        for at in [WHOLE - 700, 400_000, WHOLE - 1, 5000] {
            source.seek(SeekFrom::Start(at as u64)).unwrap();
            assert_reads(&mut source, at, (WHOLE - at).min(100_000));
        }
        assert_eq!(asks.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_last_byte_of_a_file_is_there_before_the_whole_file_is() {
        let began = std::time::Instant::now();
        let mut source = open_media_source(&slow()).unwrap();
        assert_reads(&mut source, 0, 1000);
        source.seek(SeekFrom::Start(LONG as u64 - 1)).unwrap();
        assert_reads(&mut source, LONG - 1, 1);
        assert!(began.elapsed() < Duration::from_secs(3), "it took {:?}", began.elapsed());
    }

    /// What was loaded before a look elsewhere plays on as soon as more comes, and not once a lot has.
    #[test]
    fn a_place_come_back_to_does_not_load_ahead_again() {
        let mut source = open_media_source(&slow()).unwrap();
        assert_reads(&mut source, 0, 1000);
        source.seek(SeekFrom::Start(LONG as u64 - 1400)).unwrap();
        source.seek(SeekFrom::Start(1000)).unwrap();
        let mut at = 1000;
        let mut some = vec![0; 20_000];
        let mut longest = Duration::ZERO;
        while at < 600_000 {
            let began = std::time::Instant::now();
            at += source.read(&mut some).unwrap();
            longest = longest.max(began.elapsed());
        }
        assert!(longest < Duration::from_millis(200), "it was silent for {longest:?}");
    }

    fn assert_reads(source: &mut dyn Read, at: usize, much: usize) {
        let mut read = vec![0; much];
        source.read_exact(&mut read).unwrap();
        assert!(read.iter().enumerate().all(|(n, &b)| b == byte(at + n)), "other bytes than those at {at}");
    }

    /// A book whose chapter titles stand at the end of its file: they are read first, and then between its sound.
    #[test]
    fn what_is_at_the_end_of_a_file_is_there_before_the_whole_file_is() {
        let began = std::time::Instant::now();
        let mut source = open_media_source(&slow()).unwrap();
        assert_reads(&mut source, 0, 100_000);
        let titles = LONG - 1400;
        source.seek(SeekFrom::Start(titles as u64)).unwrap();
        assert_reads(&mut source, titles, 700);
        source.seek(SeekFrom::Start(100_000)).unwrap();
        assert_reads(&mut source, 100_000, 700_000);
        assert!(began.elapsed() < Duration::from_secs(4), "it took {:?}", began.elapsed());
    }

    /// The same for a book gone on with halfway: its sound goes on from there, and is not loaded from its start.
    #[test]
    fn a_place_further_on_loads_on_after_what_is_at_the_end_was_read() {
        let began = std::time::Instant::now();
        let mut source = open_media_source(&slow()).unwrap();
        assert_reads(&mut source, 0, 1000);
        let (place, titles) = (LONG * 3 / 4, LONG - 1400);
        source.seek(SeekFrom::Start(place as u64)).unwrap();
        assert_reads(&mut source, place, 1000);
        source.seek(SeekFrom::Start(titles as u64)).unwrap();
        assert_reads(&mut source, titles, 700);
        source.seek(SeekFrom::Start(place as u64 + 1000)).unwrap();
        assert_reads(&mut source, place + 1000, 1_000_000);
        assert!(began.elapsed() < Duration::from_secs(4), "it took {:?}", began.elapsed());

        source.seek(SeekFrom::Start(300_000)).unwrap();
        assert_reads(&mut source, 300_000, 1000);
    }
}
