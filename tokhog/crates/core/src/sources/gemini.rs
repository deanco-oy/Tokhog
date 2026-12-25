//! Gemini CLI: `~/.gemini/tmp/<project>/chats/`, one `.jsonl` (older: `.json`)
//! per session. A message is written again when its token counts arrive.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, time_ms};

pub(super) const WORDS: &[&str] = &["\"tokens\"", "\"sessionId\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let home = env.path("GEMINI_CLI_HOME").unwrap_or_else(|| env.home.clone());
    vec![home.join(".gemini/tmp")]
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    session: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record<'a> {
    session_id: Option<String>,
    #[serde(borrow)]
    messages: Option<&'a RawValue>,
    #[serde(borrow, rename = "$set")]
    set: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    timestamp: Option<String>,
    model: Option<String>,
    tokens: Option<Counts>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Counts {
    #[serde(deserialize_with = "count")]
    input: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
    #[serde(deserialize_with = "count")]
    cached: u64,
    #[serde(deserialize_with = "count")]
    thoughts: u64,
    #[serde(deserialize_with = "count")]
    tool: u64,
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let record: Record = serde_json::from_slice(text).ok()?;
    if let Some(id) = record.session_id {
        s.session = id;
    }
    if s.session.is_empty() {
        s.session = stem(path);
    }
    let set = record.set.and_then(|v| serde_json::from_str::<Record>(v.get()).ok());
    let list = record.messages.or(set.and_then(|v| v.messages));
    if let Some(list) = list {
        for m in serde_json::from_str::<Vec<Message>>(list.get()).ok()? {
            add(&s.session, m, out);
        }
    } else if record.set.is_none() {
        add(&s.session, serde_json::from_slice(text).ok()?, out);
    }
    Some(())
}

pub(super) fn whole(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    line(&mut State::default(), path, text, out)
}

fn stem(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown").to_owned()
}

fn add(session: &str, m: Message, out: &mut FileData) {
    let (Some(t), Some(ts)) = (m.tokens, m.timestamp.as_deref().and_then(time_ms)) else {
        return;
    };
    // `input` counts cached tokens. Tool prompts and thoughts are extra.
    let cache_read = t.cached.min(t.input);
    let id = match m.id.as_deref() {
        Some(id) => hash(&[b"gemini", id.as_bytes()]),
        None => hash(&[b"gemini line", session.as_bytes(), &ts.to_le_bytes()]),
    };
    let event = Event {
        ts,
        id,
        model: out.intern(m.model.as_deref().unwrap_or("unknown")),
        session: out.intern(session),
        tokens: Tokens {
            input: t.input - cache_read + t.tool,
            output: t.output + t.thoughts,
            reasoning: t.thoughts,
            cache_read,
            ..Tokens::default()
        },
        requests: 1,
        ..Event::default()
    };
    out.push_or_grow(event);
}
