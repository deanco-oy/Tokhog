//! Grok Build's command line tool: `~/.grok/sessions/<folder>/<session>/updates.jsonl`.
//! Every finished turn has a line with the usage of all its requests by model.
//! The desktop app keeps no counts on disk.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number};

pub(super) const WORDS: &[&str] = &["\"turn_completed\""];
const USD_PER_TICK: f64 = 1e-10;

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    vec![env.path("GROK_HOME").unwrap_or_else(|| env.home.join(".grok")).join("sessions")]
}

#[derive(Deserialize)]
struct Line {
    /// Seconds.
    #[serde(default, deserialize_with = "number")]
    timestamp: Option<f64>,
    params: Params,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Params {
    session_id: Option<String>,
    update: Update,
    #[serde(rename = "_meta", default)]
    meta: Meta,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Meta {
    event_id: Option<String>,
    prompt_id: Option<String>,
    #[serde(deserialize_with = "number")]
    agent_timestamp_ms: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    session_update: Option<String>,
    #[serde(alias = "prompt_id")]
    prompt_id: Option<String>,
    usage: Option<Turn>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Turn {
    #[serde(default)]
    model_usage: BTreeMap<String, Usage>,
    #[serde(flatten)]
    all: Usage,
}

/// Input includes both kinds of cached tokens, output includes reasoning.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cached_read_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_creation_tokens: u64,
    #[serde(deserialize_with = "count")]
    reasoning_tokens: u64,
    #[serde(deserialize_with = "count")]
    model_calls: u64,
    #[serde(deserialize_with = "number")]
    cost_usd_ticks: Option<f64>,
}

pub(super) fn line(text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let p = line.params;
    if p.update.session_update.as_deref() != Some("turn_completed") {
        return Some(());
    }
    let Some(turn) = p.update.usage else { return Some(()) };
    let ts = match p.meta.agent_timestamp_ms {
        Some(ms) => ms as i64,
        None => (line.timestamp? * 1000.0) as i64,
    };
    let session = p.session_id.as_deref().unwrap_or("unknown");
    let turn_id = match (p.update.prompt_id.or(p.meta.prompt_id), p.meta.event_id) {
        (Some(id), _) | (None, Some(id)) => id,
        _ => ts.to_string(),
    };
    let mut models = turn.model_usage;
    if models.is_empty() {
        models.insert("unknown".to_owned(), turn.all);
    }
    for (model, u) in models {
        let cache_read = u.cached_read_tokens.min(u.input_tokens);
        let cache_write = u.cache_creation_tokens.min(u.input_tokens - cache_read);
        let event = Event {
            ts,
            id: hash(&[b"grok", session.as_bytes(), turn_id.as_bytes(), model.as_bytes()]),
            model: out.intern(&model),
            session: out.intern(session),
            tokens: Tokens {
                input: u.input_tokens - cache_read - cache_write,
                output: u.output_tokens,
                reasoning: u.reasoning_tokens.min(u.output_tokens),
                cache_read,
                cache_write,
                cache_write_1h: 0,
            },
            requests: u.model_calls.clamp(1, u64::from(u32::MAX)) as u32,
            recorded_cost: u.cost_usd_ticks.map(|t| t * USD_PER_TICK),
            ..Event::default()
        };
        out.push_or_grow(event);
    }
    Some(())
}
