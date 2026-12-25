//! A list of requests that takes about a third of the memory a `Vec` would.
//! Hundreds of thousands stay loaded all day, and are rarely looked at.

use std::fmt;

use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::event::{Event, Speed, Tokens, hash};

/// Requests in a full block. Changing one means packing its block again.
const BLOCK: usize = 256;

/// Every block but the last is full. The end of the list is unpacked while it
/// grows; [`pack`](Self::pack) puts that away too.
#[derive(Default)]
pub(crate) struct Events {
    blocks: Vec<Block>,
    tail: Vec<Event>,
    len: usize,
}

pub(crate) struct Block {
    bytes: Box<[u8]>,
    pub newest: i64,
    /// One bit for every 64th session, so that most blocks without a certain
    /// session can be left packed.
    sessions: u64,
}

impl Block {
    fn new(events: &[Event]) -> Self {
        Self {
            bytes: pack(events),
            newest: events.iter().map(|e| e.ts).max().unwrap_or(i64::MIN),
            sessions: events.iter().fold(0, |all, e| all | session_bit(e.session)),
        }
    }

    pub fn may_have(&self, session_bits: u64) -> bool {
        self.sessions & session_bits != 0
    }

    fn events(&self) -> Reader<'_> {
        Reader { bytes: &self.bytes, before: 0 }
    }
}

pub(crate) fn session_bit(session: u32) -> u64 {
    1 << (session % 64)
}

/// An event that is new, or was different before.
pub(crate) struct Change {
    pub at: usize,
    pub old: Option<Event>,
    pub new: Event,
}

#[derive(PartialEq)]
pub(crate) enum Next {
    Same,
    Changed,
    /// Changed too, and nothing else has to.
    Stop,
}

impl Events {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> Iter<'_> {
        Iter { blocks: self.blocks.iter(), block: Reader::default(), tail: self.tail.iter() }
    }

    /// The events of those blocks that `want` picks, with their places. Only for
    /// packed lists.
    pub fn picked(&self, want: impl Fn(&Block) -> bool) -> impl Iterator<Item = (usize, Event)> {
        debug_assert!(self.tail.is_empty());
        (self.blocks.iter().enumerate())
            .filter(move |(_, b)| want(b))
            .flat_map(|(i, b)| (i * BLOCK..).zip(b.events()))
    }

    pub fn push(&mut self, event: Event) {
        self.unpack_end();
        self.tail.push(event);
        self.len += 1;
        if self.tail.len() == BLOCK {
            self.blocks.push(Block::new(&self.tail));
            self.tail.clear();
        }
    }

    /// Hands the `i`th to `change`, and keeps what it made of it.
    pub fn change<T>(&mut self, i: usize, change: impl FnOnce(&mut Event) -> T) -> T {
        if i / BLOCK >= self.blocks.len() {
            return change(&mut self.tail[i % BLOCK]);
        }
        let block = &mut self.blocks[i / BLOCK];
        let mut events = unpack(block);
        let result = change(&mut events[i % BLOCK]);
        *block = Block::new(&events);
        result
    }

    /// Hands over each until told to stop, those added last first.
    pub fn change_until(&mut self, mut change: impl FnMut(&mut Event) -> Next) {
        // Returns whether any changed, and whether to stop.
        let mut change_some = |events: &mut [Event]| {
            let mut changed = false;
            for e in events {
                match change(e) {
                    Next::Same => {}
                    Next::Changed => changed = true,
                    Next::Stop => return (true, true),
                }
            }
            (changed, false)
        };
        if change_some(&mut self.tail).1 {
            return;
        }
        // A first read goes from new to old, so then the newest are in front.
        let front = self.blocks.len().saturating_sub(8);
        let (front, end) = self.blocks.split_at_mut(front);
        for block in end.iter_mut().rev().chain(front) {
            let mut events = unpack(block);
            let (changed, stop) = change_some(&mut events);
            if changed {
                *block = Block::new(&events);
            }
            if stop {
                return;
            }
        }
    }

    /// Call this when nothing more is to be added for now.
    pub fn pack(&mut self) {
        if !self.tail.is_empty() {
            self.blocks.push(Block::new(&self.tail));
        }
        self.tail = vec![];
        self.blocks.shrink_to_fit();
    }

    fn unpack_end(&mut self) {
        if self.tail.is_empty()
            && !self.len.is_multiple_of(BLOCK)
            && let Some(block) = self.blocks.pop()
        {
            self.tail = unpack(&block);
        }
    }

    /// What is needed to tell later what was added. Only for packed lists.
    pub fn outline(&self) -> Outline {
        debug_assert!(self.tail.is_empty());
        let end = self.blocks.len().saturating_sub(OUTLINE_END);
        Outline {
            blocks: self.blocks[..end].iter().map(|b| hash(&[&b.bytes])).collect(),
            end: self.blocks[end..].iter().flat_map(Block::events).collect(),
            len: self.len,
            print: self.fingerprint(),
        }
    }

    /// Differs when the events do. Only for packed lists.
    pub fn fingerprint(&self) -> u64 {
        debug_assert!(self.tail.is_empty());
        self.blocks.iter().fold(0, |h, b| hash(&[&h.to_le_bytes(), &b.bytes]))
    }

    /// What is new or different since `before`. `None` if events are gone, or if
    /// too much happened to look into it one by one.
    pub fn changes_since(&self, before: &Outline) -> Option<Vec<Change>> {
        if self.len < before.len || self.len > before.len + 8 * BLOCK {
            return None;
        }
        if before.blocks.iter().zip(&self.blocks).any(|(&h, b)| h != hash(&[&b.bytes])) {
            return None;
        }
        let start = before.blocks.len();
        let mut old = before.end.iter();
        let mut changes = vec![];
        for (at, new) in (start * BLOCK..).zip(self.blocks[start..].iter().flat_map(Block::events)) {
            let old = old.next();
            if old != Some(&new) {
                changes.push(Change { at, old: old.cloned(), new });
            }
        }
        Some(changes)
    }
}

/// Blocks at the end in which each event is compared, not only the whole.
const OUTLINE_END: usize = 4;

/// The default is that of an empty list.
#[derive(Default)]
pub(crate) struct Outline {
    blocks: Vec<u64>,
    end: Vec<Event>,
    pub len: usize,
    pub print: u64,
}

pub(crate) struct Iter<'a> {
    blocks: std::slice::Iter<'a, Block>,
    block: Reader<'a>,
    tail: std::slice::Iter<'a, Event>,
}

impl Iterator for Iter<'_> {
    type Item = Event;

    fn next(&mut self) -> Option<Event> {
        loop {
            if let Some(event) = self.block.next() {
                return Some(event);
            }
            match self.blocks.next() {
                Some(block) => self.block = block.events(),
                None => return self.tail.next().cloned(),
            }
        }
    }
}

const ALT: u64 = 1;
const PROVIDER: u64 = 1 << 1;
const COST: u64 = 1 << 2;
const MANY: u64 = 1 << 3;
const US_ONLY: u64 = 1 << 4;
const MAYBE_COPY: u64 = 1 << 5;
/// Anything but one request without web searches.
const COUNTS: u64 = 1 << 6;
const REASONING: u64 = 1 << 7;
const CACHE_WRITE: u64 = 1 << 8;
const SPEED: u32 = 9;

fn pack(events: &[Event]) -> Box<[u8]> {
    let mut out = Vec::with_capacity(events.len() * 48);
    let mut before = 0;
    for e in events {
        let t = &e.tokens;
        let flags = [
            (e.alt != 0, ALT),
            (e.provider.is_some(), PROVIDER),
            (e.recorded_cost.is_some(), COST),
            (e.many, MANY),
            (e.us_only, US_ONLY),
            (e.maybe_copy, MAYBE_COPY),
            ((e.requests, e.web_searches) != (1, 0), COUNTS),
            (t.reasoning > 0, REASONING),
            (t.cache_write > 0 || t.cache_write_1h > 0, CACHE_WRITE),
        ];
        let flags = flags.iter().filter(|(on, _)| *on).fold((e.speed as u64) << SPEED, |sum, (_, flag)| sum | flag);
        let has = |flag| flags & flag != 0;
        put(&mut out, flags);
        let step = e.ts.wrapping_sub(before);
        before = e.ts;
        put(&mut out, ((step << 1) ^ (step >> 63)) as u64);
        out.extend(e.id.to_le_bytes());
        if has(ALT) {
            out.extend(e.alt.to_le_bytes());
        }
        put(&mut out, e.model.into());
        put(&mut out, e.session.into());
        if let Some(provider) = e.provider {
            put(&mut out, provider.into());
        }
        for n in [t.input, t.output, t.cache_read] {
            put(&mut out, n);
        }
        if has(REASONING) {
            put(&mut out, t.reasoning);
        }
        if has(CACHE_WRITE) {
            put(&mut out, t.cache_write);
            put(&mut out, t.cache_write_1h);
        }
        if has(COUNTS) {
            put(&mut out, e.requests.into());
            put(&mut out, e.web_searches.into());
        }
        if let Some(cost) = e.recorded_cost {
            out.extend(cost.to_le_bytes());
        }
    }
    out.into()
}

fn unpack(block: &Block) -> Vec<Event> {
    let mut events = Vec::with_capacity(BLOCK);
    events.extend(block.events());
    events
}

/// Seven bits to a byte, so that small numbers take little room.
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

/// Reads what `pack` wrote, so nothing in it can be missing.
#[derive(Default)]
struct Reader<'a> {
    bytes: &'a [u8],
    before: i64,
}

impl Reader<'_> {
    fn number(&mut self) -> u64 {
        let mut n = 0;
        for (i, &byte) in self.bytes.iter().enumerate() {
            n |= u64::from(byte & 0x7f) << (7 * i);
            if byte < 0x80 {
                self.bytes = &self.bytes[i + 1..];
                break;
            }
        }
        n
    }

    fn eight(&mut self) -> [u8; 8] {
        let (eight, rest) = self.bytes.split_first_chunk().expect("whole events");
        self.bytes = rest;
        *eight
    }
}

impl Iterator for Reader<'_> {
    type Item = Event;

    fn next(&mut self) -> Option<Event> {
        if self.bytes.is_empty() {
            return None;
        }
        let flags = self.number();
        let has = |flag| flags & flag != 0;
        let step = self.number();
        self.before = self.before.wrapping_add((step >> 1) as i64 ^ -((step & 1) as i64));
        let mut e = Event {
            ts: self.before,
            id: u64::from_le_bytes(self.eight()),
            alt: if has(ALT) { u64::from_le_bytes(self.eight()) } else { 0 },
            model: self.number() as u32,
            session: self.number() as u32,
            provider: has(PROVIDER).then(|| self.number() as u32),
            tokens: Tokens {
                input: self.number(),
                output: self.number(),
                cache_read: self.number(),
                ..Tokens::default()
            },
            requests: 1,
            many: has(MANY),
            web_searches: 0,
            speed: match flags >> SPEED {
                0 => Speed::Standard,
                1 => Speed::Fast,
                2 => Speed::Ultrafast,
                _ => Speed::Flex,
            },
            us_only: has(US_ONLY),
            maybe_copy: has(MAYBE_COPY),
            recorded_cost: None,
        };
        if has(REASONING) {
            e.tokens.reasoning = self.number();
        }
        if has(CACHE_WRITE) {
            e.tokens.cache_write = self.number();
            e.tokens.cache_write_1h = self.number();
        }
        if has(COUNTS) {
            e.requests = self.number() as u32;
            e.web_searches = self.number() as u32;
        }
        if has(COST) {
            e.recorded_cost = Some(f64::from_le_bytes(self.eight()));
        }
        Some(e)
    }
}

impl fmt::Debug for Events {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// Saved like a `Vec<Event>`, which is what caches held before.
impl Serialize for Events {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        struct Sized<'a>(Iter<'a>, usize);
        impl Iterator for Sized<'_> {
            type Item = Event;
            fn next(&mut self) -> Option<Event> {
                self.0.next()
            }
            fn size_hint(&self) -> (usize, Option<usize>) {
                (self.1, Some(self.1))
            }
        }
        s.collect_seq(Sized(self.iter(), self.len))
    }
}

impl<'de> Deserialize<'de> for Events {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = Events;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a list of requests")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Events, A::Error> {
                let mut events = Events::default();
                while let Some(event) = list.next_element()? {
                    events.push(event);
                }
                events.pack();
                Ok(events)
            }
        }
        d.deserialize_seq(List)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(i: u64) -> Event {
        let odd = i % 2 == 1;
        Event {
            // Files are not always in order, and a broken clock can be anywhere.
            ts: match i % 50 {
                0 => i64::MIN,
                1 => i64::MAX,
                _ => 1_796_000_000_000 + i as i64 * if odd { 997 } else { -31 },
            },
            id: i.wrapping_mul(0x9e37_79b9_7f4a_7c15),
            alt: if i.is_multiple_of(3) { 0 } else { u64::MAX - i },
            model: i as u32 % 5,
            session: u32::MAX - i as u32,
            provider: odd.then_some(i as u32),
            tokens: Tokens {
                input: i,
                output: if i.is_multiple_of(7) { u64::MAX } else { 300 },
                reasoning: i % 4,
                cache_read: i << 20,
                cache_write: i % 5,
                cache_write_1h: i % 6,
            },
            requests: i as u32 % 3,
            many: i.is_multiple_of(11),
            web_searches: i as u32 % 2,
            speed: [Speed::Standard, Speed::Fast, Speed::Ultrafast, Speed::Flex][i as usize % 4],
            us_only: i.is_multiple_of(13),
            maybe_copy: i.is_multiple_of(17),
            recorded_cost: (i.is_multiple_of(4)).then_some(i as f64 / 3.0),
        }
    }

    fn same(events: &Events, plain: &[Event]) {
        assert_eq!(events.len(), plain.len());
        assert_eq!(format!("{events:?}"), format!("{plain:?}"));
    }

    #[test]
    fn gives_back_what_was_added() {
        let mut events = Events::default();
        let mut plain = vec![];
        for i in 0..1000 {
            events.push(event(i));
            plain.push(event(i));
            if i % 37 == 0 {
                events.pack();
            }
        }
        same(&events, &plain);
        for i in [0, 255, 256, 999] {
            events.change(i, |e| e.alt = 5);
            plain[i].alt = 5;
        }
        same(&events, &plain);
        let mut left = 100;
        events.change_until(|e| {
            if e.model != 2 {
                return Next::Same;
            }
            e.requests += 1;
            left -= 1;
            if left == 0 { Next::Stop } else { Next::Changed }
        });
        let changed: u32 = events.iter().zip(&plain).map(|(new, old)| new.requests - old.requests).sum();
        assert_eq!(changed, 100);
        events.pack();
        let bit = session_bit(event(700).session);
        assert!(events.picked(|b| b.may_have(bit)).any(|(i, e)| i == 700 && e.id == event(700).id));
    }

    #[test]
    fn tells_what_changed() {
        let mut events = Events::default();
        (0..2000).for_each(|i| events.push(event(i)));
        events.pack();
        let before = events.outline();
        assert_eq!(events.changes_since(&before).unwrap().len(), 0);
        events.push(event(2000));
        events.change(1900, |e| e.tokens.input += 1);
        events.pack();
        let places: Vec<usize> = events.changes_since(&before).unwrap().iter().map(|c| c.at).collect();
        assert_eq!(places, [1900, 2000]);
        events.change(3, |e| e.tokens.input += 1);
        assert!(events.changes_since(&before).is_none());
        assert!(Events::default().changes_since(&before).is_none());
    }

    #[test]
    fn is_saved_like_a_plain_list() {
        let plain: Vec<Event> = (0..600).map(event).collect();
        let bytes = postcard::to_stdvec(&plain).unwrap();
        let mut events: Events = postcard::from_bytes(&bytes).unwrap();
        same(&events, &plain);
        assert_eq!(postcard::to_stdvec(&events).unwrap(), bytes);
        let before = events.fingerprint();
        events.change(599, |e| e.tokens.input += 1);
        assert_ne!(events.fingerprint(), before);
    }
}
