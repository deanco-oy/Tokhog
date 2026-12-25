//! Antigravity's app, editor and command line tool:
//! `~/.gemini/antigravity*/conversations/<id>.db`. Every answer is a row with a
//! protobuf message. Google publishes no description of it; the field numbers
//! are the ones other open source counters found. Older `.pb` files are
//! encrypted and cannot be read.

use std::path::{Path, PathBuf};

use super::Env;
use super::sqlite::{has_column, open};
use crate::event::{Event, FileData, Tokens, hash};

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    if let Some(list) = env.paths("ANTIGRAVITY_DATA_DIR") {
        return list;
    }
    ["antigravity", "antigravity-cli", "antigravity-ide", "antigravity-acp"]
        .map(|d| env.home.join(".gemini").join(d).join("conversations"))
        .to_vec()
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// The fields of one protobuf message.
struct Message<'a>(Vec<(u64, Value<'a>)>);

impl<'a> Message<'a> {
    fn read(mut b: &'a [u8]) -> Option<Self> {
        let mut out = vec![];
        while !b.is_empty() {
            let tag = varint(&mut b)?;
            let value = match tag & 7 {
                0 => Value::Number(varint(&mut b)?),
                2 => {
                    let n = usize::try_from(varint(&mut b)?).ok()?;
                    Value::Bytes(b.split_off(..n)?)
                }
                1 => Value::Bytes(b.split_off(..8)?),
                5 => Value::Bytes(b.split_off(..4)?),
                _ => return None,
            };
            out.push((tag >> 3, value));
        }
        Some(Self(out))
    }

    fn all(&self, field: u64) -> impl Iterator<Item = Value<'a>> {
        self.0.iter().filter(move |(f, _)| *f == field).map(|(_, v)| *v)
    }

    fn number(&self, field: u64) -> u64 {
        self.all(field)
            .find_map(|v| if let Value::Number(n) = v { Some(n) } else { None })
            .unwrap_or(0)
    }

    fn bytes(&self, field: u64) -> Option<&'a [u8]> {
        self.all(field).find_map(|v| if let Value::Bytes(b) = v { Some(b) } else { None })
    }

    fn text(&self, field: u64) -> Option<&'a str> {
        std::str::from_utf8(self.bytes(field)?).ok().filter(|t| !t.is_empty())
    }

    fn message(&self, field: u64) -> Option<Message<'a>> {
        Message::read(self.bytes(field)?)
    }

    /// Reads this message as a protobuf timestamp.
    fn time(&self) -> Option<i64> {
        let seconds = i64::try_from(self.number(1)).ok().filter(|&s| s > 0)?;
        seconds.checked_mul(1000)?.checked_add((self.number(2) / 1_000_000) as i64)
    }
}

fn varint(b: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for i in 0..10 {
        let byte = *b.split_off_first()?;
        n |= u64::from(byte & 0x7f) << (7 * i);
        if byte < 0x80 {
            return Some(n);
        }
    }
    None
}

pub(super) fn database(path: &Path, out: &mut FileData) -> rusqlite::Result<()> {
    let db = open(path)?;
    if !has_column(&db, "gen_metadata", "data")? {
        return Ok(());
    }
    let began = if has_column(&db, "trajectory_metadata_blob", "data")? {
        let blob: Option<Vec<u8>> = db
            .query_row("SELECT data FROM trajectory_metadata_blob LIMIT 1", [], |r| r.get(0))
            .ok();
        blob.and_then(|b| Message::read(&b)?.message(2)?.time())
    } else {
        None
    };
    let mut query = db.prepare("SELECT idx, data FROM gen_metadata ORDER BY idx")?;
    let mut rows = query.query([])?;
    let mut all = FileData::default();
    let session = path.file_stem().and_then(|n| n.to_str()).unwrap_or("unknown");
    let mut model = "unknown".to_owned();
    let mut ts = began;
    while let Some(r) = rows.next()? {
        // An odd value spoils only its own answer.
        let row: Option<(i64, Vec<u8>)> = r.get(0).and_then(|idx| Ok((idx, r.get(1)?))).ok();
        if row.and_then(|(idx, data)| answer(session, idx, &data, &mut model, &mut ts, &mut all)).is_none() {
            all.bad_lines += 1;
        }
    }
    *out = all;
    Ok(())
}

fn answer(
    session: &str,
    idx: i64,
    data: &[u8],
    model: &mut String,
    ts: &mut Option<i64>,
    out: &mut FileData,
) -> Option<()> {
    let chat = Message::read(data)?.message(1)?;
    // Later answers may leave out the model or the time; the last one holds.
    if let Some(name) = chat.text(19).or_else(|| chat.text(21)) {
        *model = plain_model(name);
    }
    if let Some(t) = chat.message(9).and_then(|m| m.message(4)).and_then(|m| m.time()) {
        *ts = Some(t);
    }
    // Field 4 is the answer; field 17 lists every attempt at it, that one too.
    let attempts = chat.all(17).filter_map(|v| match v {
        Value::Bytes(b) => Message::read(b)?.message(2),
        Value::Number(_) => None,
    });
    for (n, u) in chat.message(4).into_iter().chain(attempts).enumerate() {
        let output = u.number(3).max(u.number(9).saturating_add(u.number(10)));
        let tokens = Tokens {
            input: u.number(2),
            output,
            reasoning: u.number(9).min(output),
            cache_read: u.number(5),
            cache_write: u.number(4),
            cache_write_1h: 0,
        };
        let id = match u.text(11).or_else(|| u.text(12)).or_else(|| u.text(7)) {
            Some(id) => hash(&[b"antigravity", id.as_bytes()]),
            // An attempt without an id cannot be told from the answer itself.
            None if n > 0 => continue,
            None => hash(&[b"antigravity", session.as_bytes(), &idx.to_le_bytes()]),
        };
        if tokens.total() == 0 {
            continue;
        }
        let event = Event {
            ts: (*ts)?,
            id,
            model: out.intern(model),
            session: out.intern(session),
            tokens,
            requests: 1,
            ..Event::default()
        };
        out.push_or_grow(event);
    }
    Some(())
}

/// Turns `Gemini 3.8 Flash (High)` into `gemini-3.8-flash`, and gives the
/// app's own names for a few models their public ones.
fn plain_model(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    let base = lower.split('(').next().unwrap_or(&lower).trim().replace(' ', "-");
    match base.as_str() {
        "gemini-pro-default" | "gemini-pro-agent" => "gemini-3.1-pro".to_owned(),
        _ => base,
    }
}
