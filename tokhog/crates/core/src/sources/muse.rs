//! Muse Code: `~/.local/share/muse/sessions/<year>/<month>/<day>/<session>/session.jsonl`
//! on every system, with sub-agents in folders of their own below.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash_numbers};
use crate::num::{count, number};

pub(super) const WORDS: &[&str] = &["\"model_completed\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let base = env
        .path("XDG_DATA_HOME")
        .unwrap_or_else(|| env.home.join(".local/share"));
    vec![base.join("muse/sessions")]
}

#[derive(Deserialize)]
struct Line {
    #[serde(default, deserialize_with = "number")]
    recorded_at: Option<f64>,
    stream: Option<Stream>,
    payload: Payload,
}

#[derive(Deserialize)]
struct Stream {
    id: Option<String>,
}

#[derive(Deserialize)]
struct Payload {
    event: Option<Completed>,
}

#[derive(Deserialize)]
struct Completed {
    kind: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

/// Input includes cached tokens, output includes reasoning.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cached_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_read_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_write_tokens: u64,
    #[serde(deserialize_with = "count")]
    reasoning_tokens: u64,
}

pub(super) fn line(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let Some(e) = line.payload.event.filter(|e| e.kind.as_deref() == Some("model_completed")) else {
        return Some(());
    };
    let Some(u) = e.usage else { return Some(()) };
    let micros = line.recorded_at?;
    let ts = (micros / 1000.0) as i64;
    let cache_read = u.cache_read_tokens.max(u.cached_tokens).min(u.input_tokens);
    let cache_write = u.cache_write_tokens.min(u.input_tokens - cache_read);
    let folder = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str());
    let session = line.stream.and_then(|s| s.id);
    let event = Event {
        ts,
        id: hash_numbers("muse", &[micros as u64, u.input_tokens, u.output_tokens, cache_read]),
        model: out.intern(e.model.as_deref().unwrap_or("unknown")),
        session: out.intern(session.as_deref().or(folder).unwrap_or("unknown")),
        tokens: Tokens {
            input: u.input_tokens - cache_read - cache_write,
            output: u.output_tokens,
            reasoning: u.reasoning_tokens.min(u.output_tokens),
            cache_read,
            cache_write,
            cache_write_1h: 0,
        },
        requests: 1,
        ..Event::default()
    };
    out.push(event);
    Some(())
}
