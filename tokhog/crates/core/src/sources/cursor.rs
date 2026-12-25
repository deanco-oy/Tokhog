//! Cursor keeps no token counts on disk. This reads usage files exported from
//! Cursor's dashboard that the person has imported, and what the optional
//! `tokhog-cursor` crate fetched with a team key; without either, nothing.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash_numbers};
use crate::num::{count, number, time_ms};

pub(super) const WORDS: &[&str] = &["\"tokenUsage\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    vec![env.data_dir().join("cursor")]
}

/// Splits a CSV text into rows of cells.
fn cells(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row = vec![];
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// The columns that are counted. An export of a team also names its people.
const COUNTED: [&str; 7] =
    ["Date", "Model", "Input (w/ Cache Write)", "Input (w/o Cache Write)", "Cache Read", "Output Tokens", "Cost"];

/// Whether this exported usage file has any request that can be read.
pub fn cursor_has_usage(text: &str) -> bool {
    let mut data = FileData::default();
    whole(text.as_bytes(), &mut data).is_some() && !data.events.is_empty()
}

/// An exported usage file with only the columns that are counted. `None` if it
/// is something else.
pub fn cursor_export(text: &str) -> Option<String> {
    let rows = cells(text);
    let head = rows.first()?;
    let at = COUNTED.map(|name| head.iter().position(|h| h == name));
    if at[..6].contains(&None) {
        return None;
    }
    let mut out = String::new();
    for row in &rows {
        for (i, column) in at.iter().flatten().enumerate() {
            let cell = row.get(*column).map_or("", String::as_str);
            out.push_str(if i > 0 { ",\"" } else { "\"" });
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        }
        out.push('\n');
    }
    Some(out)
}

/// The model is not part of it, as the two sources could write it differently.
fn id(ts: i64, t: &Tokens, nth: u64) -> u64 {
    hash_numbers("cursor", &[ts as u64, t.input, t.output, t.cache_read, t.cache_write, nth])
}

pub(super) fn whole(text: &[u8], out: &mut FileData) -> Option<()> {
    let text = std::str::from_utf8(text).ok()?;
    let mut rows = cells(text).into_iter();
    let head: HashMap<String, usize> = rows.next()?.into_iter().enumerate().map(|(i, h)| (h, i)).collect();
    let at = |name: &str| head.get(name).copied();
    let date = at("Date")?;
    let model = at("Model")?;
    // Despite their names, these two and the cache reads do not overlap: with
    // the output they add up to the export's own total.
    let write = at("Input (w/ Cache Write)")?;
    let input = at("Input (w/o Cache Write)")?;
    let read = at("Cache Read")?;
    let output = at("Output Tokens")?;
    let cost = at("Cost");
    // Two equal rows in one export are two requests. The same rows in another
    // export of an overlapping time, or fetched with a team key, are not.
    let mut seen: HashMap<u64, u64> = HashMap::new();
    for row in rows {
        let cell = |i: usize| row.get(i).map_or("", |c| c.trim());
        if row.len() < 2 {
            continue;
        }
        // A day without a time begins where the person is. In the id it does not, as
        // they could move.
        let times = time_ms(cell(date)).map(|ts| (ts, ts)).or_else(|| {
            let day: jiff::civil::Date = cell(date).parse().ok()?;
            let begin = |zone| Some(day.to_zoned(zone).ok()?.timestamp().as_millisecond());
            Some((begin(jiff::tz::TimeZone::system())?, begin(jiff::tz::TimeZone::UTC)?))
        });
        let Some((ts, fixed)) = times else {
            out.bad_lines += 1;
            continue;
        };
        let count = |i: usize| cell(i).replace(',', "").parse().unwrap_or(0);
        let tokens = Tokens {
            input: count(input),
            output: count(output),
            cache_read: count(read),
            cache_write: count(write),
            ..Tokens::default()
        };
        let nth = seen.entry(id(fixed, &tokens, 0)).and_modify(|n| *n += 1).or_default();
        let event = Event {
            ts,
            id: id(fixed, &tokens, *nth),
            model: out.intern(cell(model)),
            session: out.intern("exported usage"),
            tokens,
            requests: 1,
            recorded_cost: cost.and_then(|i| cell(i).trim_start_matches('$').parse().ok()),
            ..Event::default()
        };
        out.push(event);
    }
    Some(())
}

/// One usage event of Cursor's Admin API, without the names and addresses.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TeamLine {
    timestamp: String,
    model: Option<String>,
    conversation_id: Option<String>,
    token_usage: TeamUsage,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TeamUsage {
    #[serde(deserialize_with = "count")]
    input_tokens: u64,
    #[serde(deserialize_with = "count")]
    output_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_write_tokens: u64,
    #[serde(deserialize_with = "count")]
    cache_read_tokens: u64,
    #[serde(deserialize_with = "number")]
    total_cents: Option<f64>,
}

pub(super) fn line(text: &[u8], out: &mut FileData) -> Option<()> {
    let line: TeamLine = serde_json::from_slice(text).ok()?;
    let ts: i64 = line.timestamp.parse().ok()?;
    let u = line.token_usage;
    let tokens = Tokens {
        input: u.input_tokens,
        output: u.output_tokens,
        cache_read: u.cache_read_tokens,
        cache_write: u.cache_write_tokens,
        ..Tokens::default()
    };
    let event = Event {
        ts,
        id: id(ts, &tokens, 0),
        model: out.intern(line.model.as_deref().unwrap_or("unknown")),
        session: out.intern(line.conversation_id.as_deref().unwrap_or("unknown")),
        tokens,
        requests: 1,
        recorded_cost: u.total_cents.map(|c| c / 100.0),
        ..Event::default()
    };
    out.push(event);
    Some(())
}
