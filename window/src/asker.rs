//! Asks tools for the limits of their plan. This goes online, so it is done only
//! for the tools that the person turned on.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokhog_ask::Error;
use tokhog_core::{Answer, Env, Tool};

const EVERY: Duration = Duration::from_secs(300);
/// Limits hardly move while nothing is used, and each question starts a program.
const UNUSED: Duration = Duration::from_secs(1800);

enum Ask {
    Tools,
    Used,
}

/// The tools to ask, and how many times they were chosen anew.
type Wanted = Arc<Mutex<(usize, Vec<Tool>)>>;

pub struct Asker {
    ask: Sender<Ask>,
    wanted: Wanted,
    /// How the last question to a tool went.
    pub results: Receiver<(Tool, Result<(), Error>)>,
}

impl Asker {
    /// `tell` gets the answers, and `wake` is called after each result.
    pub fn start(
        env: Env,
        tools: Vec<Tool>,
        tell: impl Fn(Vec<Answer>) + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (ask, asked) = mpsc::channel();
        let (done, results) = mpsc::channel();
        let wanted: Wanted = Arc::new(Mutex::new((0, tools)));
        let shared = wanted.clone();
        std::thread::spawn(move || {
            loop {
                let (turn, tools) = shared
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                for &tool in &tools {
                    let answer = match tool {
                        Tool::Claude => tokhog_ask::claude(&env),
                        Tool::Codex => tokhog_ask::codex(&env),
                        Tool::OpenCode => tokhog_ask::opencode_go(),
                        _ => continue,
                    };
                    // An answer takes a while. Nobody may want it any more, and no
                    // other choice can come between this look and telling it.
                    let now = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    if now.0 != turn {
                        break;
                    }
                    if done.send((tool, answer.map(&tell))).is_err() {
                        return;
                    }
                    drop(now);
                    wake();
                }
                if next(&asked).is_err() {
                    return;
                }
            }
        });
        Self {
            ask,
            wanted,
            results,
        }
    }

    /// Asks these at once, and then every few minutes. No answer to an older question
    /// is told after this returns.
    pub fn set_tools(&self, tools: Vec<Tool>) {
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        *wanted = (wanted.0 + 1, tools);
        drop(wanted);
        let _ = self.ask.send(Ask::Tools);
    }

    /// Tells that new use was found, which moves the limits.
    pub fn used(&self) {
        let _ = self.ask.send(Ask::Used);
    }
}

/// Waits until it is time to ask again, or other tools are chosen. An error
/// means that the window closed.
fn next(asked: &Receiver<Ask>) -> Result<(), ()> {
    let begin = Instant::now();
    let mut wait = UNUSED;
    loop {
        match asked.recv_timeout(wait.saturating_sub(begin.elapsed())) {
            Ok(Ask::Tools) => return Ok(()),
            Ok(Ask::Used) => wait = EVERY,
            Err(RecvTimeoutError::Timeout) => return Ok(()),
            Err(RecvTimeoutError::Disconnected) => return Err(()),
        }
    }
}
