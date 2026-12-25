//! Claude Code: `~/.claude/projects/**/*.jsonl`.
//!
//! An answer is written as one line per content block, each repeating the usage
//! of the whole answer, so lines are joined by message id and request id.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::value::RawValue;

use super::Env;
use crate::event::{Event, FileData, Speed, Tokens, hash};
use crate::num::{count, maybe_count, time_ms};

pub(super) const WORDS: &[&str] = &["\"usage\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    env.paths("CLAUDE_CONFIG_DIR")
        .unwrap_or_else(|| vec![env.home.join(".claude"), env.home.join(".config/claude")])
        .into_iter()
        .map(|p| p.join("projects"))
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    #[serde(borrow)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow)]
    session_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    request_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    cwd: Option<Cow<'a, str>>,
    is_sidechain: Option<bool>,
    #[serde(borrow)]
    forked_from: Option<Fork<'a>>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
    /// Older versions wrap a sub-agent's line in a progress line.
    #[serde(borrow)]
    data: Option<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fork<'a> {
    #[serde(borrow)]
    session_id: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct Progress<'a> {
    #[serde(borrow)]
    message: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    #[serde(borrow)]
    usage: Option<Usage<'a>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage<'a> {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_read_input_tokens: u64,
    #[serde(deserialize_with = "maybe_count")]
    cache_creation_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
    output_tokens_details: Option<OutputDetails>,
    server_tool_use: Option<ServerTools>,
    #[serde(borrow)]
    speed: Option<Cow<'a, str>>,
    #[serde(borrow)]
    inference_geo: Option<Cow<'a, str>>,
    #[serde(borrow)]
    iterations: Option<&'a RawValue>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct CacheCreation {
    #[serde(deserialize_with = "count")]
    ephemeral_5m_input_tokens: u64,
    #[serde(deserialize_with = "count")]
    ephemeral_1h_input_tokens: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct OutputDetails {
    #[serde(deserialize_with = "count")]
    thinking_tokens: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ServerTools {
    #[serde(deserialize_with = "count")]
    web_search_requests: u64,
}

/// A second model that the main one asked for advice. The top-level usage
/// leaves it out.
#[derive(Deserialize)]
struct Iteration<'a> {
    #[serde(borrow, rename = "type")]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    #[serde(flatten)]
    usage: IterationUsage,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct IterationUsage {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_read_input_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_creation_input_tokens: u64,
    cache_creation: Option<CacheCreation>,
}

pub(super) fn line(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let outer: Line = serde_json::from_slice(text).ok()?;
    if add(path, &outer, None, out) {
        return Some(());
    }
    // Not a direct answer. A progress line holds a full line inside.
    if let Some(inner) = outer
        .data
        .and_then(|d| serde_json::from_str::<Progress>(d.get()).ok())
        .and_then(|p| p.message)
        .and_then(|m| serde_json::from_str::<Line>(m.get()).ok())
    {
        add(path, &inner, Some(&outer), out);
    }
    Some(())
}

fn add(path: &Path, line: &Line, outer: Option<&Line>, out: &mut FileData) -> bool {
    let Some(message) = line
        .message
        .and_then(|m| serde_json::from_str::<Message>(m.get()).ok())
    else {
        return false;
    };
    let Some(usage) = message.usage else { return false };
    let model = message.model.as_deref().unwrap_or("unknown");
    if model == "<synthetic>" {
        return true; // Made up by Claude Code itself, for example an error text.
    }
    let field = |get: fn(&Line) -> Option<String>| get(line).or_else(|| outer.and_then(get));
    let Some(ts) = field(|l| l.timestamp.as_deref().map(str::to_owned)).and_then(|t| time_ms(&t)) else {
        return true;
    };
    let session = field(|l| l.session_id.as_deref().map(str::to_owned))
        .or_else(|| Some(path.file_stem()?.to_str()?.to_owned()))
        .unwrap_or_default();
    // A forked session starts with copies that name the session they came from.
    if let Some(from) = line.forked_from.as_ref().and_then(|f| f.session_id.as_deref())
        && from != session
    {
        return true;
    }

    if let Some(folder) = field(|l| l.cwd.as_deref().map(str::to_owned)) {
        out.works_in(&session, &folder);
    }

    let split = usage.cache_creation.unwrap_or_default();
    let split_sum = split.ephemeral_5m_input_tokens + split.ephemeral_1h_input_tokens;
    let cache_write = usage.cache_creation_input_tokens.unwrap_or(split_sum);
    let tokens = Tokens {
        input: usage.input_tokens,
        output: usage.output_tokens,
        reasoning: usage
            .output_tokens_details
            .map_or(0, |d| d.thinking_tokens.min(usage.output_tokens)),
        cache_read: usage.cache_read_input_tokens,
        cache_write,
        cache_write_1h: split.ephemeral_1h_input_tokens.min(cache_write),
    };
    if tokens.total() == 0 {
        return true;
    }

    let message_id = message.id.as_deref().unwrap_or("");
    let request_id = line.request_id.as_deref().unwrap_or("");
    let id = match (message_id, request_id) {
        // Nothing to join on, so the line stands for itself.
        ("", "") => hash(&[b"claude line", session.as_bytes(), &ts.to_le_bytes(), model.as_bytes(), &tokens.output.to_le_bytes()]),
        (m, "") => hash(&[b"claude session", m.as_bytes(), session.as_bytes()]),
        (m, r) => hash(&[b"claude", m.as_bytes(), r.as_bytes()]),
    };
    let event = Event {
        ts,
        id,
        alt: hash(&[message_id.as_bytes(), session.as_bytes()]),
        model: out.intern(model),
        session: out.intern(&session),
        tokens,
        requests: 1,
        web_searches: usage.server_tool_use.map_or(0, |s| s.web_search_requests as u32),
        speed: if usage.speed.as_deref() == Some("fast") { Speed::Fast } else { Speed::Standard },
        us_only: usage.inference_geo.as_deref() == Some("us"),
        maybe_copy: line.is_sidechain.unwrap_or(false) && !message_id.is_empty(),
        ..Event::default()
    };

    let advice: Vec<Iteration> = usage
        .iterations
        .and_then(|i| serde_json::from_str(i.get()).ok())
        .unwrap_or_default();
    for (n, it) in advice.iter().enumerate() {
        if it.kind.as_deref() != Some("advisor_message") {
            continue;
        }
        let u = &it.usage;
        let one_hour = u.cache_creation.map_or(0, |c| c.ephemeral_1h_input_tokens);
        let advisor = out.intern(it.model.as_deref().unwrap_or("unknown"));
        out.push_or_grow(Event {
            id: hash(&[b"claude advisor", &id.to_le_bytes(), &n.to_le_bytes()]),
            model: advisor,
            tokens: Tokens {
                input: u.input_tokens,
                output: u.output_tokens,
                reasoning: 0,
                cache_read: u.cache_read_input_tokens,
                cache_write: u.cache_creation_input_tokens,
                cache_write_1h: one_hour.min(u.cache_creation_input_tokens),
            },
            web_searches: 0,
            speed: Speed::Standard,
            ..event.clone()
        });
    }
    out.push_or_grow(event);
    true
}
