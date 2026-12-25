//! Folders on another computer or drive, which can take half a minute to fail.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, mpsc};
use std::time::Duration;

use crate::Env;

/// A sleeping disk or a slow network answers within this time.
const PATIENCE: Duration = Duration::from_secs(3);

/// Folders that somebody still waits for.
static WAITING: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

/// Whether the system can tell in time if `folder` is there. Nothing below the
/// person's own folder is asked about.
pub(crate) fn answers(folder: &Path, env: &Env) -> bool {
    folder.starts_with(&env.home) || answers_in(folder, PATIENCE, |f| drop(f.metadata()))
}

fn answers_in(folder: &Path, patience: Duration, ask: impl FnOnce(&Path) + Send + 'static) -> bool {
    let waiting = || WAITING.lock().unwrap_or_else(|e| e.into_inner());
    if !waiting().insert(folder.to_owned()) {
        return false; // No answer since the last time.
    }
    let (send, answer) = mpsc::channel();
    let asked = folder.to_owned();
    // Nothing can stop such a call, so it gets a thread that may be left behind.
    let thread = std::thread::Builder::new().spawn(move || {
        ask(&asked);
        waiting().remove(&asked);
        let _ = send.send(());
    });
    if thread.is_err() {
        waiting().remove(folder);
        return true;
    }
    answer.recv_timeout(patience).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_silent_folder_is_waited_for_only_once() {
        let folder = Path::new("/silent/for/this/test");
        let short = Duration::from_millis(50);
        let (free, wait) = mpsc::channel::<()>();
        assert!(!answers_in(folder, short, move |_| {
            let _ = wait.recv();
        }));
        let begin = Instant::now();
        assert!(!answers_in(folder, Duration::from_secs(60), |_| ()));
        assert!(begin.elapsed() < Duration::from_secs(30));
        drop(free);
        while !answers_in(folder, Duration::from_secs(60), |_| ()) {
            std::thread::sleep(short);
        }
    }
}
