//! Codex: `~/.codex/sessions/**/rollout-*.jsonl`, also `archived_sessions`,
//! also compressed as `.jsonl.zst`.
//!
//! Since mid 2026 each response has a `token_usage_record` with its response id.
//! Before that, and next to it, `token_count` events report the usage of the
//! last request together with a running total. A `token_count` that repeats the
//! record just before it is not a new request.
//!
//! A forked thread starts with a copy of its parent's lines. Copied records keep
//! the parent's ids. Copied `token_count` events do not, so they are marked here
//! and compared with the parent's file once all files are read.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::Env;
use crate::event::{Event, FileData, Reading, Speed, Tokens, hash, hash_numbers};
use crate::num::{count, maybe_count, time_ms};

pub(super) const WORDS: &[&str] = &[
    "\"token_count\"",
    "\"token_usage_record\"",
    "\"turn_context\"",
    "\"session_meta\"",
    "\"thread_settings_applied\"",
    "\"raw_response_completed\"",
];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    env.paths("CODEX_HOME")
        .unwrap_or_else(|| vec![env.home.join(".codex")])
        .into_iter()
        .flat_map(|p| [p.join("sessions"), p.join("archived_sessions")])
        .collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    pub thread: String,
    pub parent: Option<String>,
    model: String,
    speed: Speed,
    last_total: Option<Usage>,
    /// Records that no `token_count` has repeated yet.
    waiting: Vec<Waiting>,
    /// A fork has begun its own work, so what follows cannot be a copy.
    own_work: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Waiting {
    usage: Usage,
    thread_total: Usage,
    event: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Usage {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    cached_input_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_write_input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    reasoning_output_tokens: u64,
}

impl Usage {
    fn numbers(&self) -> [u64; 5] {
        [
            self.input_tokens,
            self.cached_input_tokens,
            self.cache_write_input_tokens,
            self.output_tokens,
            self.reasoning_output_tokens,
        ]
    }

    /// `input_tokens` counts cached tokens too, and output counts reasoning.
    fn tokens(&self) -> Tokens {
        let cache_read = self.cached_input_tokens.min(self.input_tokens);
        let cache_write = self.cache_write_input_tokens.min(self.input_tokens - cache_read);
        Tokens {
            input: self.input_tokens - cache_read - cache_write,
            output: self.output_tokens,
            reasoning: self.reasoning_output_tokens.min(self.output_tokens),
            cache_read,
            cache_write,
            cache_write_1h: 0,
        }
    }

    fn since(&self, before: &Usage) -> Usage {
        if self.input_tokens < before.input_tokens || self.output_tokens < before.output_tokens {
            return *self; // The running total was reset.
        }
        Usage {
            input_tokens: self.input_tokens - before.input_tokens,
            cached_input_tokens: self.cached_input_tokens.saturating_sub(before.cached_input_tokens),
            cache_write_input_tokens: self
                .cache_write_input_tokens
                .saturating_sub(before.cache_write_input_tokens),
            output_tokens: self.output_tokens - before.output_tokens,
            reasoning_output_tokens: self
                .reasoning_output_tokens
                .saturating_sub(before.reasoning_output_tokens),
        }
    }
}

#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    #[serde(borrow)]
    payload: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Meta<'a> {
    #[serde(borrow)]
    id: Cow<'a, str>,
    #[serde(borrow)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow)]
    forked_from_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    parent_thread_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    source: Option<&'a RawValue>,
}

/// `source` is a plain word for most sessions, and this for a sub-agent.
#[derive(Deserialize)]
struct Source {
    subagent: Subagent,
}
#[derive(Deserialize)]
struct Subagent {
    thread_spawn: Spawn,
}
#[derive(Deserialize)]
struct Spawn {
    parent_thread_id: String,
}

#[derive(Deserialize)]
struct Context<'a> {
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct Record<'a> {
    #[serde(borrow)]
    thread_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    response_id: Cow<'a, str>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    usage: Usage,
    #[serde(default)]
    thread_token_usage: Usage,
}

#[derive(Deserialize)]
struct Msg<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    info: Option<Info>,
    #[serde(borrow)]
    rate_limits: Option<&'a RawValue>,
    #[serde(borrow)]
    thread_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    thread_settings: Option<&'a RawValue>,
    #[serde(borrow)]
    response_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    guardian: Option<Guardian<'a>>,
    token_usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Info {
    total_token_usage: Usage,
    last_token_usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Limits<'a> {
    #[serde(borrow)]
    limit_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    limit_name: Option<Cow<'a, str>>,
    #[serde(borrow)]
    plan_type: Option<Cow<'a, str>>,
    primary: Option<Window>,
    secondary: Option<Window>,
}

#[derive(Deserialize)]
struct Window {
    used_percent: f64,
    #[serde(default, deserialize_with = "maybe_count")]
    window_minutes: Option<u64>,
    #[serde(default, deserialize_with = "maybe_count")]
    resets_at: Option<u64>,
    /// Instead of `resets_at` in versions from 2025.
    #[serde(default, deserialize_with = "maybe_count")]
    resets_in_seconds: Option<u64>,
}

#[derive(Deserialize)]
struct Guardian<'a> {
    #[serde(borrow)]
    model: Cow<'a, str>,
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let Some(payload) = line.payload.map(RawValue::get) else {
        return Some(());
    };
    let ts = line.timestamp.as_deref().and_then(time_ms);
    match &*line.kind {
        "session_meta" => meta(s, serde_json::from_str(payload).ok()?, out),
        "turn_context" => {
            if let Some(model) = serde_json::from_str::<Context>(payload).ok()?.model {
                s.model = model.into_owned();
            }
        }
        "token_usage_record" => record(s, ts?, serde_json::from_str(payload).ok()?, path, out),
        "event_msg" => {
            let msg: Msg = serde_json::from_str(payload).ok()?;
            match &*msg.kind {
                "token_count" => {
                    // What a fork copied is its parent's old news.
                    if (s.parent.is_none() || s.own_work)
                        && let Some(limits) = msg.rate_limits.and_then(|l| serde_json::from_str(l.get()).ok())
                    {
                        read_limits(ts?, &limits, out);
                    }
                    if let Some(info) = msg.info {
                        token_count(s, ts?, &info, path, out);
                    }
                }
                "thread_settings_applied" => {
                    if s.is_own(msg.thread_id.as_deref()) {
                        s.own_work = true;
                    }
                    if let Some(settings) = msg.thread_settings {
                        set_speed(s, settings.get());
                    }
                }
                // Codex's own review of an action, noted in the reviewed thread.
                "raw_response_completed" => {
                    if let (Some(g), Some(id), Some(u)) = (msg.guardian, msg.response_id, msg.token_usage) {
                        let event = event(s, ts?, &g.model, None, &u, path, out);
                        out.push(Event { id: response(&id), ..event });
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
    Some(())
}

impl State {
    /// Enough to find the copies of a thread that is not read any further.
    pub fn of(thread: String, parent: Option<String>) -> Self {
        Self { thread, parent, ..Self::default() }
    }

    fn is_own(&self, thread: Option<&str>) -> bool {
        thread.is_some_and(|t| t == self.thread)
    }
}

fn response(id: &str) -> u64 {
    hash(&[b"codex response", id.as_bytes()])
}

fn read_limits(ts: i64, l: &Limits, out: &mut FileData) {
    // Before there were several, the one limit had no id.
    let limit = out.intern(l.limit_id.as_deref().unwrap_or("codex"));
    let name = l.limit_name.as_deref().map(|n| out.intern(n));
    let plan = l.plan_type.as_deref().map(|p| out.intern(p));
    for w in [&l.primary, &l.secondary].into_iter().flatten() {
        let resets_at = w.resets_at.map(|s| s as i64 * 1000).or(w.resets_in_seconds.map(|s| ts + s as i64 * 1000));
        if let (Some(minutes), Some(resets_at)) = (w.window_minutes.and_then(|m| m.try_into().ok()), resets_at) {
            let used = w.used_percent as f32;
            out.read_limit(Reading { first: ts, last: ts, limit, name, plan, minutes, used, resets_at });
        }
    }
}

fn meta(s: &mut State, m: Meta, out: &mut FileData) {
    // A fork copies its parent's first line as well. Only the first one counts.
    if !s.thread.is_empty() {
        return;
    }
    let spawned_by = || {
        let source: Source = serde_json::from_str(m.source?.get()).ok()?;
        Some(source.subagent.thread_spawn.parent_thread_id)
    };
    s.parent = m
        .forked_from_id
        .map(Cow::into_owned)
        .or_else(|| m.parent_thread_id.map(Cow::into_owned))
        .or_else(spawned_by);
    s.thread = m.id.into_owned();
    if let Some(folder) = m.cwd {
        out.works_in(&s.thread, &folder);
    }
}

fn set_speed(s: &mut State, settings: &str) {
    let Ok(all) = serde_json::from_str::<std::collections::HashMap<&str, &RawValue>>(settings) else {
        return;
    };
    // No tier at all means the setting did not change.
    if let Some(tier) = all.get("service_tier") {
        s.speed = match tier.get().trim_matches('"') {
            "priority" | "fast" => Speed::Fast,
            "ultrafast" => Speed::Ultrafast,
            "flex" => Speed::Flex,
            _ => Speed::Standard,
        };
    }
}

fn event(
    s: &State,
    ts: i64,
    model: &str,
    thread: Option<&str>,
    usage: &Usage,
    path: &Path,
    out: &mut FileData,
) -> Event {
    let file = || path.file_name().and_then(|n| n.to_str()).unwrap_or("unknown");
    let own = if s.thread.is_empty() { file() } else { &s.thread };
    Event {
        ts,
        model: out.intern(if model.is_empty() { "unknown" } else { model }),
        session: out.intern(thread.unwrap_or(own)),
        tokens: usage.tokens(),
        requests: 1,
        speed: s.speed,
        maybe_copy: s.parent.is_some() && !s.own_work,
        ..Event::default()
    }
}

fn record(s: &mut State, ts: i64, r: Record, path: &Path, out: &mut FileData) {
    if s.is_own(r.thread_id.as_deref()) {
        s.own_work = true;
    }
    let model = r.model.as_deref().unwrap_or(&s.model);
    let e = event(s, ts, model, r.thread_id.as_deref(), &r.usage, path, out);
    if e.tokens.total() == 0 {
        return;
    }
    out.push(Event { id: response(&r.response_id), ..e });
    if s.waiting.len() == 8 {
        s.waiting.remove(0);
    }
    s.waiting.push(Waiting {
        usage: r.usage,
        thread_total: r.thread_token_usage,
        event: out.events.len() as u32 - 1,
    });
}

fn token_count(s: &mut State, ts: i64, info: &Info, path: &Path, out: &mut FileData) {
    let total = info.total_token_usage;
    // Codex repeats the last count, for example to report new rate limits.
    if s.last_total == Some(total) {
        return;
    }
    let before = s.last_total.replace(total).unwrap_or_default();
    let last = info.last_token_usage.unwrap_or_else(|| total.since(&before));
    let numbers: Vec<u64> = total.numbers().into_iter().chain(last.numbers()).collect();
    let alt = hash_numbers("codex count", &numbers);

    let known = s
        .waiting
        .iter()
        .rposition(|w| w.usage == last || w.thread_total == total);
    if let Some(i) = known {
        out.events.change(s.waiting[i].event as usize, |e| e.alt = alt);
        s.waiting.drain(..=i);
        return;
    }
    let e = event(s, ts, &s.model, None, &last, path, out);
    let id = hash(&[b"codex count", out.strings[e.session as usize].as_bytes(), &alt.to_le_bytes()]);
    out.push(Event { id, alt, ..e });
}
