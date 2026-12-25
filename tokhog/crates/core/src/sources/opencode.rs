//! OpenCode and MiMo Code, which is built on it. OpenCode: the SQLite database `~/.local/share/opencode/opencode.db` (the same
//! place on Windows), and one JSON file per message from versions before it.
//!
//! Version 2 stores messages in `session_message`, version 1 in `message`. An
//! upgrade copies the old rows and leaves the old table, and a forked session
//! copies its parent's rows under new ids. Copies keep their start time and
//! counts, so those make up the identity of a request. The end time does not
//! belong to it, because the upgrade puts another one there.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use rusqlite::{Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::Env;
use super::sqlite::{has_column, open, whole as count_at};
use crate::event::{Event, FileData, Tokens, hash, hash_numbers};
use crate::events::Next;
use crate::monitor::OneFile;
use crate::num::{count, maybe_count, number};

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let base = env
        .path("XDG_DATA_HOME")
        .unwrap_or_else(|| env.home.join(".local/share"));
    vec![base.join("opencode")]
}

/// MiMo Code and the MiMo desktop app share `~/.local/share/mimocode/mimocode.db`.
pub(super) fn mimo_roots(env: &Env) -> Vec<PathBuf> {
    let base = env
        .path("XDG_DATA_HOME")
        .unwrap_or_else(|| env.home.join(".local/share"));
    vec![base.join("mimocode")]
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    v1: Seen,
    v2: Seen,
}

/// How far a table has been read. It has no index on the time of change, and
/// databases of many gigabytes exist, so only the newest rows are looked at
/// again.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Seen {
    changed: i64,
    row: i64,
    /// The id in that row. A different one means the rows were renumbered.
    id: String,
    /// The first and last older row not read yet. Reading goes from new to old.
    rest: Option<(i64, i64)>,
}

/// An answer changes while it is being written. By the time this many rows
/// have followed, it is done.
const LOOK_BACK_ROWS: i64 = 5000;
/// Rows that one thread reads at a time.
const PART_ROWS: i64 = 1000;

/// OpenCode runs Claude Code under this name, and Claude Code keeps its own log.
const RUNS_CLAUDE_CODE: &str = "claude-agent";

/// What to read the parts of a message from. SQLite ends the whole query at a message
/// that is damaged. The second way gives `NULL` for such a one, but takes nearly three
/// times as long, so it is only for rows where the first failed. 10 allows all that
/// `->>` can read.
const DATA: [&str; 2] = ["data", "(CASE WHEN json_valid(data, 10) THEN data END)"];

struct Found {
    row: String,
    session: String,
    created: i64,
    changed: i64,
    model: Option<String>,
    provider: Option<String>,
    counts: Counts,
    cost: Option<f64>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Counts {
    #[serde(deserialize_with = "count")]
    input: u64,
    #[serde(deserialize_with = "count")]
    output: u64,
    #[serde(deserialize_with = "count")]
    reasoning: u64,
    cache: Cache,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Cache {
    #[serde(deserialize_with = "count")]
    read: u64,
    #[serde(deserialize_with = "count")]
    write: u64,
}

pub(crate) fn database(
    path: &Path,
    s: &mut State,
    out: &mut FileData,
    file: &OneFile,
    deadline: Instant,
) -> rusqlite::Result<bool> {
    let db = open(path)?;
    let known_texts = out.strings.len();
    // Later only new sessions are looked up: the table can be large.
    let first = out.folders.is_empty();
    if first {
        folders(&db, None, out)?;
    }
    let finished = tables(path, &db, s, out, file, deadline)?;
    if !first {
        folders(&db, Some(known_texts), out)?;
    }
    Ok(finished)
}

fn tables(
    path: &Path,
    db: &Connection,
    s: &mut State,
    out: &mut FileData,
    file: &OneFile,
    deadline: Instant,
) -> rusqlite::Result<bool> {
    if has_column(db, "session_message", "time_updated")? {
        let own_rows = if has_column(db, "session_v2", "fork_session_id")? {
            // OpenCode's own statistics tell copied rows apart the same way.
            "AND NOT EXISTS (SELECT 1 FROM session_v2 s WHERE s.id = m.session_id
               AND s.fork_session_id IS NOT NULL AND m.time_created < s.time_created)"
        } else {
            ""
        };
        let sql = DATA.map(|data| {
            format!(
                "SELECT m.id, m.session_id, m.time_created, m.time_updated,
                    {data}->>'$.model.id', {data}->>'$.model.providerID',
                    {data}->>'$.tokens.input', {data}->>'$.tokens.output', {data}->>'$.tokens.reasoning',
                    {data}->>'$.tokens.cache.read', {data}->>'$.tokens.cache.write', {data}->>'$.cost',
                    {data} IS NULL, m.rowid > ?3
             FROM session_message m
             WHERE m.rowid BETWEEN ?1 AND ?2 AND (m.rowid > ?3 OR m.time_updated >= ?4)
               AND m.type IN ('assistant', 'compaction') {own_rows}"
            )
        });
        if !table(path, db, "session_message", &sql, &mut s.v2, out, file, deadline)? {
            return Ok(false);
        }
    }
    if has_column(db, "message", "time_updated")? {
        let sql = DATA.map(|data| {
            format!(
                "SELECT id, session_id, time_created, time_updated,
                    {data}->>'$.modelID', {data}->>'$.providerID',
                    {data}->>'$.tokens.input', {data}->>'$.tokens.output', {data}->>'$.tokens.reasoning',
                    {data}->>'$.tokens.cache.read', {data}->>'$.tokens.cache.write', {data}->>'$.cost',
                    {data} IS NULL, rowid > ?3
             FROM message
             WHERE rowid BETWEEN ?1 AND ?2 AND (rowid > ?3 OR time_updated >= ?4)
               AND ifnull({data}->>'$.role' = 'assistant', {data} IS NULL)"
            )
        });
        return table(path, db, "message", &sql, &mut s.v1, out, file, deadline);
    }
    Ok(true)
}

/// Which folder each session works in. With `after`, only for sessions among the
/// texts from there on.
fn folders(db: &Connection, after: Option<usize>, out: &mut FileData) -> rusqlite::Result<()> {
    let some: Vec<String> = after.map_or(vec![], |n| out.strings[n..].to_vec());
    if after.is_some() && some.is_empty() {
        return Ok(());
    }
    let mut known: std::collections::HashSet<u32> = out.folders.iter().map(|f| f.0).collect();
    let mut add = |session: String, folder: String| {
        let session = out.intern(&session);
        if known.insert(session) {
            let folder = out.intern(&folder);
            out.folders.push((session, folder));
        }
    };
    for name in ["session", "session_v2"] {
        if !has_column(db, name, "directory")? {
            continue;
        }
        let sql = format!("SELECT id, directory FROM {name} WHERE directory <> ''");
        if after.is_none() {
            let mut query = db.prepare(&sql)?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                if let (Ok(session), Ok(folder)) = (row.get(0), row.get(1)) {
                    add(session, folder);
                }
            }
        }
        let mut query = db.prepare(&format!("{sql} AND id = ?1"))?;
        for id in &some {
            if let Ok((session, folder)) = query.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))) {
                add(session, folder);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn table(
    path: &Path,
    db: &Connection,
    name: &str,
    sql: &[String; 2],
    seen: &mut Seen,
    out: &mut FileData,
    file: &OneFile,
    deadline: Instant,
) -> rusqlite::Result<bool> {
    let id_at = |row: i64| {
        db.query_row(&format!("SELECT id FROM {name} WHERE rowid = ?1"), [row], |r| r.get::<_, String>(0))
            .optional()
    };
    // Two queries, because SQLite answers only one end at a time from the tree.
    let end = |which: &str| {
        db.query_row(&format!("SELECT {which}(rowid) FROM {name}"), [], |r| r.get::<_, Option<i64>>(0))
    };
    let (Some(first), Some(last)) = (end("min")?, end("max")?) else {
        return Ok(true); // Empty.
    };
    // Reads these rows if they are above `above` or changed since `since`.
    let read = |(from, to): (i64, i64), above: i64, since: i64| -> rusqlite::Result<(Vec<FileData>, i64)> {
        let one = |db: &Connection, start: i64| rows(db, sql, [start, (start + PART_ROWS - 1).min(to), above, since]);
        let starts: Vec<i64> = (from..=to).step_by(PART_ROWS as usize).collect();
        let parts: Vec<(FileData, i64)> = if to - from <= LOOK_BACK_ROWS + PART_ROWS && above > 0 {
            // Hardly anything in here is new.
            starts.iter().map(|&start| one(db, start)).collect::<Result<_, _>>()?
        } else {
            // Waiting for the disk is most of the time, so ask for many parts at once.
            starts
                .into_par_iter()
                .with_max_len(1)
                .map_init(|| open(path), |db, start| match db {
                    Ok(db) => one(db, start),
                    Err(_) => one(&open(path)?, start),
                })
                .collect::<Result<_, _>>()?
        };
        let newest = parts.iter().map(|p| p.1).max().unwrap_or(0);
        Ok((parts.into_iter().map(|p| p.0).collect(), newest))
    };

    // So far apart, the rows between cannot be gone through one by one.
    let is_near = last.checked_sub(seen.row).is_some_and(|n| n < 10_000_000);
    let known = is_near && seen.row > 0 && id_at(seen.row)?.is_some_and(|id| id == seen.id);
    if !known {
        *seen = Seen { rest: Some((first, last)), row: last, id: id_at(last)?.unwrap_or_default(), changed: 0 };
    } else if seen.rest.is_none() || last > seen.row {
        let (parts, newest) = read(((seen.row - LOOK_BACK_ROWS).max(first), last), seen.row, seen.changed)?;
        merge(parts, out);
        seen.changed = seen.changed.max(newest);
        seen.row = last;
        seen.id = id_at(last)?.unwrap_or_default();
    }

    let bytes = std::fs::metadata(path).map_or(0, |m| m.len()) as f64;
    while let Some((from, to)) = seen.rest {
        let some = PART_ROWS * 2 * rayon::current_num_threads() as i64;
        let start = to.saturating_sub(some - 1).max(from);
        let (parts, newest) = read((start, to), 0, 0)?;
        merge(parts, out);
        seen.changed = seen.changed.max(newest);
        // Straight to the next rows there are, however far apart they lie.
        let before = db.query_row(&format!("SELECT max(rowid) FROM {name} WHERE rowid < ?1"), [start], |r| r.get(0));
        let before: Option<i64> = before?;
        // Always further down: in a damaged tree the answer can be `start` again.
        seen.rest = before.filter(|&b| b >= from && b < start).map(|b| (from, b));
        file.add((bytes * (to - start + 1) as f64 / (last as f64 - first as f64 + 1.0)) as u64);
        if seen.rest.is_some() && Instant::now() >= deadline {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Adds what was read. Rows seen before may have grown since; replace them.
fn merge(parts: Vec<FileData>, out: &mut FileData) {
    let mut new: Vec<Event> = vec![];
    for part in parts {
        out.bad_lines += part.bad_lines;
        let names: Vec<u32> = part.strings.iter().map(|s| out.intern(s)).collect();
        new.extend(part.events.iter().map(|mut e| {
            e.model = names[e.model as usize];
            e.session = names[e.session as usize];
            e.provider = e.provider.map(|p| names[p as usize]);
            e
        }));
    }
    let mut at: HashMap<u64, usize> = new.iter().enumerate().map(|(i, e)| (e.alt, i)).collect();
    if !at.is_empty() {
        out.events.change_until(|old| match at.remove(&old.alt) {
            Some(i) => {
                *old = new[i].clone();
                if at.is_empty() { Next::Stop } else { Next::Changed }
            }
            None => Next::Same,
        });
    }
    new.into_iter().filter(|e| at.contains_key(&e.alt)).for_each(|e| out.events.push(e));
}

/// Reads some rows; also returns the time of the newest change among them.
fn rows(db: &Connection, [fast, careful]: &[String; 2], limits: [i64; 4]) -> rusqlite::Result<(FileData, i64)> {
    match rows_with(db, fast, limits) {
        // The code for "malformed JSON". A locked or damaged file has others.
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.extended_code == rusqlite::ffi::SQLITE_ERROR => {
            rows_with(db, careful, limits)
        }
        result => result,
    }
}

fn rows_with(db: &Connection, sql: &str, limits: [i64; 4]) -> rusqlite::Result<(FileData, i64)> {
    let mut out = FileData::default();
    let mut newest = 0;
    let mut query = db.prepare_cached(sql)?;
    let one = |r: &Row| -> rusqlite::Result<Found> {
        Ok(Found {
            row: r.get(0)?,
            session: r.get(1)?,
            created: r.get(2)?,
            changed: r.get(3)?,
            model: r.get(4)?,
            provider: r.get(5)?,
            counts: Counts {
                input: count_at(r, 6)?,
                output: count_at(r, 7)?,
                reasoning: count_at(r, 8)?,
                cache: Cache { read: count_at(r, 9)?, write: count_at(r, 10)? },
            },
            cost: r.get(11)?,
        })
    };
    let mut found = query.query(limits)?;
    while let Some(r) = found.next()? {
        let is_damaged: bool = r.get(12)?;
        match one(r) {
            Ok(f) if !is_damaged => {
                newest = newest.max(f.changed);
                if let Some(event) = event(f, &mut out) {
                    out.events.push(event);
                }
            }
            // Something in this one row is not what it should be. The newest rows are
            // read again and again, so it is told only while it is new.
            _ => out.bad_lines += u32::from(r.get::<_, bool>(13)?),
        }
    }
    Ok((out, newest))
}

fn event(f: Found, out: &mut FileData) -> Option<Event> {
    if f.provider.as_deref() == Some(RUNS_CLAUDE_CODE) {
        return None;
    }
    let c = f.counts;
    // Some MiMo versions write seconds here.
    let ts = if f.created < 100_000_000_000 { f.created * 1000 } else { f.created };
    let tokens = Tokens {
        input: c.input,
        output: c.output + c.reasoning, // Kept apart in the log.
        reasoning: c.reasoning,
        cache_read: c.cache.read,
        cache_write: c.cache.write,
        cache_write_1h: 0,
    };
    if tokens.total() == 0 {
        return None;
    }
    Some(Event {
        ts,
        id: hash_numbers(
            "opencode",
            &[
                f.created as u64,
                c.input,
                c.output,
                c.reasoning,
                c.cache.read,
                c.cache.write,
            ],
        ),
        alt: hash(&[f.row.as_bytes()]),
        model: out.intern(f.model.as_deref().unwrap_or("unknown")),
        session: out.intern(&f.session),
        provider: f.provider.as_deref().map(|p| out.intern(p)),
        tokens,
        requests: 1,
        recorded_cost: f.cost.filter(|&c| c > 0.0 && c.is_finite()),
        ..Event::default()
    })
}

#[derive(Deserialize)]
struct Old {
    id: String,
    #[serde(rename = "sessionID")]
    session_id: String,
    #[serde(rename = "modelID")]
    model_id: Option<String>,
    #[serde(rename = "providerID")]
    provider_id: Option<String>,
    time: OldTime,
    tokens: Option<Counts>,
    #[serde(default, deserialize_with = "number")]
    cost: Option<f64>,
}

#[derive(Deserialize)]
struct OldTime {
    #[serde(deserialize_with = "maybe_count")]
    created: Option<u64>,
}

pub(super) fn whole(text: &[u8], out: &mut FileData) -> Option<()> {
    #[derive(Deserialize)]
    struct Role {
        role: String,
    }
    if serde_json::from_slice::<Role>(text).ok()?.role != "assistant" {
        return Some(());
    }
    let m: Old = serde_json::from_slice(text).ok()?;
    let found = Found {
        row: m.id,
        session: m.session_id,
        created: m.time.created? as i64,
        changed: 0,
        model: m.model_id,
        provider: m.provider_id,
        counts: m.tokens.unwrap_or_default(),
        cost: m.cost,
    };
    if let Some(event) = event(found, out) {
        out.push(event);
    }
    Some(())
}
