//! Looks for new versions in the background, and hands over to one when the
//! person says so. `tokhog-update` does the work.
//!
//! The old program stays until the new one has drawn its window. If that does not
//! happen, the old one goes back and starts again.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use tokhog_update::{CHANGELOG, Release, VERSION, number, possible};
use tokhog_update::{Error, Program, Swapped, download, forget_old, look, swap};

/// How long the new version may take until its window is there.
const PATIENCE: Duration = Duration::from_secs(40);
/// Tells the new version that somebody waits to hear that it works.
const FIRST_RUN: &str = "--updated";

pub fn can_install(release: &Release) -> bool {
    release.has(Program::Window)
}

/// An update that was put in place but has not shown yet that it works.
pub struct Pending {
    swapped: Swapped,
    child: Child,
    begin: Instant,
    /// The new version writes its number here once its window is there.
    works: PathBuf,
    version: String,
}

fn works_file(dir: &Path) -> PathBuf {
    dir.join("works")
}

/// Downloads, checks and starts the new version, which then asks this one to
/// close. `dir` is where both keep their files.
fn install(release: &Release, dir: &Path) -> Result<Pending, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = download(release, Program::Window).map_err(|e| e.to_string())?;
    put(&program, &bytes, &release.version, dir)
}

fn put(program: &Path, bytes: &[u8], version: &str, dir: &Path) -> Result<Pending, String> {
    let works = works_file(dir);
    let _ = fs::remove_file(&works);
    let swapped = swap(program, bytes).map_err(|e| e.to_string())?;
    match Command::new(program).arg(FIRST_RUN).spawn() {
        Ok(child) => Ok(Pending {
            swapped,
            child,
            begin: Instant::now(),
            works,
            version: version.to_owned(),
        }),
        Err(e) => {
            let _ = swapped.back();
            Err(format!("the new version did not start: {e}"))
        }
    }
}

impl Pending {
    /// `Some(true)` once the new version works, and `Some(false)` when it will not.
    fn works(&mut self) -> Option<bool> {
        if fs::read_to_string(&self.works).is_ok_and(|v| v == self.version) {
            return Some(true);
        }
        let ended = !matches!(self.child.try_wait(), Ok(None));
        (ended || self.begin.elapsed() > PATIENCE).then_some(false)
    }

    /// Call this after the window closed and everything is saved. Brings the old
    /// version back if the new one does not work.
    pub fn finish(mut self) {
        let works = loop {
            match self.works() {
                Some(works) => break works,
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        if !works {
            self.back();
            let _ = Command::new(self.swapped.program()).spawn();
        }
    }

    /// Whether the new version will not take over. Puts the old one back then.
    fn failed(&mut self) -> bool {
        let failed = self.works() == Some(false);
        if failed {
            self.back();
        }
        failed
    }

    fn back(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.swapped.back();
    }
}

/// Call this when the window is there. The version before is kept until the start
/// after an update, in case the person wants it back.
pub fn started(dir: &Path) {
    if std::env::args().any(|a| a == FIRST_RUN) {
        let _ = fs::write(works_file(dir), VERSION);
    } else if let Ok(program) = std::env::current_exe()
        && works_file(dir).exists()
    {
        forget_old(&program);
        let _ = fs::remove_file(works_file(dir));
    }
}

/// Where looking or installing has come.
pub enum State {
    /// Not looked yet, or what came of it, in words.
    Said(String),
    Looking,
    Found(Release),
    Installing(Release),
    /// The new version was started and will ask this one to close.
    Started(Release),
}

enum Told {
    Looked(Result<Option<Release>, Error>),
    Installed(Result<Pending, String>),
}

/// Does the slow parts away from the drawing thread.
pub struct Updates {
    pub state: State,
    /// The person has not opened the page about it yet.
    pub unseen: bool,
    dir: PathBuf,
    looked: Option<Instant>,
    send: Sender<Told>,
    told: Receiver<Told>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// `main` takes it when the window has closed.
    pending: Arc<Mutex<Option<Pending>>>,
}

pub const EVERY: Duration = Duration::from_secs(24 * 3600);

impl Updates {
    pub fn new(
        dir: PathBuf,
        pending: Arc<Mutex<Option<Pending>>>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (send, told) = mpsc::channel();
        Self {
            state: State::Said(String::new()),
            unseen: false,
            dir,
            looked: None,
            send,
            told,
            wake: Arc::new(wake),
            pending,
        }
    }

    pub fn is_due(&self) -> bool {
        matches!(self.state, State::Said(_)) && self.looked.is_none_or(|t| t.elapsed() >= EVERY)
    }

    pub fn look(&mut self) {
        self.looked = Some(Instant::now());
        self.state = State::Looking;
        self.work(|| Told::Looked(look()));
    }

    pub fn install(&mut self) {
        if let State::Found(release) = &self.state {
            let (release, dir) = (release.clone(), self.dir.clone());
            self.state = State::Installing(release.clone());
            self.work(move || Told::Installed(install(&release, &dir)));
        }
    }

    fn work(&self, job: impl FnOnce() -> Told + Send + 'static) {
        let (send, wake) = (self.send.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let _ = send.send(job());
            wake();
        });
    }

    /// Takes in what the threads found. `true` means to call it again soon.
    pub fn follow(&mut self) -> bool {
        while let Ok(told) = self.told.try_recv() {
            self.state = match (told, &self.state) {
                (Told::Looked(Ok(Some(release))), _) => {
                    self.unseen = true;
                    State::Found(release)
                }
                (Told::Looked(Ok(None)), _) => State::Said("You have the newest version.".into()),
                (Told::Looked(Err(e)), _) => State::Said(format!("Could not look: {e}.")),
                (Told::Installed(Ok(pending)), State::Installing(release)) => {
                    let release = release.clone();
                    *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(pending);
                    State::Started(release)
                }
                (Told::Installed(Ok(_)), _) => continue,
                (Told::Installed(Err(e)), _) => State::Said(format!("Not updated: {e}.")),
            };
        }
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.as_mut().is_some_and(Pending::failed) {
            *pending = None;
            self.state =
                State::Said("The new version did not start, so you still have this one.".into());
        }
        pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_the_version_of_the_release() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    #[cfg(unix)]
    fn the_old_version_comes_back_when_the_new_one_fails() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("Tokhog.exe");
        fs::write(&program, "old").unwrap();
        let mut pending = put(&program, b"#!/bin/sh\nexit 1\n", "0.3.0", dir.path()).unwrap();
        pending.child.wait().unwrap();
        assert!(pending.failed());
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");

        let new = format!(
            "#!/bin/sh\nprintf 0.3.0 > {}\n",
            works_file(dir.path()).display()
        );
        let mut pending = put(&program, new.as_bytes(), "0.3.0", dir.path()).unwrap();
        pending.child.wait().unwrap();
        assert!(!pending.failed());
        assert_eq!(fs::read_to_string(&program).unwrap(), new);
    }
}
