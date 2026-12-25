//! Follows an append-only JSONL file without rereading what was already parsed.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::Stamp;

const TAIL: u64 = 64 * 1024;
/// One line can be several MB (a tool output, a compacted history), so the first tail window
/// may hold no complete line. The window grows up to this size before giving up.
const MAX_TAIL: u64 = 1024 * 1024;
/// A larger append is not replayed. The follower starts over from the tail and forgets what came
/// before it, such as a question, so there is room for a line of several MB with a picture in it.
const MAX_APPEND: u64 = 4 * 1024 * 1024;

pub(crate) trait Fold {
    fn line(&mut self, line: &[u8]);
    /// Whether the lines seen so far tell if a turn is in progress.
    fn settled(&self) -> bool;
    /// Drops turn state before lines are fed from a new starting point.
    fn restart(&mut self);
}

#[derive(Default)]
pub(crate) struct Follower<S> {
    pub state: S,
    stamp: Option<Stamp>,
    offset: u64,
    mid_file: bool,
}

impl<S: Fold> Follower<S> {
    /// Returns true when the file changed since the last call and was read.
    pub fn update(&mut self, path: &Path, stamp: Stamp) -> bool {
        if self.stamp == Some(stamp) {
            return false;
        }
        let len = stamp.1;
        let read = match len.checked_sub(self.offset) {
            Some(appended) if self.stamp.is_some() && appended <= MAX_APPEND => {
                read_range(path, self.offset, len).map(|buf| self.offset += self.feed(&buf))
            }
            _ => self.read_tail(path, len),
        };
        if read.is_ok() {
            self.stamp = Some(stamp);
        }
        read.is_ok()
    }

    /// True when the state was built from a tail window that did not reach the start of the file.
    pub fn mid_file(&self) -> bool {
        self.mid_file
    }

    fn read_tail(&mut self, path: &Path, len: u64) -> io::Result<()> {
        let mut window = TAIL;
        loop {
            let start = len.saturating_sub(window);
            let buf = read_range(path, start, len)?;
            // Unless it starts at byte 0, the window begins partway through a line.
            let skip = match start {
                0 => 0,
                _ => buf
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(buf.len(), |i| i + 1),
            };
            self.state.restart();
            self.offset = start + skip as u64 + self.feed(&buf[skip..]);
            self.mid_file = start > 0;
            if self.state.settled() || start == 0 || window >= MAX_TAIL {
                return Ok(());
            }
            window *= 4;
        }
    }

    /// Feeds complete lines and returns how many bytes they span. A trailing line that is still
    /// being written stays unread until its newline arrives.
    fn feed(&mut self, buf: &[u8]) -> u64 {
        let end = buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        for line in buf[..end].split(|&b| b == b'\n') {
            if !line.is_empty() {
                self.state.line(line);
            }
        }
        end as u64
    }
}

pub(crate) fn read_range(path: &Path, start: u64, end: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((end - start) as usize);
    file.take(end - start).read_to_end(&mut buf)?;
    Ok(buf)
}
