//! Hermes Agent: `state.db` in `~/.hermes`, or in `%LOCALAPPDATA%\hermes` on
//! Windows, and one more for each profile. It keeps one running total per
//! session, so a session counts in full on the day it began.

use std::path::{Path, PathBuf};

use rusqlite::Row;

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
    // Totals grow in place, so take them all anew.
    let mut all = FileData::default();
    while let Some(r) = rows.next()? {
        // An odd value spoils only its own session.
        if session(r, &mut all).is_err() {
            all.bad_lines += 1;
        }
    }
    *out = all;
    Ok(())
}

fn session(r: &Row, out: &mut FileData) -> rusqlite::Result<()> {
    let session: String = r.get(0)?;
    let model: Option<String> = r.get(1)?;
    let output = whole(r, 4)?;
    // Older versions did not count them.
    let requests = whole(r, 10)?.min(u32::MAX.into()) as u32;
    let tokens = Tokens {
        input: whole(r, 3)?,
        output,
        reasoning: whole(r, 7)?.min(output),
        cache_read: whole(r, 5)?,
        cache_write: whole(r, 6)?,
        cache_write_1h: 0,
    };
    let ts = (r.get::<_, Option<f64>>(2)?.unwrap_or(0.0) * 1000.0) as i64;
    let recorded_cost = r.get::<_, Option<f64>>(8)?.or(r.get(9)?).filter(|&c| c > 0.0);
    if let Some(folder) = r.get::<_, Option<String>>(11)?.filter(|f| !f.is_empty()) {
        out.works_in(&session, &folder);
    }
    let event = Event {
        ts,
        id: hash(&[b"hermes", session.as_bytes()]),
        model: out.intern(model.as_deref().unwrap_or("unknown")),
        session: out.intern(&session),
        tokens,
        requests: requests.max(1),
        many: requests != 1,
        recorded_cost,
        ..Event::default()
    };
    out.push(event);
    Ok(())
}
