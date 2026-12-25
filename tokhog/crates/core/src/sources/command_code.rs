//! Command Code: `~/.commandcode/projects/<project>/<session>.jsonl`.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number, time_ms};

pub(super) const WORDS: &[&str] = &["\"usage\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    vec![env.home.join(".commandcode/projects")]
}

/// Files with a second dot, such as `<session>.prompts.jsonl`, are not sessions.
pub(super) fn is_log(name: &str) -> bool {
    name.strip_suffix(".jsonl").is_some_and(|stem| !stem.contains('.'))
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    timestamp: Option<String>,
    model: Option<String>,
    message: Option<Message>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Message {
    meta: Option<Meta>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    message_id: Option<String>,
}

/// Input includes cached tokens.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_read_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_write_tokens: u64,
    /// Part of `cache_write_tokens`.
    #[serde(rename = "cacheWriteTokens1h", deserialize_with = "count")]
    cache_write_tokens_1h: u64,
    #[serde(deserialize_with = "number")]
    cost_usd: Option<f64>,
}

pub(super) fn line(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let (Some("message"), Some(u)) = (line.kind.as_deref(), line.usage) else {
        return Some(());
    };
    let stamp = line.timestamp?;
    // A forked session repeats its parent's messages with the same ids.
    let id = match line.message.and_then(|m| m.meta).and_then(|m| m.message_id) {
        Some(id) => hash(&[b"command code", id.as_bytes()]),
        None => hash(&[b"command code", line.id.as_deref()?.as_bytes(), stamp.as_bytes()]),
    };
    let cache_read = u.cache_read_tokens.min(u.input_tokens);
    let cache_write = u.cache_write_tokens.min(u.input_tokens - cache_read);
    let event = Event {
        ts: time_ms(&stamp)?,
        id,
        model: out.intern(line.model.as_deref().unwrap_or("unknown")),
        session: out.intern(path.file_stem().and_then(|n| n.to_str()).unwrap_or("unknown")),
        tokens: Tokens {
            input: u.input_tokens - cache_read - cache_write,
            output: u.output_tokens,
            cache_read,
            cache_write,
            cache_write_1h: u.cache_write_tokens_1h.min(cache_write),
            ..Tokens::default()
        },
        requests: 1,
        recorded_cost: u.cost_usd,
        ..Event::default()
    };
    out.push_or_grow(event);
    Some(())
}
