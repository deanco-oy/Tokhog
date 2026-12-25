//! ZCode, Z.ai's app for GLM models: `~/.zcode/cli/db/db.sqlite`.

use std::path::{Path, PathBuf};

use rusqlite::Row;

use super::Env;
use super::sqlite::{column_or_null, has_column, open, whole};
use crate::event::{Event, FileData, Tokens, hash};

/// A request is entered when it starts and completed later.
const LOOK_BACK_MS: i64 = 24 * 60 * 60 * 1000;

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    env.paths("ZCODE_HOME")
        .unwrap_or_else(|| vec![env.home.join(".zcode")])
        .into_iter()
        .map(|p| p.join("cli/db"))
        .collect()
}

pub(super) fn database(path: &Path, out: &mut FileData) -> rusqlite::Result<()> {
    let db = open(path)?;
    if !has_column(&db, "model_usage", "id")? {
        return Ok(());
    }
    let sql = format!(
        "SELECT id, session_id, started_at, model_id, input_tokens, output_tokens, {}, {}
         FROM model_usage WHERE status = 'completed' AND started_at >= ?1",
        column_or_null(&db, "model_usage", "cache_read_input_tokens")?,
        column_or_null(&db, "model_usage", "cache_creation_input_tokens")?,
    );
    let newest = out.events.iter().map(|e| e.ts).max().unwrap_or(0);
    let mut query = db.prepare(&sql)?;
    let mut rows = query.query([newest - LOOK_BACK_MS])?;
    // Some rows are met again at every look, so this is not added up.
    let mut bad = 0;
    while let Some(r) = rows.next()? {
        match request(r, out) {
            Ok(event) => out.push_or_grow(event),
            Err(_) => bad += 1,
        }
    }
    out.bad_lines = out.bad_lines.max(bad);
    Ok(())
}

fn request(r: &Row, out: &mut FileData) -> rusqlite::Result<Event> {
    let id: String = r.get(0)?;
    let session: Option<String> = r.get(1)?;
    let model: Option<String> = r.get(3)?;
    // Input includes both kinds of cached tokens.
    let input = whole(r, 4)?;
    let cache_read = whole(r, 6)?.min(input);
    let cache_write = whole(r, 7)?.min(input - cache_read);
    let tokens = Tokens {
        input: input - cache_read - cache_write,
        output: whole(r, 5)?,
        cache_read,
        cache_write,
        ..Tokens::default()
    };
    Ok(Event {
        ts: r.get::<_, f64>(2)? as i64,
        id: hash(&[b"zcode", id.as_bytes()]),
        model: out.intern(model.as_deref().unwrap_or("unknown")),
        session: out.intern(session.as_deref().unwrap_or("unknown")),
        tokens,
        requests: 1,
        ..Event::default()
    })
}
