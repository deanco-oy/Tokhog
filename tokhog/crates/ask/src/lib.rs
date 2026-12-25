//! Plan limits that are not in any log, asked for in each tool's documented way:
//!
//! - [`claude`] and [`codex`] start the person's own Claude Code or Codex, which
//!   ask their makers with the sign-in they have. No model is used, and this
//!   program never sees the sign-in.
//! - [`opencode_go`] asks OpenCode's usage address with a key that the person
//!   stored for this.
//!
//! Each call goes online and can take several seconds, so call them away from
//! the drawing thread and only for tools that the person turned on.

use std::fmt;
use std::io;

mod claude;
mod codex;
mod opencode;
mod program;

pub use claude::{claude, claude_sign_in};
pub use codex::codex;
pub use opencode::{KEY_VARIABLE, forget_key, opencode_go, store_key};

#[derive(Debug)]
pub enum Error {
    NotInstalled,
    /// The tool has no sign-in of its own. For Claude Code, the one of the
    /// desktop app does not count; see [`claude_sign_in`].
    SignedOut,
    /// It answered, but the account has no plan with limits.
    NoPlan,
    /// No OpenCode key was stored.
    NoKey,
    /// OpenCode does not know the key.
    WrongKey,
    TooSlow,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Error::NotInstalled => "the program was not found on this computer",
            Error::SignedOut => "the program is not signed in",
            Error::NoPlan => "this account has no plan with limits",
            Error::NoKey => "no OpenCode key is stored",
            Error::WrongKey => "OpenCode does not accept the key",
            Error::TooSlow => "there was no answer in time",
            Error::Other(e) => e,
        })
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Other(e.to_string())
    }
}

/// `2026-12-24T18:00:00Z` as Unix time in milliseconds.
fn time(text: Option<&str>) -> Option<i64> {
    text?.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond())
}
