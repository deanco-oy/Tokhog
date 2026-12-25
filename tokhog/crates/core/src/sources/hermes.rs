//! Hermes Agent: `state.db` in `~/.hermes`, or in `%LOCALAPPDATA%\hermes` on
//! Windows, and one more for each profile. It keeps running totals per session and
//! model, so those count in full on the day they began.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, Row};

use super::Env;
use super::sqlite::{column_or_null, has_column, open, whole};
use crate::event::{Event, FileData, Tokens, hash};

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    if let Some(home) = env.path("HERMES_HOME") {
        return vec![home];
    }
    let local = env.path("LOCALAPPDATA").unwrap_or_else(|| env.home.join("AppData/Local"));
    vec![env.home.join(".hermes"), local.join("hermes")]
}

pub(super) fn database(path: &Path, out: &mut FileData) -> rusqlite::Result<()> {
    let db = open(path)?;
    if !has_column(&db, "sessions", "id")? {
        return Ok(());
    }
    // Totals grow in place, so take them all anew.
    let mut all = FileData::default();
    let mut by_model = models(&db, &mut all)?;
    let column = |name| column_or_null(&db, "sessions", name);
    let sql = format!(
        "SELECT id, model, started_at, input_tokens, output_tokens, {}, {}, {}, {}, {}, {}, {} FROM sessions",
        column("cache_read_tokens")?,
        column("cache_write_tokens")?,
        column("reasoning_tokens")?,
        column("actual_cost_usd")?,
        column("estimated_cost_usd")?,
        column("api_call_count")?,
        column("cwd")?,
    );
    let mut query = db.prepare(&sql)?;
    let mut rows = query.query([])?;
    let mut there: HashSet<String> = HashSet::new();
    while let Some(r) = rows.next()? {
        // An odd value spoils only its own session.
        match session(r, &mut by_model, &mut all) {
            Ok(id) => drop(there.insert(id)),
            Err(_) => all.bad_lines += 1,
        }
    }
    // Deleting a session does not undo its use.
    let folders: HashMap<u32, u32> = out.folders.iter().copied().collect();
    for mut e in out.events.iter() {
        let session = &out.strings[e.session as usize];
        if !there.contains(session) {
            if let Some(&folder) = folders.get(&e.session) {
                all.works_in(session, &out.strings[folder as usize]);
            }
            e.session = all.intern(session);
            e.model = all.intern(&out.strings[e.model as usize]);
            all.push(e);
        }
    }
    *out = all;
    Ok(())
}

/// What one model did in a session.
struct Used {
    model: String,
    /// Which helper it was; empty for the conversation itself.
    task: String,
    id: u64,
    tokens: Tokens,
    requests: u32,
    cost: Option<f64>,
    first: Option<f64>,
}

/// Newer versions also keep the totals of each model by session, and only there those
/// of helpers, such as the one that writes the titles.
fn models(db: &Connection, out: &mut FileData) -> rusqlite::Result<HashMap<String, Vec<Used>>> {
    const TABLE: &str = "session_model_usage";
    let mut all: HashMap<String, Vec<Used>> = HashMap::new();
    if !has_column(db, TABLE, "session_id")? {
        return Ok(all);
    }
    let column = |name| column_or_null(db, TABLE, name);
    let sql = format!(
        "SELECT session_id, model, first_seen, input_tokens, output_tokens, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}
         FROM {TABLE}",
        column("cache_read_tokens")?,
        column("cache_write_tokens")?,
        column("reasoning_tokens")?,
        column("actual_cost_usd")?,
        column("estimated_cost_usd")?,
        column("api_call_count")?,
        column("task")?,
        column("billing_provider")?,
        column("billing_base_url")?,
        column("billing_mode")?,
    );
    let mut query = db.prepare(&sql)?;
    let mut rows = query.query([])?;
    let one = |r: &Row| -> rusqlite::Result<(String, Used)> {
        let session: String = r.get(0)?;
        let text = |i| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
        let (model, task) = (text(1)?, text(11)?);
        let (provider, url, mode) = (text(12)?, text(13)?, text(14)?);
        let id = hash(&[&b"hermes"[..], session.as_bytes(), model.as_bytes(), task.as_bytes(),
            provider.as_bytes(), url.as_bytes(), mode.as_bytes()]);
        let used = Used {
            id,
            tokens: tokens(r)?,
            requests: requests(r)?,
            cost: cost(r)?,
            first: r.get(2)?,
            model,
            task,
        };
        Ok((session, used))
    };
    while let Some(r) = rows.next()? {
        match one(r) {
            Ok((session, used)) => all.entry(session).or_default().push(used),
            Err(_) => out.bad_lines += 1,
        }
    }
    Ok(all)
}

// Both queries have these in the same places.

fn tokens(r: &Row) -> rusqlite::Result<Tokens> {
    let output = whole(r, 4)?;
    Ok(Tokens {
        input: whole(r, 3)?,
        output,
        reasoning: whole(r, 7)?.min(output),
        cache_read: whole(r, 5)?,
        cache_write: whole(r, 6)?,
        cache_write_1h: 0,
    })
}

fn cost(r: &Row) -> rusqlite::Result<Option<f64>> {
    let known = |c: &f64| *c > 0.0;
    Ok(r.get::<_, Option<f64>>(8)?.filter(known).or(r.get::<_, Option<f64>>(9)?.filter(known)))
}

/// Older versions did not count them.
fn requests(r: &Row) -> rusqlite::Result<u32> {
    Ok(whole(r, 10)?.min(u32::MAX.into()) as u32)
}

/// Returns the session's id.
fn session(r: &Row, by_model: &mut HashMap<String, Vec<Used>>, out: &mut FileData) -> rusqlite::Result<String> {
    let session: String = r.get(0)?;
    let model: Option<String> = r.get(1)?;
    let start = r.get::<_, Option<f64>>(2)?.unwrap_or(0.0);
    let (mut rest, mut calls, mut rest_cost) = (tokens(r)?, requests(r)?, cost(r)?);
    if let Some(folder) = r.get::<_, Option<String>>(11)?.filter(|f| !f.is_empty()) {
        out.works_in(&session, &folder);
    }
    let mut add = |id, model: &str, at: f64, tokens, requests: u32, recorded_cost| {
        let event = Event {
            ts: (at * 1000.0) as i64,
            id,
            model: out.intern(if model.is_empty() { "unknown" } else { model }),
            session: out.intern(&session),
            tokens,
            requests: requests.max(1),
            many: requests != 1,
            recorded_cost,
            ..Event::default()
        };
        out.push(event);
    };
    for used in by_model.remove(&session).unwrap_or_default() {
        if used.task.is_empty() {
            rest.remove(&used.tokens);
            calls = calls.saturating_sub(used.requests);
            rest_cost = rest_cost.map(|c| c - used.cost.unwrap_or(0.0)).filter(|&c| c > 0.0);
        }
        add(used.id, &used.model, used.first.unwrap_or(start), used.tokens, used.requests, used.cost);
    }
    // Some ways to run Hermes note only the sum of the session. This is all of it, if
    // no model has totals of its own.
    rest.reasoning = rest.reasoning.min(rest.output);
    add(hash(&[b"hermes", session.as_bytes()]), model.as_deref().unwrap_or_default(), start, rest, calls, rest_cost);
    Ok(session)
}
