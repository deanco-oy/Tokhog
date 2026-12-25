//! Pi: `~/.pi/agent/sessions/<folder>/<time>_<session>.jsonl`. A fork begins with
//! copies of its parent's lines, which keep their ids and times.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number, time_ms};

pub(super) const WORDS: &[&str] = &["\"usage\"", "\"type\":\"session\"", "\"type\":\"model_change\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    // A folder set for the sessions leaves older ones where they were.
    let agent = env.home_path("PI_CODING_AGENT_DIR").unwrap_or_else(|| env.home.join(".pi/agent"));
    [Some(agent.join("sessions")), env.home_path("PI_CODING_AGENT_SESSION_DIR")].into_iter().flatten().collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    session: String,
    /// The one that answered last. Summaries do not name theirs.
    model: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    timestamp: Option<String>,
    cwd: Option<String>,
    model: Option<String>,
    model_id: Option<String>,
    usage: Option<Usage>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Message {
    role: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

/// `input` leaves out both kinds of cached tokens, `output` includes thinking.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "count")]
    input: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
    #[serde(deserialize_with = "count")]
    reasoning: u64,
    #[serde(deserialize_with = "count")]
    cache_read: u64,
    #[serde(deserialize_with = "count")]
    cache_write: u64,
    /// Part of `cache_write`.
    #[serde(rename = "cacheWrite1h", deserialize_with = "count")]
    cache_write_1h: u64,
    cost: Option<Cost>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cost {
    #[serde(deserialize_with = "number")]
    total: Option<f64>,
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    if s.session.is_empty() {
        s.session = path.file_stem().and_then(|n| n.to_str()).unwrap_or("unknown").to_owned();
    }
    let (model, usage) = match line.kind.as_deref() {
        Some("session") => {
            if let Some(id) = line.id {
                s.session = id;
            }
            if let Some(folder) = line.cwd.filter(|f| !f.is_empty()) {
                out.works_in(&s.session, &folder);
            }
            return Some(());
        }
        Some("model_change") => {
            s.model = line.model_id.unwrap_or_default();
            return Some(());
        }
        Some("message") => {
            let m: Message = serde_json::from_str(line.message?.get()).ok()?;
            if m.role.as_deref() == Some("assistant") {
                if let Some(model) = &m.model {
                    s.model.clone_from(model);
                }
                (m.model, m.usage)
            } else {
                // The result of a tool that asked some model by itself, without saying
                // which.
                (Some("unknown".to_owned()), m.usage)
            }
        }
        // Also summaries and whatever extensions note.
        _ => (line.model, line.usage),
    };
    let Some(u) = usage else { return Some(()) };
    let time = line.timestamp?;
    let model = model.unwrap_or_else(|| s.model.clone());
    let event = Event {
        ts: time_ms(&time)?,
        id: hash(&[b"pi", line.id.as_deref().unwrap_or_default().as_bytes(), time.as_bytes()]),
        model: out.intern(if model.is_empty() { "unknown" } else { &model }),
        session: out.intern(&s.session),
        tokens: Tokens {
            input: u.input,
            output: u.output,
            reasoning: u.reasoning.min(u.output),
            cache_read: u.cache_read,
            cache_write: u.cache_write,
            cache_write_1h: u.cache_write_1h.min(u.cache_write),
        },
        requests: 1,
        recorded_cost: u.cost.and_then(|c| c.total),
        ..Event::default()
    };
    out.push(event);
    Some(())
}
