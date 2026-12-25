//! OpenClaw: `~/.openclaw/agents/<agent>/agent/openclaw-agent.sqlite`, and one
//! `sessions/<session>.jsonl` per session from versions before September 2026.
//! Both hold the same lines, and moving to the database keeps their ids. Sessions idle
//! for a month move on into packed files, `sessions/cold/<hash>.jsonl.zst`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::Row;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Env;
use super::sqlite::{column_or_null, has_column, open};
use crate::event::{Event, FileData, Tokens, hash};
use crate::num::{count, number, time_ms};

pub(super) const WORDS: &[&str] = &[
    "\"usage\"",
    "\"model_change\"",
    "\"model-snapshot\"",
    // The same inside the texts of a packed file, and its first line.
    "\"usage\\\"",
    "\"model_change\\\"",
    "\"model-snapshot\\\"",
    "\"header\"",
];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    env.paths("OPENCLAW_STATE_DIR")
        .unwrap_or_else(|| {
            [".openclaw", ".clawdbot", ".moltbot", ".moldbot"].map(|d| env.home.join(d)).to_vec()
        })
        .into_iter()
        .map(|p| p.join("agents"))
        .collect()
}

pub(super) fn is_log(name: &str) -> bool {
    // Reset and deleted sessions stay behind as `<id>.jsonl.reset.<time>`.
    name.ends_with(".jsonl") || name.contains(".jsonl.reset.") || name.contains(".jsonl.deleted.")
}

pub(super) fn is_packed(path: &Path, name: &str) -> bool {
    name.ends_with(".jsonl.zst") && path.parent().and_then(Path::file_name).is_some_and(|dir| dir == "cold")
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    /// The model in use, by session. In a packed file, the one without a name is not a
    /// model but the session that the file holds.
    models: HashMap<String, String>,
    newest: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<String>,
    timestamp: Option<Value>,
    model_id: Option<String>,
    custom_type: Option<String>,
    data: Option<Value>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    role: Option<String>,
    model: Option<String>,
    timestamp: Option<Value>,
    usage: Option<Usage>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "count")]
    input: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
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

fn any_time(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::String(s) => time_ms(s),
        Value::Number(n) => n.as_f64().map(|n| n as i64).filter(|&n| n > 0),
        _ => None,
    }
}

/// One line of a packed file.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Packed {
    session_id: Option<String>,
    row: Option<PackedRow>,
}

#[derive(Deserialize)]
struct PackedRow {
    event_json: Option<String>,
    #[serde(default, deserialize_with = "number")]
    created_at: Option<f64>,
}

pub(super) fn line(s: &mut State, path: &Path, text: &[u8], out: &mut FileData) -> Option<()> {
    let name = path.file_name()?.to_str()?;
    if is_packed(path, name) {
        let line: Packed = serde_json::from_slice(text).ok()?;
        if let Some(session) = line.session_id {
            s.models.insert(String::new(), session);
        }
        let Some((text, created)) = line.row.and_then(|r| Some((r.event_json?, r.created_at))) else {
            return Some(());
        };
        let session = s.models.get("").cloned()?;
        return add(s, &session, text.as_bytes(), created.map(|at| at as i64), out);
    }
    let session = name.split(".jsonl").next().unwrap_or(name);
    add(s, session, text, None, out)
}

fn add(s: &mut State, session: &str, text: &[u8], stored: Option<i64>, out: &mut FileData) -> Option<()> {
    let line: Line = serde_json::from_slice(text).ok()?;
    let named = line.model_id.or_else(|| Some(line.data.as_ref()?.get("modelId")?.as_str()?.to_owned()));
    if let Some(model) = named {
        s.models.insert(session.to_owned(), model);
    }
    let message = match line.kind.as_deref() {
        Some("message") => line.message.filter(|m| m.role.as_deref() == Some("assistant")),
        // Each time it asked a model to sum up a long session.
        Some("custom") if line.custom_type.as_deref() == Some("openclaw.compaction-attempt") => {
            Message::deserialize(line.data?).ok()
        }
        _ => None,
    };
    let Some(m) = message else { return Some(()) };
    let Some(u) = m.usage else { return Some(()) };
    let ts = any_time(line.timestamp.as_ref())
        .or_else(|| any_time(m.timestamp.as_ref()))
        .or(stored)?;
    let id = match &line.id {
        Some(id) => hash(&[b"openclaw", session.as_bytes(), id.as_bytes()]),
        None => hash(&[b"openclaw", session.as_bytes(), &ts.to_le_bytes()]),
    };
    let model = m.model.as_deref().or(s.models.get(session).map(String::as_str)).unwrap_or("unknown");
    let event = Event {
        ts,
        id,
        model: out.intern(model),
        session: out.intern(session),
        tokens: Tokens {
            input: u.input,
            output: u.output,
            cache_read: u.cache_read,
            cache_write: u.cache_write,
            cache_write_1h: u.cache_write_1h.min(u.cache_write),
            ..Tokens::default()
        },
        requests: 1,
        recorded_cost: u.cost.and_then(|c| c.total),
        ..Event::default()
    };
    out.push_or_grow(event);
    Some(())
}

pub(super) fn database(path: &Path, s: &mut State, out: &mut FileData) -> rusqlite::Result<()> {
    let db = open(path)?;
    if !has_column(&db, "transcript_events", "session_id")? {
        return Ok(());
    }
    let packed = column_or_null(&db, "transcript_events", "event_zstd")?;
    let sql = format!(
        "SELECT session_id, event_json, {packed}, created_at FROM transcript_events
         WHERE created_at >= ?1 ORDER BY session_id, seq"
    );
    let mut query = db.prepare(&sql)?;
    let mut rows = query.query([s.newest])?;
    let one = |r: &Row| -> rusqlite::Result<(String, i64, Option<Vec<u8>>)> {
        let text = match r.get::<_, Option<String>>(1)? {
            Some(text) => Some(text.into_bytes()),
            None => r.get::<_, Option<Vec<u8>>>(2)?.and_then(|z| unpack(&z)),
        };
        Ok((r.get(0)?, r.get::<_, f64>(3)? as i64, text))
    };
    // Some rows are met again at every look, so this is not added up.
    let mut bad = 0;
    while let Some(r) = rows.next()? {
        let Ok((session, created, text)) = one(r) else {
            bad += 1;
            continue;
        };
        s.newest = s.newest.max(created);
        // Lines without usage come in many shapes and need not fit.
        if let Some(text) = text
            && WORDS.iter().any(|w| memchr::memmem::find(&text, w.as_bytes()).is_some())
            && add(s, &session, &text, Some(created), out).is_none()
        {
            bad += 1;
        }
    }
    out.bad_lines = out.bad_lines.max(bad);
    Ok(())
}

/// A few packed bytes can stand for any amount of text.
const MOST_TEXT: u64 = 64 << 20;

fn unpack(z: &[u8]) -> Option<Vec<u8>> {
    let mut text = vec![];
    ruzstd::decoding::StreamingDecoder::new(z).ok()?.take(MOST_TEXT).read_to_end(&mut text).ok()?;
    Some(text)
}
