//! DeepSeek Harness: `~/.dsh/sessions/<project>/<session>/session[.v<N>].jsonl[.zstd]`.
//!
//! A new version of the format gets a new file beside the old one, and a forked
//! session begins with its parent's lines. Both keep times and counts, so
//! those make up the identity of a request.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Env;
use crate::event::{Event, FileData, Tokens, hash_numbers};
use crate::num::{count, number};

pub(super) const WORDS: &[&str] = &[
    "\"request/header\"",
    "\"request/context\"",
    "\"assistant/message\"",
    "\"assistant/attempt\"",
    "\"compaction/summary\"",
];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    env.paths("DSH_HOME")
        .unwrap_or_else(|| vec![env.home.join(".dsh")])
        .into_iter()
        .map(|p| p.join("sessions"))
        .collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    model: Option<String>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, deserialize_with = "number")]
    time: Option<f64>,
    data: Option<Data>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Data {
    model: Option<String>,
    header: Option<Header>,
    usage: Option<Usage>,
    stream: Vec<Record>,
}

#[derive(Deserialize)]
struct Header {
    config: Option<Config>,
}

#[derive(Deserialize)]
struct Config {
    model: Option<String>,
}

#[derive(Deserialize)]
struct Record {
    chunk: Option<Chunk>,
}

#[derive(Deserialize)]
struct Chunk {
    usage: Option<Usage>,
}

/// The kinds do not overlap, except that output includes reasoning.
#[derive(Default, Deserialize)]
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
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let data = line.data.unwrap_or_default();
    let model = match line.kind.as_str() {
        "request/header" => {
            if let Some(model) = data.header.and_then(|h| h.config).and_then(|c| c.model) {
                s.model = Some(model);
            }
            return Some(());
        }
        "request/context" => {
            if data.model.is_some() {
                s.model = data.model;
            }
            return Some(());
        }
        "assistant/message" | "assistant/attempt" => s.model.clone(),
        "compaction/summary" => data.model,
        _ => return Some(()),
    };
    // A failed attempt has only the last count its stream gave.
    let streamed = || data.stream.into_iter().rev().find_map(|r| r.chunk?.usage);
    let Some(u) = data.usage.or_else(streamed) else {
        return Some(());
    };
    let ts = line.time? as i64;
    let session = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str());
    let event = Event {
        ts,
        id: hash_numbers(
            "deepseek",
            &[ts as u64, u.input_tokens, u.output_tokens, u.cache_read_tokens, u.cache_write_tokens],
        ),
        model: out.intern(model.as_deref().unwrap_or("unknown")),
        session: out.intern(session.unwrap_or("unknown")),
        tokens: Tokens {
            input: u.input_tokens,
            output: u.output_tokens,
            reasoning: u.reasoning_tokens.min(u.output_tokens),
            cache_read: u.cache_read_tokens,
            cache_write: u.cache_write_tokens,
            cache_write_1h: 0,
        },
        requests: 1,
        ..Event::default()
    };
    out.push(event);
    Some(())
}
