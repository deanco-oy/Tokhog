//! GitHub Copilot CLI: `~/.copilot/session-state/<session>/events.jsonl`.
//!
//! Current versions write a `session.usage_record` per model call. Older ones
//! only write totals per model when the session is closed, and those go on
//! growing when the session is resumed. Totals written after the first record
//! repeat what the records said, so they are skipped.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, maybe_count, number, time_ms};

pub(super) const WORDS: &[&str] = &["\"session.usage_record\"", "\"session.shutdown\""];

/// Copilot notes its charge in billionths of an AI credit, worth $0.01 each.
const USD_PER_NANO_CREDIT: f64 = 1e-11;

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let base = env.path("COPILOT_HOME").unwrap_or_else(|| env.home.join(".copilot"));
    vec![base.join("session-state")]
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    has_records: bool,
    totals: BTreeMap<String, Usage>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    timestamp: Option<String>,
    #[serde(default)]
    data: Data,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Data {
    usage: Option<Record>,
    model_metrics: BTreeMap<String, Metric>,
    usage_accounting_watermarks: Option<BTreeMap<String, f64>>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Record {
    model: Option<String>,
    accounting: Option<Accounting>,
    copilot_usage: Option<Credits>,
    #[serde(flatten)]
    usage: Usage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Accounting {
    source_session_id: Option<String>,
    #[serde(default, deserialize_with = "maybe_count")]
    sequence: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Credits {
    #[serde(deserialize_with = "number")]
    total_nano_aiu: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Metric {
    usage: Usage,
    requests: Requests,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Requests {
    #[serde(deserialize_with = "count")]
    count: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    #[serde(deserialize_with = "count")]
    reasoning_tokens: u64,
    /// Filled in from beside the token counts.
    #[serde(deserialize_with = "count")]
    calls: u64,
}

impl Usage {
    /// `inputTokens` counts both kinds of cached tokens too.
    fn tokens(&self) -> Tokens {
        let cache_read = self.cache_read_tokens.min(self.input_tokens);
        let cache_write = self.cache_write_tokens.min(self.input_tokens - cache_read);
        Tokens {
            input: self.input_tokens - cache_read - cache_write,
            output: self.output_tokens,
            reasoning: self.reasoning_tokens.min(self.output_tokens),
            cache_read,
            cache_write,
            cache_write_1h: 0,
        }
    }

    fn since(&self, before: &Usage) -> Usage {
        if self.input_tokens < before.input_tokens || self.output_tokens < before.output_tokens {
            return *self; // Counting started over.
        }
        Usage {
            input_tokens: self.input_tokens - before.input_tokens,
            output_tokens: self.output_tokens - before.output_tokens,
            cache_read_tokens: self.cache_read_tokens.saturating_sub(before.cache_read_tokens),
            cache_write_tokens: self.cache_write_tokens.saturating_sub(before.cache_write_tokens),
            reasoning_tokens: self.reasoning_tokens.saturating_sub(before.reasoning_tokens),
            calls: self.calls.saturating_sub(before.calls),
        }
    }
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let session = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    match line.kind.as_str() {
        "session.usage_record" => {
            let record = line.data.usage?;
            s.has_records = true;
            let ts = time_ms(line.timestamp.as_deref()?)?;
            let (source, sequence) = record
                .accounting
                .map_or((None, None), |a| (a.source_session_id, a.sequence));
            // The same call can be noted in the files of several sessions.
            let id = match (&source, sequence, &line.id) {
                (Some(s), Some(n), _) => hash(&[b"copilot call", s.as_bytes(), &n.to_le_bytes()]),
                (_, _, Some(id)) => hash(&[b"copilot line", session.as_bytes(), id.as_bytes()]),
                _ => hash(&[b"copilot time", session.as_bytes(), &ts.to_le_bytes()]),
            };
            let event = Event {
                ts,
                id,
                model: out.intern(record.model.as_deref().unwrap_or("unknown")),
                session: out.intern(source.as_deref().unwrap_or(session)),
                tokens: record.usage.tokens(),
                requests: 1,
                recorded_cost: record
                    .copilot_usage
                    .and_then(|c| c.total_nano_aiu)
                    .map(|n| n * USD_PER_NANO_CREDIT),
                ..Event::default()
            };
            out.push(event);
        }
        "session.shutdown" => {
            let marks = line.data.usage_accounting_watermarks.unwrap_or_default();
            if s.has_records || marks.values().any(|&n| n > 0.0) {
                s.has_records = true;
                return Some(());
            }
            let ts = time_ms(line.timestamp.as_deref()?)?;
            for (model, metric) in line.data.model_metrics {
                let now = Usage { calls: metric.requests.count, ..metric.usage };
                let before = s.totals.insert(model.clone(), now).unwrap_or_default();
                let new = now.since(&before);
                let event = Event {
                    ts,
                    id: hash(&[b"copilot total", session.as_bytes(), model.as_bytes(), &ts.to_le_bytes()]),
                    model: out.intern(&model),
                    session: out.intern(session),
                    tokens: new.tokens(),
                    requests: new.calls.clamp(1, u64::from(u32::MAX)) as u32,
                    ..Event::default()
                };
                out.push(event);
            }
        }
        _ => {}
    }
    Some(())
}
