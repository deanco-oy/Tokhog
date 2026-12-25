//! What a scan is doing right now, for another thread to show.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::sources::Tool;

#[derive(Default)]
pub struct Monitor {
    bytes_done: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    status: Status,
    reading: Vec<(Tool, PathBuf, Instant)>,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    /// The tool whose folders are being listed; `None` once all are.
    pub listing: Option<Tool>,
    /// Files that are new or have changed, once listing is over.
    pub files: usize,
    pub files_done: usize,
    pub bytes: u64,
    pub bytes_done: u64,
    /// The file that has been read for the longest time.
    pub reading: Option<(Tool, PathBuf, Duration)>,
}

impl Monitor {
    pub fn status(&self) -> Status {
        let state = self.lock();
        let mut status = state.status.clone();
        status.bytes_done = self.bytes_done.load(Relaxed).min(status.bytes);
        status.reading = state
            .reading
            .iter()
            .min_by_key(|r| r.2)
            .map(|(tool, path, since)| (*tool, path.clone(), since.elapsed()));
        status
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn listing(&self, tool: Tool) {
        self.lock().status.listing = Some(tool);
    }

    pub(crate) fn start(&self, files: usize, bytes: u64) {
        self.bytes_done.store(0, Relaxed);
        self.lock().status = Status { files, bytes, ..Status::default() };
    }

    /// `left` is how many bytes of the file are still to be read.
    pub(crate) fn file<'a>(&'a self, tool: Tool, path: &'a Path, left: u64) -> OneFile<'a> {
        self.lock().reading.push((tool, path.to_owned(), Instant::now()));
        OneFile { all: self, path, left: AtomicU64::new(left) }
    }
}

/// One file while it is being read.
pub(crate) struct OneFile<'a> {
    all: &'a Monitor,
    path: &'a Path,
    left: AtomicU64,
}

impl OneFile<'_> {
    pub fn count<R>(&self, src: R) -> Counted<'_, R> {
        Counted { file: self, src }
    }

    pub fn add(&self, bytes: u64) {
        let bytes = bytes.min(self.left.load(Relaxed));
        self.left.fetch_sub(bytes, Relaxed);
        self.all.bytes_done.fetch_add(bytes, Relaxed);
    }

    /// Returns how much is left for another time.
    pub fn end(self, finished: bool) -> u64 {
        let left = self.left.load(Relaxed);
        if finished {
            self.add(left);
            self.all.lock().status.files_done += 1;
            return 0;
        }
        left
    }
}

impl Drop for OneFile<'_> {
    fn drop(&mut self) {
        let mut state = self.all.lock();
        if let Some(i) = state.reading.iter().position(|r| r.1 == self.path) {
            state.reading.swap_remove(i);
        }
    }
}

pub(crate) struct Counted<'a, R> {
    file: &'a OneFile<'a>,
    src: R,
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.src.read(buf)?;
        self.file.add(n as u64);
        Ok(n)
    }
}
