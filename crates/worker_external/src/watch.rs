//! Decides when a file in the watch folder is complete.
//!
//! A file counts as complete once its size and modification time haven't changed for
//! the settle time. Looking at the folder (instead of subscribing to file events) also
//! works where those don't arrive: network mounts, WSL's `/mnt`, Windows.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// what is uploaded
const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "webp", "mp4"];
/// tries per file, counting the first
const MAX_ATTEMPTS: u32 = 5;
/// wait before retry `n` is `n` times this
const RETRY_STEP: Duration = Duration::from_secs(10);

/// The state of a file at one look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sig {
    pub size: u64,
    pub modified: SystemTime,
}

#[derive(Debug)]
enum Status {
    /// not uploaded yet
    Pending,
    Uploaded,
    /// failed before, may try again from `not_before`
    Retry {
        attempts: u32,
        not_before: Instant,
    },
    /// not worth trying again
    Skipped,
}

#[derive(Debug)]
struct Entry {
    sig: Sig,
    /// since when `sig` hasn't changed
    since: Instant,
    status: Status,
    /// said that the content isn't complete, for this `sig`
    warned: bool,
}

pub struct Tracker {
    settle: Duration,
    entries: HashMap<PathBuf, Entry>,
}

impl Tracker {
    pub fn new(settle: Duration) -> Self {
        Self {
            settle,
            entries: HashMap::new(),
        }
    }

    /// A file that is already there when the worker starts is not uploaded, unless it
    /// changes later.
    pub fn baseline(&mut self, path: PathBuf, sig: Sig, now: Instant) {
        let entry = Entry {
            sig,
            since: now,
            status: Status::Uploaded,
            warned: false,
        };
        self.entries.insert(path, entry);
    }

    /// Call for every file at every look. `true` means it is complete and should be
    /// uploaded now.
    pub fn observe(&mut self, path: &Path, sig: Sig, now: Instant) -> bool {
        let Some(entry) = self.entries.get_mut(path) else {
            let entry = Entry {
                sig,
                since: now,
                status: Status::Pending,
                warned: false,
            };
            self.entries.insert(path.to_path_buf(), entry);
            return false;
        };
        if entry.sig != sig {
            // written to (again): wait for it to settle, and upload it as new
            entry.sig = sig;
            entry.since = now;
            entry.status = Status::Pending;
            entry.warned = false;
            return false;
        }
        let settled = now.duration_since(entry.since) >= self.settle && sig.size > 0;
        match entry.status {
            Status::Pending => settled,
            Status::Retry { not_before, .. } => settled && now >= not_before,
            Status::Uploaded | Status::Skipped => false,
        }
    }

    /// The content of a settled file is still incomplete. Returns whether this is the first
    /// time for this version of the file, so that it is only said once. The file stays as it
    /// is, and is looked at again at the next look.
    pub fn incomplete(&mut self, path: &Path) -> bool {
        match self.entries.get_mut(path) {
            Some(entry) => !std::mem::replace(&mut entry.warned, true),
            None => false,
        }
    }

    pub fn uploaded(&mut self, path: &Path) {
        self.set(path, Status::Uploaded);
    }

    /// never tried again, unless the file changes
    pub fn skip(&mut self, path: &Path) {
        self.set(path, Status::Skipped);
    }

    /// Tries again later, up to [`MAX_ATTEMPTS`] times in total. Returns whether it will.
    pub fn failed(&mut self, path: &Path, now: Instant) -> bool {
        let attempts = match self.entries.get(path).map(|e| &e.status) {
            Some(Status::Retry { attempts, .. }) => attempts + 1,
            _ => 1,
        };
        if attempts >= MAX_ATTEMPTS {
            self.set(path, Status::Skipped);
            return false;
        }
        let not_before = now + RETRY_STEP * attempts;
        self.set(
            path,
            Status::Retry {
                attempts,
                not_before,
            },
        );
        true
    }

    /// forgets the files that are gone
    pub fn retain(&mut self, present: &HashSet<PathBuf>) {
        self.entries.retain(|path, _| present.contains(path));
    }

    fn set(&mut self, path: &Path, status: Status) {
        if let Some(entry) = self.entries.get_mut(path) {
            entry.status = status;
        }
    }
}

/// The files to consider under `dir`, subfolders included. Symlinks are ignored, so
/// nothing outside the folder can be reached through it.
pub fn scan(dir: &Path) -> std::io::Result<Vec<(PathBuf, Sig)>> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let path = entry?.path();
            // a file can vanish between listing and looking at it
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                pending.push(path);
            } else if meta.is_file() && wanted(&path) {
                let Ok(modified) = meta.modified() else {
                    continue;
                };
                let sig = Sig {
                    size: meta.len(),
                    modified,
                };
                found.push((path, sig));
            }
        }
    }
    Ok(found)
}

fn wanted(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: Duration = Duration::from_secs(5);

    fn sig(size: u64, secs: u64) -> Sig {
        Sig {
            size,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(secs),
        }
    }

    fn at(t0: Instant, secs: u64) -> Instant {
        t0 + Duration::from_secs(secs)
    }

    #[test]
    fn waits_until_the_file_stops_changing() {
        let (t0, path) = (Instant::now(), Path::new("a.png"));
        let mut tracker = Tracker::new(SETTLE);
        assert!(!tracker.observe(path, sig(10, 0), at(t0, 0)));
        // still growing: the clock starts over each time
        assert!(!tracker.observe(path, sig(20, 3), at(t0, 3)));
        assert!(!tracker.observe(path, sig(30, 6), at(t0, 6)));
        assert!(!tracker.observe(path, sig(30, 6), at(t0, 10)));
        assert!(tracker.observe(path, sig(30, 6), at(t0, 11)));
    }

    #[test]
    fn an_empty_file_is_never_complete() {
        let (t0, path) = (Instant::now(), Path::new("a.png"));
        let mut tracker = Tracker::new(SETTLE);
        tracker.observe(path, sig(0, 0), at(t0, 0));
        assert!(!tracker.observe(path, sig(0, 0), at(t0, 60)));
    }

    #[test]
    fn files_that_were_there_at_the_start_are_left_alone() {
        let (t0, path) = (Instant::now(), PathBuf::from("old.png"));
        let mut tracker = Tracker::new(SETTLE);
        tracker.baseline(path.clone(), sig(10, 0), at(t0, 0));
        assert!(!tracker.observe(&path, sig(10, 0), at(t0, 60)));
        // until someone writes to it
        assert!(!tracker.observe(&path, sig(11, 70), at(t0, 70)));
        assert!(tracker.observe(&path, sig(11, 70), at(t0, 76)));
    }

    #[test]
    fn uploads_once() {
        let (t0, path) = (Instant::now(), Path::new("a.png"));
        let mut tracker = Tracker::new(SETTLE);
        tracker.observe(path, sig(10, 0), at(t0, 0));
        assert!(tracker.observe(path, sig(10, 0), at(t0, 6)));
        tracker.uploaded(path);
        assert!(!tracker.observe(path, sig(10, 0), at(t0, 20)));
    }

    #[test]
    fn retries_a_failure_after_a_pause_and_then_gives_up() {
        let (t0, path) = (Instant::now(), Path::new("a.png"));
        let mut tracker = Tracker::new(SETTLE);
        tracker.observe(path, sig(10, 0), at(t0, 0));
        assert!(tracker.observe(path, sig(10, 0), at(t0, 6)));
        assert!(tracker.failed(path, at(t0, 6)));
        // first retry waits 10s
        assert!(!tracker.observe(path, sig(10, 0), at(t0, 12)));
        assert!(tracker.observe(path, sig(10, 0), at(t0, 16)));
        let mut now = 16;
        for _ in 0..2 {
            assert!(tracker.failed(path, at(t0, now)));
            now += 100;
        }
        assert!(tracker.failed(path, at(t0, now)));
        assert!(!tracker.failed(path, at(t0, now + 1)));
        assert!(!tracker.observe(path, sig(10, 0), at(t0, now + 1000)));
    }

    #[test]
    fn an_incomplete_file_is_said_once_until_it_changes() {
        let (t0, path) = (Instant::now(), Path::new("a.mp4"));
        let mut tracker = Tracker::new(SETTLE);
        tracker.observe(path, sig(10, 0), at(t0, 0));
        assert!(tracker.observe(path, sig(10, 0), at(t0, 6)));
        assert!(tracker.incomplete(path));
        // still settled, so still up for looking at, but not said again
        assert!(tracker.observe(path, sig(10, 0), at(t0, 7)));
        assert!(!tracker.incomplete(path));
        // it grows: another version
        assert!(!tracker.observe(path, sig(20, 8), at(t0, 8)));
        assert!(tracker.observe(path, sig(20, 8), at(t0, 14)));
        assert!(tracker.incomplete(path));
    }

    #[test]
    fn forgets_vanished_files() {
        let (t0, path) = (Instant::now(), PathBuf::from("a.png"));
        let mut tracker = Tracker::new(SETTLE);
        tracker.observe(&path, sig(10, 0), at(t0, 0));
        tracker.retain(&HashSet::new());
        // seen as new again
        assert!(!tracker.observe(&path, sig(10, 0), at(t0, 100)));
    }

    #[test]
    fn scan_finds_wanted_files_in_subfolders() {
        let dir = std::env::temp_dir().join(format!("scan-{}", std::process::id()));
        let sub = dir.join("2026-12-03");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("a.PNG"), b"x").unwrap();
        std::fs::write(dir.join("b.mp4"), b"xx").unwrap();
        std::fs::write(dir.join("c.txt"), b"x").unwrap();
        std::fs::write(dir.join("d.png.tmp"), b"x").unwrap();
        let mut names: Vec<_> = scan(&dir)
            .unwrap()
            .into_iter()
            .map(|(p, s)| {
                (
                    p.file_name().unwrap().to_string_lossy().into_owned(),
                    s.size,
                )
            })
            .collect();
        names.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, vec![("a.PNG".into(), 1), ("b.mp4".into(), 2)]);
    }
}
