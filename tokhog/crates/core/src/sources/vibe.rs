//! Mistral Vibe: `~/.vibe/logs/session/<session>/meta.json`, or since version
//! 2.25 `unified/<session>/` with a journal beside it. Only the running total
//! of a session can be relied on, so it counts in full on the day it began.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::time_ms;

/// What Vibe uses until another model is chosen.
const DEFAULT_MODEL: &str = "mistral-medium-latest";

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let base = env.path("VIBE_HOME").unwrap_or_else(|| env.home.join(".vibe"));
    vec![base.join("logs/session")]
}

/// The files that hold the counts when `meta.json` has none.
pub(crate) fn beside(meta: &Path) -> Vec<PathBuf> {
    let Some(folder) = meta.parent() else { return vec![] };
    let mut list: Vec<PathBuf> = fs::read_dir(folder.join("journal"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    list.sort();
    list.extend(projection(folder));
    list
}

/// None of them is nearly as large as this, and all of one is held in memory.
fn small(path: &Path) -> Option<Vec<u8>> {
    let is_small = fs::metadata(path).is_ok_and(|m| m.len() <= 256 << 20);
    is_small.then(|| fs::read(path).ok())?
}

fn projection(folder: &Path) -> Option<PathBuf> {
    let current: Value = serde_json::from_slice(&small(&folder.join("CURRENT"))?).ok()?;
    let name = current["generation"].as_str()?;
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()))
        .then(|| folder.join("generations").join(name).join("projection-state.json"))
}

/// Prompt including cached, output, and cached tokens.
#[derive(Clone, Copy, Default)]
struct Sum {
    prompt: u64,
    output: u64,
    cached: u64,
}

fn sum(v: &Value, [prompt, output, cached]: [&str; 3]) -> Sum {
    let n = |name: &str| v[name].as_u64().unwrap_or(0).min(crate::num::MOST);
    Sum { prompt: n(prompt), output: n(output), cached: n(cached) }
}

fn from_journal(meta: &Path) -> Sum {
    const RUNNING: [&str; 3] = ["inputTokens", "outputTokens", "cachedInputTokens"];
    const CALL: [&str; 3] = ["input_tokens", "output_tokens", "cached_input_tokens"];
    let folder = meta.parent().unwrap_or(meta);
    let mut running = projection(folder)
        .and_then(|p| serde_json::from_slice::<Value>(&small(&p)?).ok())
        .map(|v| sum(&v["snapshot"]["session"]["tokenUsage"], RUNNING))
        .unwrap_or_default();
    let mut calls = Sum::default();
    for file in beside(meta).iter().filter(|p| p.extension().is_some_and(|e| e == "jsonl")) {
        let text = small(file).unwrap_or_default();
        // The last line may still be half written.
        for v in text.split(|&b| b == b'\n').filter_map(|l| serde_json::from_slice::<Value>(l).ok()) {
            let result = &v["payload"]["result"];
            if v["type"] == "action_result" && result["type"] == "completion_succeeded" {
                let one = sum(&result["result"]["usage"], CALL);
                calls.prompt += one.prompt;
                calls.output += one.output;
                calls.cached += one.cached;
            }
            for change in v["payload"]["delta"].as_array().into_iter().flatten() {
                let usage = &change["state"]["session"]["tokenUsage"];
                if usage.is_object() {
                    running = sum(usage, RUNNING);
                }
            }
        }
    }
    // Old journal files are thrown away and the running total lags behind the
    // newest calls, so each can be the more complete one.
    Sum {
        prompt: running.prompt.max(calls.prompt),
        output: running.output.max(calls.output),
        cached: running.cached.max(calls.cached),
    }
}

pub(super) fn whole(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let meta: Value = serde_json::from_slice(text).ok()?;
    let stats = &meta["stats"];
    let total = if stats.is_object() {
        sum(stats, ["session_prompt_tokens", "session_completion_tokens", "session_cached_tokens"])
    } else {
        from_journal(path)
    };
    if total.prompt + total.output == 0 {
        return Some(());
    }
    let folder = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str());
    let session = meta["session_id"].as_str().or(folder).unwrap_or("unknown");
    let model = [&meta["config"]["active_model"], &meta["active_model"], &meta["model"]]
        .into_iter()
        .find_map(|m| m.as_str().filter(|m| !m.is_empty()))
        .unwrap_or(DEFAULT_MODEL);
    let ts = ["start_time", "end_time"].iter().find_map(|k| match &meta[*k] {
        Value::String(s) => local_time(s),
        Value::Number(n) => n.as_f64().map(|s| (s * 1000.0) as i64),
        _ => None,
    })?;
    let cache_read = total.cached.min(total.prompt);
    let event = Event {
        ts,
        id: hash(&[b"vibe", session.as_bytes()]),
        model: out.intern(model),
        session: out.intern(session),
        tokens: Tokens {
            input: total.prompt - cache_read,
            output: total.output,
            cache_read,
            ..Tokens::default()
        },
        requests: 1,
        many: true,
        recorded_cost: stats["session_cost"].as_f64().filter(|&c| c > 0.0),
        ..Event::default()
    };
    out.push(event);
    Some(())
}

/// Older versions write the time without a zone.
fn local_time(s: &str) -> Option<i64> {
    time_ms(s).or_else(|| {
        let when: jiff::civil::DateTime = s.parse().ok()?;
        Some(when.to_zoned(jiff::tz::TimeZone::system()).ok()?.timestamp().as_millisecond())
    })
}
