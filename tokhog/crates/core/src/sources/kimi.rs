//! Kimi: `wire.jsonl` files of Kimi CLI (`~/.kimi`), Kimi Code (`~/.kimi-code`)
//! and the copy of Kimi Code inside the desktop app, Kimi Work.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Env;
use crate::event::{Event, FileData, Tokens, hash, hash_numbers};
use crate::num::{count, number};

pub(super) const WORDS: &[&str] = &["\"token_usage\"", "\"usage.record\"", "\"llm.request\""];

/// Kimi CLI writes no model name. This is the plan it signs in to.
const CLI_MODEL: &str = "kimi-for-coding";

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let work = "kimi-desktop/daimon-share/daimon/runtime/kimi-code/home";
    let roaming = env.path("APPDATA").unwrap_or_else(|| env.home.join("AppData/Roaming"));
    [
        env.path("KIMI_SHARE_DIR").unwrap_or_else(|| env.home.join(".kimi")),
        env.path("KIMI_CODE_HOME").unwrap_or_else(|| env.home.join(".kimi-code")),
        roaming.join(work),
        env.home.join("Library/Application Support").join(work),
    ]
    .map(|p| p.join("sessions"))
    .to_vec()
}

/// Kimi Code notes usage under a name from the settings. Requests before it
/// tell which model that name stands for.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    models: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "number")]
    timestamp: Option<f64>,
    #[serde(default, deserialize_with = "number")]
    time: Option<f64>,
    message: Option<Message>,
    model: Option<String>,
    model_alias: Option<String>,
    usage: Option<Code>,
    usage_scope: Option<String>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(rename = "type")]
    kind: Option<String>,
    payload: Option<Payload>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Payload {
    message_id: Option<String>,
    token_usage: Option<Cli>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cli {
    #[serde(deserialize_with = "count")]
    input_other: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
    #[serde(deserialize_with = "count")]
    input_cache_read: u64,
    #[serde(deserialize_with = "count")]
    input_cache_creation: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Code {
    #[serde(deserialize_with = "count")]
    input_other: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
    #[serde(deserialize_with = "count")]
    input_cache_read: u64,
    #[serde(deserialize_with = "count")]
    input_cache_creation: u64,
}

fn folder(path: &Path, up: usize) -> &str {
    path.ancestors()
        .nth(up)
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    if let Some(m) = line.message {
        if m.kind.as_deref() != Some("StatusUpdate") {
            return Some(());
        }
        let p = m.payload.unwrap_or_default();
        let Some(u) = p.token_usage else { return Some(()) };
        // Sub-agents have a folder of their own below the session's.
        let session = if folder(path, 2) == "subagents" { folder(path, 3) } else { folder(path, 1) };
        let ts = (line.timestamp? * 1000.0) as i64;
        // A forked session begins with its parent's lines.
        let counts = [ts as u64, u.input_other, u.output, u.input_cache_read, u.input_cache_creation];
        let id = match p.message_id.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => hash(&[b"kimi", id.as_bytes()]),
            None => hash_numbers("kimi cli", &counts),
        };
        let event = Event {
            ts,
            id,
            model: out.intern(CLI_MODEL),
            session: out.intern(session),
            tokens: Tokens {
                input: u.input_other,
                output: u.output,
                cache_read: u.input_cache_read,
                cache_write: u.input_cache_creation,
                ..Tokens::default()
            },
            requests: 1,
            ..Event::default()
        };
        out.push_or_grow(event);
        return Some(());
    }
    match line.kind.as_deref() {
        Some("llm.request") => {
            if let (Some(alias), Some(model)) = (line.model_alias, line.model) {
                s.models.insert(alias, model);
            }
        }
        // Records of the whole session repeat what its turns add up to.
        Some("usage.record") if line.usage_scope.as_deref() == Some("turn") => {
            let u = line.usage?;
            let ts = line.time? as i64;
            let alias = line.model.unwrap_or_default();
            let model = s.models.get(&alias).cloned().unwrap_or(alias);
            let counts = [ts as u64, u.input_other, u.output, u.input_cache_read, u.input_cache_creation];
            let event = Event {
                ts,
                id: hash_numbers("kimi code", &counts),
                model: out.intern(if model.is_empty() { "unknown" } else { &model }),
                session: out.intern(folder(path, 3)),
                tokens: Tokens {
                    input: u.input_other,
                    output: u.output,
                    cache_read: u.input_cache_read,
                    cache_write: u.input_cache_creation,
                    ..Tokens::default()
                },
                requests: 1,
                ..Event::default()
            };
            out.push(event);
        }
        _ => {}
    }
    Some(())
}
