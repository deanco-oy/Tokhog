//! Qwen Code: `~/.qwen/projects/<project>/{chats,subagents}/**/*.jsonl`.

use std::path::PathBuf;

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number, time_ms};

pub(super) const WORDS: &[&str] = &["\"usageMetadata\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let base = env
        .path("QWEN_RUNTIME_DIR")
        .or_else(|| env.path("QWEN_HOME"))
        .unwrap_or_else(|| env.home.join(".qwen"));
    vec![base.join("projects")]
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    uuid: Option<String>,
    session_id: Option<String>,
    timestamp: Option<String>,
    model: Option<String>,
    usage_metadata: Option<Usage>,
    forked_from: Option<Fork>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fork {
    message_uuid: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "count")]
    prompt_token_count: u64,
    #[serde(deserialize_with = "number")]
    candidates_token_count: Option<f64>,
    #[serde(deserialize_with = "count")]
    cached_content_token_count: u64,
    #[serde(deserialize_with = "count")]
    thoughts_token_count: u64,
    #[serde(deserialize_with = "count")]
    total_token_count: u64,
}

pub(super) fn line(text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let (Some("assistant"), Some(u)) = (line.kind.as_deref(), line.usage_metadata) else {
        return Some(());
    };
    let ts = time_ms(line.timestamp.as_deref()?)?;
    let answered = u.total_token_count.saturating_sub(u.prompt_token_count);
    // Some providers count thinking inside the answer and some beside it. The
    // total tells which: only what it leaves over can be extra thinking.
    let output = match u.candidates_token_count {
        Some(n) => {
            let n = n.max(0.0) as u64;
            n + u.thoughts_token_count.min(answered.saturating_sub(n))
        }
        None => answered,
    };
    let cache_read = u.cached_content_token_count.min(u.prompt_token_count);
    // A branch copies messages and names the original.
    let id = line.forked_from.and_then(|f| f.message_uuid).or(line.uuid)?;
    let session = line.session_id.as_deref().unwrap_or("unknown");
    let event = Event {
        ts,
        id: hash(&[b"qwen", id.as_bytes()]),
        model: out.intern(line.model.as_deref().unwrap_or("unknown")),
        session: out.intern(session),
        tokens: Tokens {
            input: u.prompt_token_count - cache_read,
            output,
            reasoning: u.thoughts_token_count.min(output),
            cache_read,
            ..Tokens::default()
        },
        requests: 1,
        ..Event::default()
    };
    out.push_or_grow(event);
    Some(())
}
