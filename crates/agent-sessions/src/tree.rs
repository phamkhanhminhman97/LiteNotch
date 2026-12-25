//! Finds the JSONL files under a directory without listing unchanged directories again.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// A listing made this soon after the directory changed is not kept, because a file created
/// within the same timestamp tick would leave the directory mtime as it was.
const RACY: Duration = Duration::from_secs(2);

/// A directory that has not changed for this long and holds nothing to visit is looked at once per
/// REST. There is one for each day that Codex was used, and asking for all of them adds up.
const OLD: Duration = Duration::from_secs(3600);
const REST: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(crate) struct Tree {
    mtime: Option<SystemTime>,
    files: Vec<PathBuf>,
    dirs: Vec<(PathBuf, Tree)>,
    /// When an old directory without anything to visit was last looked at.
    rests_since: Option<SystemTime>,
}

impl Tree {
    /// Calls `visit` for each `.jsonl` file at most `depth` directories below `dir`.
    ///
    /// A directory's mtime changes when entries are added or removed, not when a file in it is
    /// appended to, so an unchanged mtime means the cached listing still holds.
    pub fn visit(&mut self, dir: &Path, depth: u8, now: SystemTime, visit: &mut impl FnMut(&Path)) {
        let since = |time: SystemTime| now.duration_since(time).ok();
        if self
            .rests_since
            .and_then(since)
            .is_some_and(|age| age < REST)
        {
            return;
        }
        let Ok(mtime) = fs::metadata(dir).and_then(|meta| meta.modified()) else {
            *self = Self::default();
            return;
        };
        if self.mtime != Some(mtime) {
            self.list(dir, depth);
            let settled = since(mtime).is_some_and(|age| age > RACY);
            self.mtime = settled.then_some(mtime);
        }
        let rests = self.files.is_empty()
            && self.dirs.is_empty()
            && since(mtime).is_some_and(|age| age > OLD);
        self.rests_since = rests.then_some(now);
        for file in &self.files {
            visit(file);
        }
        for (path, tree) in &mut self.dirs {
            tree.visit(path, depth - 1, now, visit);
        }
    }

    fn list(&mut self, dir: &Path, depth: u8) {
        let mut known = std::mem::take(&mut self.dirs);
        self.files.clear();
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if depth > 0 {
                    let path = entry.path();
                    let tree = match known.iter().position(|(known, _)| *known == path) {
                        Some(index) => known.swap_remove(index).1,
                        None => Self::default(),
                    };
                    self.dirs.push((path, tree));
                }
            } else if entry.file_name().as_encoded_bytes().ends_with(b".jsonl") {
                self.files.push(entry.path());
            }
        }
    }
}
