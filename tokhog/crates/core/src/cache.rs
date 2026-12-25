//! What the last run read, so that the next one only reads what is new. Holds
//! counts, model names, session ids and file paths, never message text.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use xxhash_rust::xxh3::{Xxh3, xxh3_64};

use crate::events::Block;
use crate::event::{Event, FileData};
use crate::sources::{State, Tool};

/// Raise this when a type in here changes. The cache may be all that is left of a
/// log deleted since, so keep a way to read the version before. When only the
/// reader of one tool changes, raise `Tool::reader` instead.
const VERSION: &[u8] = b"tokhog-cache-7\n";
const VERSION_6: &[u8] = b"tokhog-cache-6\n";

/// Tells whether a file changed since it was read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    pub size: u64,
    pub modified_ns: i64,
    /// The same for SQLite's log beside a database; 0 for other files.
    pub beside: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub tool: Tool,
    /// The `Tool::reader` that read it.
    pub reader: u8,
    pub stamp: Stamp,
    /// How far a line-based file was read, and a hash to recognise it by.
    pub offset: u64,
    pub mark: u64,
    pub state: State,
    pub data: FileData,
    /// For each event, whether it counts or is a copy of another one.
    #[serde(skip)]
    pub counts: Vec<bool>,
    /// Set before reading on, to tell a file that grew from one read anew.
    #[serde(skip)]
    pub grown: bool,
    #[serde(skip)]
    pub gone: Gone,
}

/// Whether the file is still there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Gone {
    #[default]
    No,
    New,
    /// And its requests are in the file for them.
    Kept,
}

/// An entry as version 6 had it.
#[derive(Deserialize)]
struct Entry6 {
    tool: Tool,
    stamp: Stamp,
    offset: u64,
    mark: u64,
    state: State,
    data: FileData,
}

impl From<Entry6> for Entry {
    fn from(e: Entry6) -> Self {
        let Entry6 { tool, stamp, offset, mark, state, data } = e;
        Self { tool, reader: 1, stamp, offset, mark, state, data, counts: vec![], grown: false, gone: Gone::No }
    }
}

impl Entry {
    /// Read in a way that has been improved since.
    pub fn is_stale(&self) -> bool {
        self.reader != self.tool.reader()
    }

    /// Whether what it holds should count when its file is gone. Cursor's files are
    /// not a tool's: the person put them there, and takes them away.
    pub fn is_worth_keeping(&self) -> bool {
        self.tool != Tool::Cursor && !self.data.events.is_empty()
    }

    /// The events that count.
    pub fn events(&self) -> impl Iterator<Item = Event> {
        self.data.events.iter().zip(&self.counts).filter(|(_, c)| **c).map(|(e, _)| e)
    }

    /// Those of some blocks only.
    pub fn picked(&self, want: impl Fn(&Block) -> bool) -> impl Iterator<Item = Event> {
        self.data.events.picked(want).filter(|(i, _)| self.counts.get(*i) == Some(&true)).map(|(_, e)| e)
    }
}

pub(crate) type Entries = HashMap<String, Entry>;

/// Adds up what passes through, to tell later whether all of it is still there.
pub(crate) struct Summed<W> {
    file: W,
    sum: Xxh3,
}

impl<W: Write> Write for Summed<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.file.write(bytes)?;
        self.sum.update(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Loads the cache. A missing, old or damaged one is the same as an empty one.
/// Also tells whether it had an older format, and so should be saved again.
pub(crate) fn load(path: &Path) -> (Entries, bool) {
    if let Some(entries) = load_from(path, VERSION) {
        return (entries, false);
    }
    let old: Option<HashMap<String, Entry6>> = load_from(path, VERSION_6);
    let is_old = old.is_some();
    (old.unwrap_or_default().into_iter().map(|(path, e)| (path, e.into())).collect(), is_old)
}

pub(crate) fn load_from<T: serde::de::DeserializeOwned>(path: &Path, version: &[u8]) -> Option<T> {
    postcard::from_bytes(load_body(&std::fs::read(path).ok()?, version)?).ok()
}

/// What is between the version and the sum, if both are right.
pub(crate) fn load_body<'a>(all: &'a [u8], version: &[u8]) -> Option<&'a [u8]> {
    let (body, sum) = all.strip_prefix(version)?.split_last_chunk()?;
    // After a power cut, parts of a file can be empty. Numbers read from those
    // could point anywhere.
    (xxh3_64(body) == u64::from_le_bytes(*sum)).then_some(body)
}

/// Logs that are gone have a file of their own.
struct Present<'a>(&'a Entries);

impl Serialize for Present<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let present = || self.0.iter().filter(|(_, e)| e.gone == Gone::No);
        let mut map = s.serialize_map(Some(present().count()))?;
        for (path, e) in present() {
            map.serialize_entry(path, e)?;
        }
        map.end()
    }
}

pub(crate) fn save(path: &Path, entries: &Entries) -> io::Result<()> {
    save_to(path, VERSION, &Present(entries))
}

pub(crate) fn save_to<T: Serialize>(path: &Path, version: &[u8], value: &T) -> io::Result<()> {
    // Piece by piece, because all of it can be many megabytes.
    save_with(path, version, |file| postcard::to_io(value, file).map_err(io::Error::other))
}

pub(crate) type Body = Summed<BufWriter<File>>;

/// Lets `write` fill the file, and puts it in place once it is whole.
pub(crate) fn save_with(path: &Path, version: &[u8], write: impl FnOnce(Body) -> io::Result<Body>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Another run may be reading. Give it either the old file or the new one.
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let all = || {
        let mut file = BufWriter::with_capacity(1 << 16, File::create(&temp)?);
        file.write_all(version)?;
        let mut summed = write(Summed { file, sum: Xxh3::new() })?;
        summed.file.write_all(&summed.sum.digest().to_le_bytes())?;
        // Or else the name could reach the disk before the content does.
        summed.file.into_inner()?.sync_all()?;
        std::fs::rename(&temp, path)
    };
    all().inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}
