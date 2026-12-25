//! Cline: the editor extension keeps `tasks/<task>/ui_messages.json` in the
//! editor's storage, the command line tool keeps
//! `~/.cline/data/sessions/<session>/<session>.messages.json`.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{Env, read_small};
use crate::event::{Event, FileData, Tokens, hash_numbers};
use crate::num::{count, number, time_ms};

const EDITORS: [&str; 5] = ["Code", "Code - Insiders", "Cursor", "Windsurf", "VSCodium"];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let bases = [
        env.path("APPDATA").unwrap_or_else(|| env.home.join("AppData/Roaming")),
        env.home.join("Library/Application Support"),
        env.path("XDG_CONFIG_HOME").unwrap_or_else(|| env.home.join(".config")),
    ];
    let mut out: Vec<PathBuf> = bases
        .iter()
        .flat_map(|base| {
            EDITORS.map(|editor| {
                base.join(editor)
                    .join("User/globalStorage/saoudrizwan.claude-dev/tasks")
            })
        })
        .collect();
    out.push(env.home.join(".cline/data/tasks"));
    out.push(env.home.join(".cline/data/sessions"));
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    #[serde(default, deserialize_with = "number")]
    ts: Option<f64>,
    timestamp: Option<String>,
    say: Option<String>,
    text: Option<String>,
    model_info: Option<ModelInfo>,
    metrics: Option<Metrics>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelInfo {
    model_id: Option<String>,
    id: Option<String>,
}

/// The extension's names. Input leaves out cached tokens.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Request {
    #[serde(deserialize_with = "count")]
    tokens_in: u64,
    #[serde(deserialize_with = "count")]
    tokens_out: u64,
    #[serde(deserialize_with = "count")]
    cache_reads: u64,
    #[serde(deserialize_with = "count")]
    cache_writes: u64,
    #[serde(deserialize_with = "number")]
    cost: Option<f64>,
}

/// The command line tool's names. Input includes cached tokens.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Metrics {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_read_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_write_tokens: u64,
    #[serde(deserialize_with = "number")]
    cost: Option<f64>,
}

#[derive(Deserialize)]
struct Wrapped<'a> {
    #[serde(borrow)]
    messages: &'a RawValue,
    origin: Option<Origin>,
}

#[derive(Deserialize)]
struct Origin {
    mode: Option<String>,
}

/// Until when the messages of a session taken over from another tool came from there.
/// They are counted there. The time is in the file about the session, beside this one.
fn imported_until(path: &Path) -> i64 {
    #[derive(Deserialize)]
    struct About {
        metadata: Metadata,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Metadata {
        imported_from: From,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct From {
        imported_at: String,
    }
    let read = || {
        let name = path.file_name()?.to_str()?.strip_suffix(".messages.json")?;
        let text = read_small(&path.with_file_name(format!("{name}.json")), 1 << 20)?;
        let about: About = serde_json::from_slice(&text).ok()?;
        time_ms(&about.metadata.imported_from.imported_at)
    };
    read().unwrap_or(i64::MAX)
}

pub(super) fn whole(path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let mut after = i64::MIN;
    let list: Vec<&RawValue> = match serde_json::from_slice(text) {
        Ok(list) => list,
        Err(_) => {
            let all: Wrapped = serde_json::from_slice(text).ok()?;
            if all.origin.and_then(|o| o.mode).as_deref() == Some("import") {
                after = imported_until(path);
            }
            serde_json::from_str(all.messages.get()).ok()?
        }
    };
    let session = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("unknown");
    for raw in list {
        // Messages carry many shapes; only those with usage have to fit.
        if let Ok(m) = serde_json::from_str::<Message>(raw.get()) {
            add(session, m, after, out);
        }
    }
    Some(())
}

fn add(session: &str, m: Message, after: i64, out: &mut FileData) -> Option<()> {
    let ts = match m.ts {
        Some(ts) => ts as i64,
        None => time_ms(m.timestamp.as_deref()?)?,
    };
    if ts <= after {
        return None;
    }
    // Cline adds up these three for its own total. The last two are sums: what the
    // subagents used, and the requests of messages that are no longer in the file.
    let is_sum = matches!(m.say.as_deref(), Some("deleted_api_reqs" | "subagent_usage"));
    let (tokens, cost) = if is_sum || m.say.as_deref() == Some("api_req_started") {
        let r: Request = serde_json::from_str(m.text.as_deref()?).ok()?;
        let tokens = Tokens {
            input: r.tokens_in,
            output: r.tokens_out,
            cache_read: r.cache_reads,
            cache_write: r.cache_writes,
            ..Tokens::default()
        };
        (tokens, r.cost)
    } else {
        let u = m.metrics?;
        let cached = u.cache_read_tokens.saturating_add(u.cache_write_tokens);
        let tokens = Tokens {
            input: u.input_tokens.saturating_sub(cached),
            output: u.output_tokens,
            cache_read: u.cache_read_tokens,
            cache_write: u.cache_write_tokens,
            ..Tokens::default()
        };
        (tokens, u.cost)
    };
    let model = m.model_info.and_then(|i| i.model_id.or(i.id));
    let event = Event {
        ts,
        // A restored copy of a conversation keeps its times and counts.
        id: hash_numbers(
            "cline",
            &[ts as u64, tokens.input, tokens.output, tokens.cache_read, tokens.cache_write],
        ),
        model: out.intern(model.as_deref().unwrap_or("unknown")),
        session: out.intern(session),
        tokens,
        requests: 1,
        many: is_sum,
        recorded_cost: cost,
        ..Event::default()
    };
    out.push(event);
    Some(())
}
