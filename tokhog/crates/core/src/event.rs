use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::Xxh3;

use crate::events::Events;
use crate::num::MOST;

/// Token counts of one request. The parts do not overlap, except that
/// `reasoning` is part of `output` and `cache_write_1h` is part of `cache_write`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cache_write_1h: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.prompt().saturating_add(self.output)
    }

    /// Everything the model read, cached or not. Long-prompt prices depend on it.
    pub fn prompt(&self) -> u64 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }

    pub fn add(&mut self, other: &Tokens) {
        self.combine(other, u64::saturating_add);
    }

    pub(crate) fn remove(&mut self, other: &Tokens) {
        self.combine(other, u64::saturating_sub);
    }

    fn combine(&mut self, other: &Tokens, with: fn(u64, u64) -> u64) {
        for (a, b) in [
            (&mut self.input, other.input),
            (&mut self.output, other.output),
            (&mut self.reasoning, other.reasoning),
            (&mut self.cache_read, other.cache_read),
            (&mut self.cache_write, other.cache_write),
            (&mut self.cache_write_1h, other.cache_write_1h),
        ] {
            *a = with(*a, b);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Speed {
    #[default]
    Standard,
    Fast,
    Ultrafast,
    Flex,
}

/// One request (or, for some Copilot logs, one block of requests).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Event {
    /// Unix time in milliseconds.
    pub ts: i64,
    /// Same value for every copy of the same request, in any file of the tool.
    pub id: u64,
    /// A second identity whose meaning belongs to the tool; 0 when unused.
    pub alt: u64,
    /// Index into the file's `strings`.
    pub model: u32,
    /// Index into the file's `strings`.
    pub session: u32,
    /// OpenCode: whose service answered. Index into the file's `strings`.
    pub provider: Option<u32>,
    pub tokens: Tokens,
    pub requests: u32,
    /// `requests` is only a lower bound; the log has a total for several.
    pub many: bool,
    pub web_searches: u32,
    pub speed: Speed,
    /// Claude Code: the request was pinned to the US, which costs 1.1x.
    pub us_only: bool,
    /// Claude Code: a side conversation, which can repeat its parent's lines.
    /// Codex: written before this forked thread did work of its own.
    pub maybe_copy: bool,
    /// Cost the tool wrote down, in USD. Used only for models without a price.
    pub recorded_cost: Option<f64>,
}

impl Event {
    /// Damaged logs can hold any number, which must not spoil the sums.
    fn make_sane(&mut self) {
        let t = &mut self.tokens;
        for n in [&mut t.input, &mut t.output, &mut t.reasoning, &mut t.cache_read, &mut t.cache_write, &mut t.cache_write_1h] {
            *n = (*n).min(MOST);
        }
        self.recorded_cost = self.recorded_cost.filter(|c| c.is_finite());
    }
}

/// How much of a plan limit was used, as a tool noted it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Reading {
    /// Unix times in milliseconds: when this share was first and last noted.
    pub first: i64,
    pub last: i64,
    /// Which limit, its name if it is not the normal one, and the plan. All
    /// index into the file's `strings`.
    pub limit: u32,
    pub name: Option<u32>,
    pub plan: Option<u32>,
    pub minutes: u32,
    pub used: f32,
    pub resets_at: i64,
}

/// What was read out of one log file.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct FileData {
    pub events: Events,
    pub strings: Vec<String>,
    pub bad_lines: u32,
    /// The folder each session worked in; both index into `strings`.
    pub folders: Vec<(u32, u32)>,
    pub limits: Vec<Reading>,
    #[serde(skip)]
    lookup: HashMap<String, u32>,
    #[serde(skip)]
    by_id: HashMap<u64, u32>,
    /// The sessions in `folders`.
    #[serde(skip)]
    placed: HashSet<u32>,
}

/// No name or path is nearly this long, but a damaged log can hold one, and names stay
/// in memory.
const LONGEST_NAME: usize = 4096;

/// The beginning of `s` with at most `most` bytes.
fn beginning(s: &str, most: usize) -> &str {
    let mut end = s.len().min(most);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

impl FileData {
    pub fn intern(&mut self, s: &str) -> u32 {
        let s = beginning(s, LONGEST_NAME);
        // The maps are not saved, so refill them after loading from the cache.
        if self.lookup.len() != self.strings.len() {
            self.lookup = (0..).zip(&self.strings).map(|(i, s)| (s.clone(), i)).collect();
        }
        if let Some(&i) = self.lookup.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_owned());
        self.lookup.insert(s.to_owned(), i);
        i
    }

    pub fn push(&mut self, mut event: Event) {
        event.make_sane();
        if event.tokens.total() > 0 {
            self.events.push(event);
        }
    }

    /// Call this when a file is read for now. Thousands of files stay loaded, so
    /// nothing is kept that can be made again.
    pub fn pack(&mut self) {
        self.events.pack();
        self.strings.shrink_to_fit();
        self.folders.shrink_to_fit();
        self.limits.shrink_to_fit();
        self.lookup = HashMap::new();
        self.by_id = HashMap::new();
        self.placed = HashSet::new();
    }

    /// Notes where a session works. Only the first folder counts: later ones are
    /// where it went from there.
    pub fn works_in(&mut self, session: &str, folder: &str) {
        let session = self.intern(session);
        if self.placed.len() != self.folders.len() {
            self.placed = self.folders.iter().map(|f| f.0).collect();
        }
        if self.placed.insert(session) {
            let folder = self.intern(folder);
            self.folders.push((session, folder));
        }
    }

    /// Tools repeat the limits with every answer. Only changes are kept.
    pub fn read_limit(&mut self, new: Reading) {
        let old = self.limits.iter_mut().rev().find(|r| (r.limit, r.minutes) == (new.limit, new.minutes));
        match old {
            Some(old) if old.used == new.used && (old.resets_at - new.resets_at).abs() < 60_000 => {
                old.last = old.last.max(new.last);
                old.plan = new.plan;
            }
            _ => self.limits.push(new),
        }
    }

    /// Adds the event, or replaces an earlier copy that saw fewer tokens.
    /// Tools write a request again as its answer grows.
    pub fn push_or_grow(&mut self, mut event: Event) {
        event.make_sane();
        if event.tokens.total() == 0 {
            return;
        }
        if self.by_id.is_empty() {
            self.by_id = (0..).zip(self.events.iter()).map(|(i, e)| (e.id, i)).collect();
        }
        match self.by_id.get(&event.id) {
            Some(&i) => self.events.change(i as usize, |old| {
                if event.tokens.total() > old.tokens.total() {
                    *old = Event { ts: old.ts, ..event };
                }
            }),
            None => {
                self.by_id.insert(event.id, self.events.len() as u32);
                self.events.push(event);
            }
        }
    }
}

/// Hashes the parts with separators, so ("ab", "c") and ("a", "bc") differ.
pub(crate) fn hash(parts: &[&[u8]]) -> u64 {
    let mut h = Xxh3::new();
    for part in parts {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.digest()
}

pub(crate) fn hash_numbers(tag: &str, numbers: &[u64]) -> u64 {
    let mut h = Xxh3::new();
    h.update(tag.as_bytes());
    for n in numbers {
        h.update(&n.to_le_bytes());
    }
    h.digest()
}
