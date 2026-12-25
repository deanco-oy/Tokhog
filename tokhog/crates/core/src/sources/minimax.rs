//! MiniMax Code and the MiniMax desktop app:
//! `~/.minimax/v2/sessions/<year>/<month>/<day>/<session>/messages.jsonl`, and
//! `snapshots/*.jsonl` with what was there before the history was shortened.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number};

pub(super) const WORDS: &[&str] = &["\"usage\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    vec![env.home.join(".minimax/v2/sessions")]
}

#[derive(Deserialize)]
struct Line {
    message_id: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    role: Option<String>,
    model: Option<String>,
    #[serde(default, deserialize_with = "number")]
    timestamp: Option<f64>,
    usage: Option<Usage>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "count")]
    input: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
    #[serde(deserialize_with = "count")]
    cache_read: u64,
    #[serde(deserialize_with = "count")]
    cache_write: u64,
}

pub(super) fn line(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let Some(m) = line.message.filter(|m| m.role.as_deref() == Some("assistant")) else {
        return Some(());
    };
    let Some(u) = m.usage else { return Some(()) };
    let folder = path.parent()?;
    let folder = if folder.ends_with("snapshots") { folder.parent()? } else { folder };
    let session = folder.file_name()?.to_str()?;
    let id = line.message_id?;
    let event = Event {
        ts: m.timestamp? as i64,
        // Snapshots repeat messages, with the same id within a session.
        id: hash(&[b"minimax", session.as_bytes(), id.as_bytes()]),
        model: out.intern(m.model.as_deref().unwrap_or("unknown")),
        session: out.intern(session),
        tokens: Tokens {
            input: u.input,
            output: u.output,
            cache_read: u.cache_read,
            cache_write: u.cache_write,
            ..Tokens::default()
        },
        requests: 1,
        ..Event::default()
    };
    out.push_or_grow(event);
    Some(())
}
