//! Qwen Code: `~/.qwen/projects/<project>/{chats,subagents}/**/*.jsonl`.

use std::path::PathBuf;

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number, time_ms};

pub(super) const WORDS: &[&str] = &["\"usageMetadata\"", "\"compress-", "\"permission_classifier\""];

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
    system_payload: Option<Payload>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    ui_event: Option<Note>,
}

/// What Qwen Code notes about a request beside the messages.
#[derive(Deserialize)]
struct Note {
    #[serde(rename = "event.name")]
    name: Option<String>,
    response_id: Option<String>,
    model: Option<String>,
    prompt_id: Option<String>,
    #[serde(default)]
    permission_classifier: bool,
    #[serde(flatten)]
    usage: NoteUsage,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct NoteUsage {
    #[serde(deserialize_with = "count")]
    input_token_count: u64,
    #[serde(deserialize_with = "number")]
    output_token_count: Option<f64>,
    #[serde(deserialize_with = "count")]
    cached_content_token_count: u64,
    #[serde(deserialize_with = "count")]
    thoughts_token_count: u64,
    #[serde(deserialize_with = "count")]
    total_token_count: u64,
}

impl Note {
    /// Nearly all requests have both a message and a note. Compression and the checks
    /// of permissions have only the note.
    fn is_alone(&self) -> bool {
        self.name.as_deref() == Some("qwen-code.api_response")
            && (self.permission_classifier || self.prompt_id.as_deref().is_some_and(|p| p.starts_with("compress-")))
    }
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
    // A branch copies messages and names the original.
    let original = line.forked_from.and_then(|f| f.message_uuid).or(line.uuid);
    let note = line.system_payload.and_then(|p| p.ui_event).filter(Note::is_alone);
    let (u, model, id) = match (line.kind.as_deref(), line.usage_metadata, note) {
        (Some("assistant"), Some(u), _) => (u, line.model, original?),
        (Some("system"), _, Some(note)) => {
            let n = note.usage;
            let u = Usage {
                prompt_token_count: n.input_token_count,
                candidates_token_count: n.output_token_count,
                cached_content_token_count: n.cached_content_token_count,
                thoughts_token_count: n.thoughts_token_count,
                total_token_count: n.total_token_count,
            };
            (u, note.model, note.response_id.filter(|id| !id.is_empty()).or(original)?)
        }
        _ => return Some(()),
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
    let session = line.session_id.as_deref().unwrap_or("unknown");
    let event = Event {
        ts,
        id: hash(&[b"qwen", id.as_bytes()]),
        model: out.intern(model.as_deref().unwrap_or("unknown")),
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
