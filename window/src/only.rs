//! Lets only one copy run. A second start asks the running one to show its
//! window, or to make room if it is older.
//!
//! The running copy holds a lock on a file, which the system frees even after a
//! crash, and watches the folder for a request from the next one.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::update::{VERSION, number};

/// Closing saves first, which can take a moment.
const MAKE_ROOM: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Show,
    Quit,
}

/// Keep this until the program ends.
pub struct Only {
    dir: PathBuf,
    lock: Option<File>,
    watcher: Option<RecommendedWatcher>,
}

/// `None` when another copy runs and was asked to show its window.
pub fn start(dir: &Path) -> Option<Only> {
    start_as(dir, VERSION)
}

fn start_as(dir: &Path, version: &str) -> Option<Only> {
    let _ = fs::create_dir_all(dir);
    let only = |lock| Only {
        dir: dir.to_owned(),
        lock,
        watcher: None,
    };
    // Better two copies than none, where the folder cannot be written to.
    let Ok(lock) = File::create(dir.join("lock")) else {
        return Some(only(None));
    };
    let mut free = lock.try_lock();
    if matches!(free, Err(TryLockError::WouldBlock)) {
        let running = fs::read_to_string(dir.join("version")).unwrap_or_default();
        if number(version) <= number(&running) {
            let _ = fs::write(dir.join("request"), "show");
            return None;
        }
        let _ = fs::write(dir.join("request"), "quit");
        let until = Instant::now() + MAKE_ROOM;
        while matches!(free, Err(TryLockError::WouldBlock)) {
            if Instant::now() >= until {
                let _ = fs::write(dir.join("request"), "show");
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
            free = lock.try_lock();
        }
    }
    let _ = fs::remove_file(dir.join("request"));
    let _ = fs::write(dir.join("version"), version);
    Some(only(Some(lock)))
}

impl Only {
    /// Calls `on` for every later start. Calls come from another thread.
    pub fn listen(&mut self, on: impl Fn(Request) + Clone + Send + 'static) {
        if self.lock.is_none() {
            return;
        }
        let file = self.dir.join("request");
        let handle = move || {
            let request = match fs::read_to_string(&file).as_deref() {
                Ok("show") => Request::Show,
                Ok("quit") => Request::Quit,
                // Still being written, or already taken.
                Ok("") | Err(_) => return,
                // Reading it can count as a change, so it must not stay.
                Ok(_) => {
                    let _ = fs::remove_file(&file);
                    return;
                }
            };
            let _ = fs::remove_file(&file);
            on(request);
        };
        let first = handle.clone();
        self.watcher = notify::recommended_watcher(move |_| handle())
            .and_then(|mut w| {
                w.watch(&self.dir, RecursiveMode::NonRecursive)?;
                Ok(w)
            })
            .ok();
        // One may have come before anybody watched.
        first();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_second_start_shows_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = start_as(dir.path(), "0.9.0").unwrap();
        let (send, requests) = mpsc::channel();
        first.listen(move |r| send.send(r).unwrap());
        for version in ["0.9.0", "0.8.7"] {
            assert!(start_as(dir.path(), version).is_none());
            let request = requests.recv_timeout(Duration::from_secs(5));
            assert_eq!(request, Ok(Request::Show));
        }
        drop(first);
        assert!(start_as(dir.path(), "0.8.7").is_some());
    }

    #[test]
    fn an_unknown_request_does_not_stay() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = start_as(dir.path(), "0.9.0").unwrap();
        first.listen(|_| panic!("nobody asked"));
        let request = dir.path().join("request");
        fs::write(&request, "dance").unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while request.exists() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_newer_version_takes_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = start_as(dir.path(), "0.9.0").unwrap();
        let (send, requests) = mpsc::channel();
        first.listen(move |r| send.send(r).unwrap());
        let closing = std::thread::spawn(move || {
            let request = requests.recv_timeout(Duration::from_secs(5));
            assert_eq!(request, Ok(Request::Quit));
            drop(first);
        });
        assert!(start_as(dir.path(), "0.10.0").is_some());
        closing.join().unwrap();
    }
}
