//! Showing progress, and windows that belong to this program alone.

use std::io::{IsTerminal, Write};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokhog_core::{Monitor, Status};

/// Whether the console closes with this program, as after a double-click.
#[cfg(windows)]
pub fn is_own_window() -> bool {
    let mut ids = [0u32; 2];
    // SAFETY: the buffer is as long as the call is told.
    let programs = unsafe {
        windows_sys::Win32::System::Console::GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32)
    };
    programs == 1 && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

#[cfg(not(windows))]
pub fn is_own_window() -> bool {
    false
}

pub fn wait_for_enter() {
    print!("\nPress Enter to close this window.");
    let _ = std::io::stdout().flush();
    let _ = std::io::stdin().read_line(&mut String::new());
}

/// One line on the terminal that says what is going on.
pub struct Bar(Option<(Sender<Arc<Monitor>>, JoinHandle<()>)>);

impl Bar {
    /// Starts at once. Without a terminal there is nobody to show it to, unless
    /// `logged` asks for a line every few seconds.
    pub fn show(logged: bool) -> Self {
        let terminal = std::io::stderr().is_terminal();
        if !terminal && !logged {
            return Self(None);
        }
        let mut line = Line { terminal, width: 0 };
        line.print("Looking for logs on this computer...");
        let (send, receive) = channel::<Arc<Monitor>>();
        let thread = std::thread::spawn(move || {
            let started = Instant::now();
            let mut explained = false;
            let every = Duration::from_millis(if terminal { 200 } else { 5000 });
            let mut progress: Option<Arc<Monitor>> = None;
            loop {
                match receive.recv_timeout(every) {
                    Ok(p) => progress = Some(p),
                    Err(RecvTimeoutError::Timeout) => {
                        if !explained && started.elapsed() > Duration::from_secs(3) {
                            explained = true;
                            line.clear();
                            eprintln!(
                                "The first run reads all logs, which can take minutes. Later runs read only \
                                 what is new.\nYou can stop with Ctrl+C. The next run goes on from the last save."
                            );
                        }
                        if let Some(p) = &progress {
                            line.print(&describe(&p.status(), started.elapsed()));
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return line.clear(),
                }
            }
        });
        Self(Some((send, thread)))
    }

    pub fn follow(&self, progress: Arc<Monitor>) {
        if let Some((send, _)) = &self.0 {
            let _ = send.send(progress);
        }
    }

    pub fn clear(self) {
        if let Some((send, thread)) = self.0 {
            drop(send);
            let _ = thread.join();
        }
    }
}

struct Line {
    terminal: bool,
    /// Of what is on the line now.
    width: usize,
}

impl Line {
    fn print(&mut self, text: &str) {
        if !self.terminal {
            eprintln!("{text}");
            return;
        }
        let room = terminal_size::terminal_size_of(std::io::stderr()).map_or(80, |(w, _)| usize::from(w.0));
        // A full line would make the cursor jump to the next one.
        let text: String = text.chars().take(room.saturating_sub(1)).collect();
        let width = text.chars().count();
        eprint!("\r{text}{}", " ".repeat(self.width.min(room.saturating_sub(1)).saturating_sub(width)));
        self.width = width;
    }

    fn clear(&mut self) {
        if self.terminal {
            self.print("");
            eprint!("\r");
        }
    }
}

fn describe(s: &Status, so_far: Duration) -> String {
    let seconds = so_far.as_secs();
    if let Some(tool) = s.listing {
        return format!("{seconds} s  Looking for logs of {}...", tool.title());
    }
    if s.files_done == s.files {
        return format!("{seconds} s  Adding up...");
    }
    let mb = |bytes: u64| bytes / 1_000_000;
    let mut text = format!(
        "{seconds} s  {} of {} files, {} of {} MB",
        s.files_done,
        s.files,
        mb(s.bytes_done),
        mb(s.bytes)
    );
    if let Some((tool, path, time)) = &s.reading {
        text += &format!("  {}", tool.title());
        // Whoever waits wants to know what for.
        if time.as_secs() >= 5 {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            text += &format!(", {} s on {}", time.as_secs(), crate::output::shown(&name, 300));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokhog_core::Tool;

    #[test]
    fn says_what_takes_long() {
        let mut s = Status { files: 9, files_done: 2, bytes: 5_000_000, bytes_done: 1_000_000, ..Status::default() };
        s.reading = Some((Tool::Codex, "a/big.jsonl".into(), Duration::from_secs(7)));
        assert_eq!(
            describe(&s, Duration::from_secs(8)),
            "8 s  2 of 9 files, 1 of 5 MB  Codex, 7 s on big.jsonl"
        );
        s.listing = Some(Tool::Claude);
        assert_eq!(describe(&s, Duration::ZERO), "0 s  Looking for logs of Claude Code...");
    }
}
