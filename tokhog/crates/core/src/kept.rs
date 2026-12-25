//! What was read from logs that are gone. Tools clean up after themselves, Claude
//! Code after a month for example, but what was used stays used.
//!
//! Unlike the cache, nothing can make this file again. So it has a format of its
//! own that does not follow the other types around: when it has to change, raise
//! the version and keep a way to read the old one.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cache::{Entry, Gone, Stamp, load_body, save_with};
use crate::event::{Event, FileData, Speed, Tokens};
use crate::sources::{State, Tool, codex};

const VERSION: &[u8] = b"tokhog-kept-1\n";

#[derive(Serialize, Deserialize)]
struct Log {
    /// The path, or something else that no other log has.
    name: String,
    tool: String,
    /// Codex: which thread this was, and from which it was forked.
    thread: Option<String>,
    parent: Option<String>,
    strings: Vec<String>,
    folders: Vec<(u32, u32)>,
    /// None if the person chose to forget it. The name stays, as another copy of
    /// this program could still know the log and would bring it back.
    requests: Vec<Request>,
}

#[derive(Serialize, Deserialize)]
struct Request {
    ts: i64,
    id: u64,
    alt: u64,
    model: u32,
    session: u32,
    provider: Option<u32>,
    /// In the order of the fields of `Tokens`.
    tokens: [u64; 6],
    requests: u32,
    web_searches: u32,
    /// 0 standard, 1 fast, 2 ultrafast, 3 flex.
    speed: u8,
    /// 1 `many`, 2 `us_only`, 4 `maybe_copy`.
    flags: u8,
    recorded_cost: Option<f64>,
}

impl From<Event> for Request {
    fn from(e: Event) -> Self {
        let t = e.tokens;
        Self {
            ts: e.ts,
            id: e.id,
            alt: e.alt,
            model: e.model,
            session: e.session,
            provider: e.provider,
            tokens: [t.input, t.output, t.reasoning, t.cache_read, t.cache_write, t.cache_write_1h],
            requests: e.requests,
            web_searches: e.web_searches,
            speed: match e.speed {
                Speed::Standard => 0,
                Speed::Fast => 1,
                Speed::Ultrafast => 2,
                Speed::Flex => 3,
            },
            flags: u8::from(e.many) | u8::from(e.us_only) << 1 | u8::from(e.maybe_copy) << 2,
            recorded_cost: e.recorded_cost,
        }
    }
}

impl From<Request> for Event {
    fn from(r: Request) -> Self {
        let [input, output, reasoning, cache_read, cache_write, cache_write_1h] = r.tokens;
        Self {
            ts: r.ts,
            id: r.id,
            alt: r.alt,
            model: r.model,
            session: r.session,
            provider: r.provider,
            tokens: Tokens { input, output, reasoning, cache_read, cache_write, cache_write_1h },
            requests: r.requests,
            many: r.flags & 1 != 0,
            web_searches: r.web_searches,
            speed: match r.speed {
                1 => Speed::Fast,
                2 => Speed::Ultrafast,
                3 => Speed::Flex,
                _ => Speed::Standard,
            },
            us_only: r.flags & 2 != 0,
            maybe_copy: r.flags & 4 != 0,
            recorded_cost: r.recorded_cost,
        }
    }
}

fn log(name: &str, e: &Entry) -> Log {
    let (thread, parent) = match &e.state {
        State::Codex(s) => (Some(s.thread.clone()), s.parent.clone()),
        _ => (None, None),
    };
    Log {
        name: name.to_owned(),
        tool: e.tool.key().to_owned(),
        thread,
        parent,
        strings: e.data.strings.clone(),
        folders: e.data.folders.clone(),
        requests: e.data.events.iter().map(Request::from).collect(),
    }
}

/// `None` for a tool this version does not know, or numbers that make no sense.
fn entry(log: Log) -> Option<(String, Entry)> {
    let tool = Tool::ALL.into_iter().find(|t| t.key() == log.tool)?;
    let known = |i: u32| (i as usize) < log.strings.len();
    let is_sane = log.requests.iter().all(|r| known(r.model) && known(r.session) && r.provider.is_none_or(known))
        && log.folders.iter().all(|f| known(f.0) && known(f.1));
    if !is_sane {
        return None;
    }
    let mut data = FileData::default();
    data.strings = log.strings;
    data.folders = log.folders;
    log.requests.into_iter().for_each(|r| data.events.push(r.into()));
    data.pack();
    let state = match log.thread {
        Some(thread) => State::Codex(codex::State::of(thread, log.parent)),
        None => State::Nothing,
    };
    let entry = Entry {
        tool,
        reader: tool.reader(),
        stamp: Stamp::default(),
        offset: 0,
        mark: 0,
        state,
        data,
        counts: vec![],
        grown: false,
        gone: Gone::Kept,
    };
    Some((log.name, entry))
}

fn logs(path: &Path) -> io::Result<Vec<Log>> {
    let all = match fs::read(path) {
        Ok(all) => all,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let wrong = || io::Error::new(io::ErrorKind::InvalidData, format!("{} is damaged or from a newer version", path.display()));
    let mut rest = load_body(&all, VERSION).ok_or_else(wrong)?;
    let mut logs = vec![];
    while !rest.is_empty() {
        let (log, more) = postcard::take_from_bytes(rest).map_err(|_| wrong())?;
        logs.push(log);
        rest = more;
    }
    Ok(logs)
}

#[derive(Default)]
pub(crate) struct Kept {
    pub entries: HashMap<String, Entry>,
    pub forgotten: HashSet<String>,
}

pub(crate) fn load(path: &Path) -> io::Result<Kept> {
    let (forgotten, known): (Vec<Log>, Vec<Log>) = logs(path)?.into_iter().partition(|l| l.requests.is_empty());
    Ok(Kept {
        entries: known.into_iter().filter_map(entry).collect(),
        forgotten: forgotten.into_iter().map(|l| l.name).collect(),
    })
}

/// What stays the same of a log's name when its tool moves it: Codex puts old ones into
/// another folder and packs them.
pub(crate) fn same(name: &str) -> &str {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if file.starts_with("rollout-") { file.strip_suffix(".zst").unwrap_or(file) } else { name }
}

/// The requests of a log by their ids, to compare two with the same name.
pub(crate) struct Sizes(HashMap<u64, u64>);

impl Sizes {
    fn of(requests: impl Iterator<Item = (u64, u64)>) -> Self {
        let mut sizes = HashMap::new();
        for (id, tokens) in requests {
            let most: &mut u64 = sizes.entry(id).or_default();
            *most = tokens.max(*most);
        }
        Self(sizes)
    }

    pub fn of_entry(e: &Entry) -> Self {
        Self::of(e.data.events.iter().map(|e| (e.id, e.tokens.total())))
    }

    /// Whether nothing is lost without the other.
    pub fn has_all(&self, other: &Self) -> bool {
        other.0.iter().all(|(id, tokens)| self.0.get(id).is_some_and(|known| known >= tokens))
    }
}

/// A free name for a deleted log whose own name another log has now.
pub(crate) fn until(name: &str, e: &Entry, is_taken: impl Fn(&str) -> bool) -> String {
    let newest = e.data.events.iter().map(|e| e.ts).max().unwrap_or_default();
    let mut name = format!("{name} until {newest}");
    while is_taken(&name) {
        name.push('+');
    }
    name
}

/// The window and the command line both change the file. Hold this from reading it to
/// writing it. Some network drives have no locks; there it goes without.
fn lock(path: &Path) -> Option<fs::File> {
    fs::create_dir_all(path.parent()?).ok()?;
    let file = fs::File::create(path.with_extension("lock")).ok()?;
    file.lock().ok()?;
    Some(file)
}

/// The logs in the file. A damaged file is put aside, but one that cannot be read just
/// now is left alone.
fn logs_or_put_aside(path: &Path) -> io::Result<Vec<Log>> {
    match logs(path) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData => put_aside(path).map(|()| vec![]),
        other => other,
    }
}

/// Moves a file that cannot be read out of the way. It is no use here, but may be to
/// someone who can. Never replaces one put aside before.
fn put_aside(path: &Path) -> io::Result<()> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let free = (1..).map(|n| if n == 1 { format!("{name}.damaged") } else { format!("{name}-{n}.damaged") });
    let free = free.map(|name| path.with_file_name(name)).find(|p| !p.exists());
    fs::rename(path, free.expect("some name is free"))
}

/// Adds `new` and leaves out `back`. The rest of the file stays: another copy of
/// this program can have written to it. It can also have dropped some of `known`, which
/// should be there; those are added again. Returns which of all these it was told to
/// forget; those stay forgotten.
pub(crate) fn update(
    path: &Path,
    new: &[(&String, &Entry)],
    known: &[(&String, &Entry)],
    back: &HashSet<String>,
) -> io::Result<HashSet<String>> {
    let _lock = lock(path);
    let old = logs_or_put_aside(path)?;
    let there: HashSet<&str> = old.iter().filter(|l| !l.requests.is_empty()).map(|l| l.name.as_str()).collect();
    let mut new = new.to_vec();
    new.extend(known.iter().filter(|(name, _)| !there.contains(name.as_str()) && !back.contains(*name)));
    let to_forget: HashSet<&str> =
        (old.iter()).filter(|l| l.requests.is_empty() && !back.contains(&l.name)).map(|l| same(&l.name)).collect();
    let forgotten: HashSet<String> =
        (new.iter()).filter(|(name, _)| to_forget.contains(same(name))).map(|(name, _)| (*name).clone()).collect();
    let mut better: HashSet<&str> = forgotten.iter().map(String::as_str).collect();
    let by_name: HashMap<&String, &Entry> = new.iter().copied().collect();
    let names: HashSet<&str> = old.iter().map(|l| l.name.as_str()).chain(new.iter().map(|n| n.0.as_str())).collect();
    let mut renamed: Vec<(String, &Entry)> = vec![];
    let old: Vec<&Log> = (old.iter())
        .filter(|l| !back.contains(&l.name))
        .filter(|l| {
            let Some(e) = by_name.get(&l.name).filter(|_| !l.requests.is_empty()) else { return true };
            let there = Sizes::of(l.requests.iter().map(|r| {
                let t = r.tokens;
                (r.id, t[0].saturating_add(t[1]).saturating_add(t[3]).saturating_add(t[4]))
            }));
            let here = Sizes::of_entry(e);
            if here.has_all(&there) {
                return false;
            }
            if better.insert(&l.name) && !there.has_all(&here) {
                renamed.push((until(&l.name, e, |name| names.contains(name)), e));
            }
            true
        })
        .collect();
    save_with(path, VERSION, |mut file| {
        for l in old {
            file = postcard::to_io(l, file).map_err(io::Error::other)?;
        }
        for (name, e) in new.iter().filter(|n| !better.contains(n.0.as_str())) {
            file = postcard::to_io(&log(name, e), file).map_err(io::Error::other)?;
        }
        for (name, e) in &renamed {
            file = postcard::to_io(&log(name, e), file).map_err(io::Error::other)?;
        }
        Ok(file)
    })?;
    Ok(forgotten)
}

/// Leaves only the names, of what is in the file of these tools and of `names`.
pub(crate) fn forget(path: &Path, names: &mut HashSet<String>, tools: &[Tool]) -> io::Result<()> {
    let _lock = lock(path);
    let (forgotten, rest): (Vec<Log>, Vec<Log>) = logs_or_put_aside(path)?
        .into_iter()
        .partition(|l| l.requests.is_empty() || tools.iter().any(|t| t.key() == l.tool));
    names.extend(forgotten.into_iter().map(|l| l.name));
    if names.is_empty() {
        return Ok(());
    }
    save_with(path, VERSION, |mut file| {
        for l in rest.iter().filter(|l| !names.contains(&l.name)) {
            file = postcard::to_io(l, file).map_err(io::Error::other)?;
        }
        for name in names.iter() {
            let log = Log {
                name: name.clone(),
                tool: String::new(),
                thread: None,
                parent: None,
                strings: vec![],
                folders: vec![],
                requests: vec![],
            };
            file = postcard::to_io(&log, file).map_err(io::Error::other)?;
        }
        Ok(file)
    })
}
