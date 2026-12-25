//! Finding and running the person's own tools without getting in their way.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crate::Error;

/// The program on the search path. On Windows that can be a `.cmd` file, which
/// Rust starts safely through the command interpreter.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| endings.iter().map(move |e| dir.join(format!("{name}{e}"))))
        .find(|p| p.is_file())
}

/// All files called `name` at most `depth` folders below `dir`, the newest first.
pub fn below(dir: &Path, name: &str, depth: usize) -> Vec<PathBuf> {
    fn walk(dir: &Path, name: &str, depth: usize, found: &mut Vec<PathBuf>) {
        for item in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_dir() && depth > 0 {
                walk(&item.path(), name, depth - 1, found);
            } else if !kind.is_dir() && item.file_name() == name {
                found.push(item.path());
            }
        }
    }
    let mut found = vec![];
    walk(dir, name, depth, &mut found);
    found.sort_by_cached_key(|p| std::cmp::Reverse(fs::metadata(p).and_then(|m| m.modified()).ok()));
    found
}

/// A running program that is stopped when this is dropped.
pub struct Running {
    child: Child,
    lines: Receiver<String>,
    until: Instant,
}

/// Always the same one, because the tools remember every folder they were started in.
/// It must be the person's own: whoever can write there can give the tools settings.
fn place() -> PathBuf {
    // On Windows and Macs everybody has a folder of their own for temporary files.
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let given = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        if let Some(cache) = given.or_else(|| std::env::home_dir().map(|h| h.join(".cache"))) {
            return cache.join("tokhog/ask");
        }
    }
    std::env::temp_dir().join("tokhog-ask")
}

/// Starts `program` without a window, in an empty place, so that no project's
/// settings apply. `foreign` are beginnings of variables to leave out: they are
/// there if this program was itself started by the tool.
pub fn start(program: &Path, args: &[&str], foreign: &[&str], limit: Duration) -> Result<Running, Error> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let place = place();
    fs::create_dir_all(&place)?;
    command.current_dir(place);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|n| foreign.iter().any(|f| n.starts_with(f))) {
            command.env_remove(name);
        }
    }
    #[cfg(windows)]
    {
        const NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let mut out = child.stdout.take().expect("piped");
    let (send, lines) = channel();
    // A thread of its own, because reading cannot be given a time limit.
    std::thread::spawn(move || {
        let (mut text, mut part) = (vec![], [0; 16 << 10]);
        while let Ok(n @ 1..) = out.read(&mut part) {
            text.extend(&part[..n]);
            while let Some(end) = text.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = text.drain(..=end).collect();
                if send.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                    return;
                }
            }
        }
        let _ = send.send(String::from_utf8_lossy(&text).into_owned());
    });
    Ok(Running { child, lines, until: Instant::now() + limit })
}

impl Running {
    pub fn say(&mut self, line: &str) -> Result<(), Error> {
        let input = self.child.stdin.as_mut().expect("piped");
        Ok(writeln!(input, "{line}").and_then(|()| input.flush())?)
    }

    pub fn end_of_input(&mut self) {
        self.child.stdin = None;
    }

    /// The next line; `None` once the program is done.
    pub fn line(&mut self) -> Result<Option<String>, Error> {
        use std::sync::mpsc::RecvTimeoutError::*;
        match self.lines.recv_timeout(self.until.saturating_duration_since(Instant::now())) {
            Ok(line) => Ok(Some(line)),
            Err(Disconnected) => Ok(None),
            Err(Timeout) => Err(Error::TooSlow),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // Closing its input lets a program started through a `.cmd` file end
        // too, which stopping the command interpreter alone would not.
        self.child.stdin = None;
        for _ in 0..20 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
