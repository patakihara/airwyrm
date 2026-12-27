//! What a stream has loaded. The reader of `stream-download` gives nothing any more once its download broke off, not
//! even what is there. This has it still, so that the sound goes on as far as it was loaded.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use stream_download::storage::temp::tempfile::{self, NamedTempFile};
use stream_download::storage::StorageProvider;

/// The parts of the file that were written, and a way to read them.
#[derive(Default)]
struct Parts {
    ranges: Vec<Range<u64>>,
    file: Option<File>,
}

#[derive(Clone, Default)]
pub struct Loaded(Arc<Mutex<Parts>>);

impl Loaded {
    fn parts(&self) -> MutexGuard<'_, Parts> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, new: Range<u64>) {
        let ranges = &mut self.parts().ranges;
        match ranges.iter_mut().find(|range| range.end == new.start) {
            Some(range) => range.end = new.end,
            None => ranges.push(new),
        }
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
        Ok(self.at)
    }
}

#[cfg(test)]
mod tests {
    use super::super::stream_source::open_media_source;
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;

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
}
