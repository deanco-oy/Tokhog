use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, Metadata};
use std::hash::{BuildHasherDefault, Hasher};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use rayon::prelude::*;

use crate::cache::{self, Entries, Entry, Gone, Stamp};
use crate::event::{Event, FileData, hash};
use crate::events::{Change, Outline};
use crate::kept::{self, Sizes, until};
use crate::monitor::{Monitor, OneFile};
use crate::reach;
use crate::read;
use crate::sources::{self, Env, Format, State, Tool};

/// How much of a file to read before others get their turn.
const SLICE: u64 = 32 << 20;
/// How many files to hand to the threads at a time.
const BATCH: usize = 256;
/// With no more new logs than this at once, what is in them is added to the sums.
const FEW: usize = 32;
const SAVE_EVERY: Duration = Duration::from_secs(10);

pub struct Options {
    pub env: Env,
    pub tools: Vec<Tool>,
    /// Where to keep results between runs; `None` reads everything every time.
    pub cache: Option<PathBuf>,
    /// Where to keep what was read from logs that have been deleted since. `None`
    /// counts only the logs there are.
    pub kept: Option<PathBuf>,
    /// Read all logs again, whatever the cache holds.
    pub rebuild: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ScanStats {
    /// Whether any total can differ from the time before.
    pub changed: bool,
    pub files: usize,
    /// Files that were new or had changed.
    pub files_read: usize,
    pub bytes_read: u64,
    /// Lines that looked like usage but could not be understood.
    pub bad_lines: u64,
    /// Requests left out because another copy of them was counted.
    pub copies: usize,
    pub errors: Vec<String>,
}

/// What is counted from logs that are no longer there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deleted {
    pub logs: usize,
    pub tokens: u64,
}

/// How far a scan has come after a [`step`](Scanner::step).
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// Everything there was to read has been read. The next step looks again.
    pub finished: bool,
    /// Whether this step can have changed any total.
    pub changed: bool,
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// Tools whose totals are not complete yet.
    pub unfinished: Vec<Tool>,
    pub errors: Vec<String>,
}

/// Everything read so far. A program that stays open keeps one of these and
/// calls [`refresh`](Self::refresh) whenever it wants to catch up.
pub struct Scanner {
    options: Options,
    entries: Entries,
    /// Differs from what the cache file holds.
    unsaved: bool,
    /// What the cache file holds, to write only what is new.
    saved: Option<cache::Saved>,
    /// Logs that are no longer among the deleted ones, though their file says so.
    back: HashSet<String>,
    /// Deleted logs that must not count again.
    forgotten: HashSet<String>,
    /// Folders that did not answer at the last look. What is known of them stays.
    silent: Vec<PathBuf>,
    /// Why the file of deleted logs could not be read, if it could not.
    kept_problem: Option<String>,
    /// How many requests are copies; `None` until they have been looked for.
    copies: Option<usize>,
    /// What changed since then; `None` if that was too much to list.
    changes: Option<Changes>,
    /// What changed since someone last asked, all of it counting. `None` if
    /// everything has to be added up again.
    news: Option<Changes>,
    /// The ids and alternative ids of all requests, more or less.
    seen: Seen,
    /// Requests of which there is surely no copy, so that they can change without a
    /// look at all others. Only new ones: those change most.
    alone: IdSet,
    monitor: Arc<Monitor>,
    /// What the scan under way still has to read.
    queue: Option<VecDeque<Job>>,
}

/// Files with what changed in them.
pub(crate) type Changes = Vec<(String, Vec<Change>)>;

/// So that nothing piles up if nobody asks for the news.
const MOST_NEWS: usize = 1000;
/// The same for requests known to have no copy.
const MOST_ALONE: usize = 10_000;

struct Job {
    path: String,
    found: Found,
    /// Bytes still to be read.
    left: u64,
}

/// Which files come first.
#[derive(Clone, Copy)]
enum First {
    Newest,
    Largest,
}

struct Found {
    tool: Tool,
    path: PathBuf,
    format: Format,
    stamp: Stamp,
}

impl Scanner {
    /// Loads the cache but reads no logs yet: nothing counts before the first
    /// [`refresh`](Self::refresh).
    pub fn new(options: Options) -> Self {
        let (mut entries, saved, is_old) = options.cache.as_deref().map(cache::load).unwrap_or_default();
        if options.rebuild {
            // Not dropped: some of the logs may be gone by now.
            entries.values_mut().for_each(|e| e.reader = 0);
        }
        // One that cannot be read is put aside when there is something to write.
        let (kept, kept_problem) = match options.kept.as_deref().map(kept::load) {
            Some(Err(e)) => (Default::default(), Some(format!("{e}; use from deleted logs may be missing"))),
            Some(Ok(kept)) => (kept, None),
            None => Default::default(),
        };
        // The file of deleted logs keeps what it has of folders taken out, in case they
        // are added again.
        entries.retain(|path, e| !options.env.is_out(e.tool, path));
        let mut back = HashSet::new();
        for (path, mut e) in kept.entries {
            if options.env.is_out(e.tool, &path) {
                continue;
            }
            if let Some(known) = entries.get(&path) {
                let (cached, deleted) = (Sizes::of_entry(known), Sizes::of_entry(&e));
                if cached.has_all(&deleted) {
                    continue;
                }
                if !deleted.has_all(&cached) {
                    // Another log had this name after the cache was written.
                    back.insert(path.clone());
                    e.gone = Gone::New;
                    let name = until(&path, &e, |name| entries.contains_key(name) || kept.forgotten.contains(name));
                    entries.insert(name, e);
                    continue;
                }
            }
            entries.insert(path, e);
        }
        let unsaved = options.rebuild || is_old || !back.is_empty();
        Self {
            options,
            entries,
            unsaved,
            saved,
            back,
            forgotten: kept.forgotten,
            kept_problem,
            silent: vec![],
            copies: None,
            changes: Some(vec![]),
            news: None,
            seen: Seen::default(),
            alone: IdSet::default(),
            monitor: Arc::default(),
            queue: None,
        }
    }

    /// Lets another thread see how far a [`refresh`](Self::refresh) has come.
    pub fn monitor(&self) -> Arc<Monitor> {
        self.monitor.clone()
    }

    /// Reads what was added to the logs since the last time. When that takes
    /// long, the cache is saved in between, so that a run that is stopped early
    /// does not have to start over.
    pub fn refresh(&mut self) -> ScanStats {
        let mut stats = ScanStats::default();
        // A scan already under way may have missed what was written since.
        self.queue = None;
        self.look(First::Largest, &mut stats);
        let mut saved = Instant::now();
        while !self.advance(Instant::now() + Duration::from_secs(2), &mut stats) {
            if saved.elapsed() > SAVE_EVERY {
                // The save at the end reports what is wrong, if anything is.
                let _ = self.save();
                saved = Instant::now();
            }
        }
        stats.bad_lines = self.files().map(|e| u64::from(e.data.bad_lines)).sum();
        self.settle(&mut stats);
        stats
    }

    /// Does part of what [`refresh`](Self::refresh) does, the newest files
    /// first, and returns after about `budget`. What was read so far counts
    /// from then on, and [`save`](Self::save) keeps the place. Listing the
    /// folders, small files and compressed ones are never split, so a step can
    /// take longer.
    pub fn step(&mut self, budget: Duration) -> Progress {
        self.step_with(None, budget)
    }

    /// Like [`step`](Self::step), but when nothing is under way it looks only at
    /// these files, which some watcher saw changing. Asking the system about
    /// thousands of others is most of the work of a normal step. Watchers miss
    /// things, so take a normal step now and then too.
    pub fn step_for(&mut self, changed: &[PathBuf], budget: Duration) -> Progress {
        self.step_with(Some(changed), budget)
    }

    fn step_with(&mut self, only: Option<&[PathBuf]>, budget: Duration) -> Progress {
        let deadline = Instant::now() + budget;
        let mut stats = ScanStats::default();
        if self.queue.is_none() {
            match only.and_then(|paths| self.logs_among(paths)) {
                Some(found) => self.enqueue(found, First::Newest),
                None => self.look(First::Newest, &mut stats),
            }
        }
        let finished = self.advance(deadline, &mut stats);
        self.settle(&mut stats);
        let mut unfinished: Vec<Tool> = self.queue.iter().flatten().map(|j| j.found.tool).collect();
        unfinished.sort();
        unfinished.dedup();
        let status = self.monitor.status();
        Progress {
            finished,
            changed: stats.changed,
            done_bytes: status.bytes_done,
            total_bytes: status.bytes,
            unfinished,
            errors: stats.errors,
        }
    }

    /// Lists the files and queues those that are new or have changed.
    fn look(&mut self, first: First, stats: &mut ScanStats) {
        stats.errors.extend(self.kept_problem.clone());
        self.silent = self.silent_folders();
        stats.errors.extend(self.silent.iter().map(|f| format!("{}: this folder does not answer", f.display())));
        let found: Vec<(String, Found)> =
            self.find_files(&mut stats.errors).into_iter().map(|f| (key(&f.path), f)).collect();
        // Other entries belong to deleted files, or to tools not asked for.
        let paths: HashSet<&str> = found.iter().map(|(path, _)| path.as_str()).collect();
        let tools = &self.options.tools;
        let keeps = self.options.kept.is_some();
        let before = self.entries.len();
        let forgotten: HashSet<String> = self.forgotten.iter().map(|name| kept::same(name).to_owned()).collect();
        let silent = &self.silent;
        self.entries.retain(|path, e| {
            if silent.iter().any(|folder| Path::new(path).starts_with(folder)) {
                return true;
            }
            if !tools.contains(&e.tool) || e.gone != Gone::No || paths.contains(path.as_str()) {
                return true;
            }
            self.unsaved = true;
            // Not deleted, only no longer looked for: the person took its folder out.
            let file = Path::new(path);
            if self.options.env.is_out(e.tool, path) {
                return false;
            }
            if file.exists() && !e.tool.roots(&self.options.env).iter().any(|root| file.starts_with(root)) {
                return false;
            }
            e.gone = Gone::New;
            keeps && e.is_worth_keeping() && !forgotten.contains(kept::same(path))
        });
        if self.entries.len() < before {
            stats.changed = true;
            self.changes = None;
        }
        if !forgotten.is_empty() {
            // Those that are there again are not deleted.
            let there: HashSet<&str> = (found.iter().map(|(path, _)| kept::same(path)))
                .filter(|name| forgotten.contains(*name))
                .collect();
            let again: Vec<String> = self.forgotten.extract_if(|name| there.contains(kept::same(name))).collect();
            self.unsaved |= !again.is_empty();
            self.back.extend(again);
        }
        for (path, f) in &found {
            let Some(e) = self.entries.get_mut(path).filter(|e| e.gone != Gone::No) else { continue };
            if e.gone == Gone::New && e.stamp == f.stamp {
                e.gone = Gone::No;
                continue;
            }
            // The same log again, or another in its place. Either way it is read
            // anew, and what both have counts once.
            let Some(mut e) = self.entries.remove(path) else { continue };
            if e.gone == Gone::Kept {
                self.back.insert(path.clone());
                e.gone = Gone::New;
            }
            let name = until(path, &e, |name| self.entries.contains_key(name) || self.forgotten.contains(name));
            self.entries.insert(name, e);
            self.unsaved = true;
            stats.changed = true;
            self.changes = None;
        }
        stats.files = found.len();
        self.enqueue(found, first);
    }

    /// The known logs that changed within this time, and all databases, whose own
    /// time says little. Those are the ones that a tool may have open.
    pub fn maybe_open(&self, within: Duration) -> Vec<PathBuf> {
        let now = UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos() as i64);
        let since = now.saturating_sub(within.as_nanos() as i64);
        (self.entries.iter())
            .filter(|(_, e)| e.gone == Gone::No && self.options.tools.contains(&e.tool))
            .map(|(path, e)| (Path::new(path), e))
            .filter(|(path, e)| {
                e.stamp.modified_ns >= since || e.tool.format(path) == Some(Format::Sqlite)
            })
            .map(|(path, _)| path.to_owned())
            .collect()
    }

    /// The known logs among these files. `None` if there may be new ones.
    fn logs_among(&self, paths: &[PathBuf]) -> Option<Vec<(String, Found)>> {
        let roots: Vec<(Tool, PathBuf)> = (self.options.tools.iter())
            .flat_map(|&t| t.roots(&self.options.env).into_iter().map(move |r| (t, r)))
            .collect();
        let mut found: Vec<(String, Found)> = vec![];
        for path in paths {
            let name = key(path);
            // SQLite's helper files stand for the database.
            let name = name.strip_suffix("-wal").or_else(|| name.strip_suffix("-shm")).unwrap_or(&name);
            if found.iter().any(|f| f.0 == name) {
                continue;
            }
            let path = PathBuf::from(name);
            let mut tools = roots.iter().filter(|(_, root)| path.starts_with(root)).map(|r| r.0).peekable();
            // Vibe's logs also depend on files beside them.
            if tools.peek().is_none() || path.is_dir() || tools.clone().any(|t| t == Tool::Vibe) {
                return None;
            }
            match self.entries.get(name) {
                Some(e) if e.gone != Gone::No => return None,
                Some(e) => {
                    let format = e.tool.format(&path)?;
                    found.push((name.to_owned(), look((e.tool, path, format))?));
                }
                None => {
                    let mut formats = tools.filter_map(|t| Some((t, t.format(&path)?)));
                    match (formats.next(), formats.next()) {
                        (None, _) => {} // Some other file of the tool.
                        (Some((tool, format)), None) if self.is_plainly_new(tool, name, &path) => {
                            found.push((name.to_owned(), look((tool, path, format))?));
                        }
                        _ => return None,
                    }
                }
            }
        }
        Some(found)
    }

    /// Whether a look at everything would do no more with this unknown log than read it.
    fn is_plainly_new(&self, tool: Tool, name: &str, path: &Path) -> bool {
        // Those are not looked for in all folders.
        if matches!(tool, Tool::OpenCode | Tool::Mimo | Tool::Hermes) {
            return false;
        }
        if self.forgotten.iter().any(|gone| kept::same(gone) == kept::same(name)) {
            return false;
        }
        let roots = tool.roots(&self.options.env);
        let Some(root) = roots.iter().find(|root| path.starts_with(root)) else { return false };
        // `walk` does not follow links to folders, but a watcher may.
        (path.ancestors().skip(1).take_while(|dir| dir != root))
            .all(|dir| fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()))
    }

    fn enqueue(&mut self, found: Vec<(String, Found)>, first: First) {
        let mut jobs: Vec<Job> = found
            .into_iter()
            .filter_map(|(path, found)| {
                let old = self.entries.get(&path).filter(|e| e.tool == found.tool);
                let is_stale = old.is_some_and(Entry::is_stale);
                if !is_stale && old.is_some_and(|e| e.stamp == found.stamp) {
                    return None;
                }
                let size = found.stamp.size;
                let left = size.checked_sub(old.map_or(0, |e| if is_stale { 0 } else { e.offset })).unwrap_or(size);
                Some(Job { path, found, left })
            })
            .collect();
        match first {
            First::Newest => jobs.sort_by_key(|j| std::cmp::Reverse(j.found.stamp.modified_ns)),
            // So that no thread is left with a large one at the end.
            First::Largest => jobs.sort_by_key(|j| std::cmp::Reverse(j.left)),
        }
        self.monitor.start(jobs.len(), jobs.iter().map(|j| j.left).sum());
        self.queue = Some(jobs.into());
    }

    /// Reads until the deadline; returns whether everything is read.
    fn advance(&mut self, deadline: Instant, stats: &mut ScanStats) -> bool {
        let Some(mut queue) = self.queue.take() else { return true };
        let monitor = self.monitor.clone();
        let keeps = self.options.kept.is_some();
        // At the start, or after much happened, everything is added up anyway.
        let lists_new = self.copies.is_some() && queue.len() <= FEW;
        let run = |(i, (mut job, old)): (usize, (Job, Option<Entry>))| {
            // The first always runs, so that every step gets somewhere.
            if i > 0 && Instant::now() >= deadline {
                return (job, Err(old));
            }
            let file = monitor.file(job.found.tool, &job.found.path, job.left);
            let outcome = update(&job.found, old, &file, deadline, keeps, lists_new);
            job.left = file.end(outcome.finished);
            (job, Ok(outcome))
        };
        while !queue.is_empty() {
            let batch: Vec<(Job, Option<Entry>)> = queue
                .drain(..queue.len().min(BATCH))
                .map(|job| {
                    let old = self.entries.remove(&job.path).filter(|e| e.tool == job.found.tool);
                    (job, old)
                })
                .collect();
            // Usually one file grew, and then other threads would only cost time.
            let done: Vec<(Job, Result<Outcome, Option<Entry>>)> = if batch.len() == 1 {
                batch.into_iter().enumerate().map(run).collect()
            } else {
                batch.into_par_iter().enumerate().with_max_len(1).map(run).collect()
            };
            let mut waiting = vec![];
            for (job, result) in done {
                let outcome = match result {
                    Ok(outcome) => outcome,
                    Err(old) => {
                        if let Some(entry) = old {
                            self.entries.insert(job.path.clone(), entry);
                        }
                        waiting.push(job);
                        continue;
                    }
                };
                self.unsaved = true;
                stats.files_read += usize::from(outcome.read && outcome.finished);
                stats.changed |= outcome.changed;
                stats.bytes_read += outcome.bytes;
                if let Some(e) = outcome.error {
                    stats.errors.push(format!("{}: {e}", job.path));
                }
                if outcome.changed {
                    match (&mut self.changes, outcome.changes) {
                        (Some(all), Some(new)) => all.push((job.path.clone(), new)),
                        _ => self.changes = None,
                    }
                }
                if let Some(entry) = outcome.entry {
                    self.entries.insert(job.path.clone(), entry);
                }
                if !outcome.finished {
                    queue.push_back(job);
                }
            }
            for job in waiting.into_iter().rev() {
                queue.push_front(job);
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        if queue.is_empty() {
            return true;
        }
        self.queue = Some(queue);
        false
    }

    /// Decides anew which requests are copies, if any total can have changed.
    /// Most writes to a log are not usage. Then the sums still hold.
    fn settle(&mut self, stats: &mut ScanStats) {
        self.unsaved |= stats.changed;
        let first = self.copies.is_none();
        let copies = self.copies;
        stats.copies = match copies {
            Some(n) if !stats.changed || self.count_changes() => n,
            _ => {
                self.news = None;
                self.alone.clear();
                self.seen = Seen::new(self.entries.values());
                let copies = mark_copies(&mut self.wanted());
                copies - self.drop_moved()
            }
        };
        self.changes = Some(vec![]);
        stats.changed |= first;
        self.copies = Some(stats.copies);
    }

    /// Forgets deleted logs of which other logs have every request: they were
    /// moved. Returns how many requests they had.
    ///
    /// Not for tools with added folders. What has the requests now may be in one of
    /// those, and would take them along when the person takes the folder out.
    fn drop_moved(&mut self) -> usize {
        let mut dropped = 0;
        let tools = &self.options.tools;
        let folders = &self.options.env.folders;
        self.entries.retain(|path, e| {
            let is_moved = e.gone != Gone::No
                && tools.contains(&e.tool)
                && !e.counts.contains(&true)
                && !folders.iter().any(|f| f.0 == e.tool);
            if is_moved {
                dropped += e.counts.len();
                self.unsaved = true;
                if e.gone == Gone::Kept {
                    self.back.insert(path.clone());
                }
            }
            !is_moved
        });
        dropped
    }

    /// Logs of the chosen tools that are gone but still count.
    pub fn deleted(&self) -> Deleted {
        let mut sum = Deleted::default();
        for e in self.files().filter(|e| e.gone != Gone::No) {
            sum.logs += 1;
            sum.tokens += e.events().map(|e| e.tokens.total()).sum::<u64>();
        }
        sum
    }

    /// Stops counting logs of the chosen tools that are gone. This cannot be undone.
    pub fn forget_deleted(&mut self) -> io::Result<()> {
        let tools = &self.options.tools;
        if let Some(path) = &self.options.kept {
            let gone = self.entries.iter().filter(|(_, e)| e.gone != Gone::No && tools.contains(&e.tool));
            self.forgotten.extend(gone.map(|(path, _)| path.clone()));
            kept::forget(path, &mut self.forgotten, tools)?;
        }
        self.entries.retain(|_, e| e.gone == Gone::No || !tools.contains(&e.tool));
        self.back.retain(|name| !self.forgotten.contains(name));
        self.unsaved = true;
        self.copies = None;
        self.changes = None;
        self.settle(&mut ScanStats::default());
        self.save()
    }

    /// Lets what changed count, if none of it is or was a copy or has one. That
    /// is nearly always so, and much quicker to find out than all copies.
    fn count_changes(&mut self) -> bool {
        let Some(changes) = self.changes.take() else { return false };
        for (path, changed) in &changes {
            let Some(entry) = self.entries.get(path) else { return false };
            let mut ids = IdSet::default();
            for c in changed {
                if !ids.insert(c.new.id) || c.old.is_some() && entry.counts.get(c.at) != Some(&true) {
                    return false;
                }
            }
            // Whether any with this alternative id may be a copy, and how many are new.
            let mut alts: HashMap<u64, (bool, usize)> = HashMap::new();
            // Of the others, nothing that tells copies apart has changed.
            let is_open = |c: &&Change| {
                !c.old.as_ref().is_some_and(|old| {
                    (old.id, old.alt, old.maybe_copy) == (c.new.id, c.new.alt, c.new.maybe_copy)
                        && self.alone.contains(&old.id)
                })
            };
            ids.clear();
            for c in changed.iter().filter(is_open) {
                for (e, n) in c.old.iter().map(|e| (e, 0)).chain([(&c.new, 1)]) {
                    ids.insert(e.id);
                    if e.alt != 0 {
                        let alt = alts.entry(e.alt).or_default();
                        *alt = (alt.0 | e.maybe_copy, alt.1 + n);
                    }
                }
            }
            if alts.values().any(|&(maybe_copy, n)| maybe_copy && n > 1) {
                return false;
            }
            let is_known = ids.iter().chain(alts.keys()).any(|&id| self.seen.may_have(id));
            ids.iter().chain(alts.keys()).for_each(|&id| self.seen.add(id));
            if self.alone.len() > MOST_ALONE {
                self.alone.clear();
            }
            // If one has a copy after all, everything is looked at and this forgotten.
            self.alone.extend(&ids);
            if !is_known {
                continue; // Mostly so. No need to look at every request.
            }
            let places: HashSet<usize> = changed.iter().map(|c| c.at).collect();
            for (other, f) in &self.entries {
                for (i, e) in f.data.events.iter().enumerate() {
                    let same = ids.contains(&e.id)
                        || e.alt != 0 && alts.get(&e.alt).is_some_and(|&(maybe_copy, _)| maybe_copy || e.maybe_copy);
                    if same && !(other == path && places.contains(&i)) {
                        return false;
                    }
                }
            }
        }
        for (path, _) in &changes {
            if let Some(e) = self.entries.get_mut(path) {
                e.counts.resize(e.data.events.len(), true);
            }
        }
        if let Some(news) = &mut self.news {
            news.extend(changes);
            if news.iter().map(|n| n.1.len()).sum::<usize>() > MOST_NEWS {
                self.news = None;
            }
        }
        true
    }

    /// What changed since the last call. `None` if everything has to be added up
    /// again.
    pub(crate) fn news(&mut self) -> Option<Changes> {
        self.news.replace(vec![])
    }

    pub(crate) fn much_is_new(&self) -> bool {
        self.news.is_none()
    }

    pub(crate) fn file(&self, path: &str) -> Option<&Entry> {
        self.entries.get(path).filter(|e| self.options.tools.contains(&e.tool))
    }

    /// Makes what the cache held count, before anything is read.
    pub(crate) fn count_saved(&mut self) {
        mark_copies(&mut self.wanted());
    }

    /// Writes the cache file if there is anything new to keep.
    pub fn save(&mut self) -> io::Result<()> {
        if self.unsaved {
            // First, because the cache then leaves out what is gone.
            self.save_kept()?;
            if let Some(path) = &self.options.cache {
                cache::save(path, &self.entries, &mut self.saved)?;
            }
        }
        self.unsaved = false;
        Ok(())
    }

    fn save_kept(&mut self) -> io::Result<()> {
        let Some(path) = &self.options.kept else { return Ok(()) };
        let new: Vec<(&String, &Entry)> = self.entries.iter().filter(|(_, e)| e.gone == Gone::New).collect();
        if new.is_empty() && self.back.is_empty() {
            return Ok(());
        }
        let known: Vec<(&String, &Entry)> = self.entries.iter().filter(|(_, e)| e.gone == Gone::Kept).collect();
        let forgotten = kept::update(path, &new, &known, &self.back)?;
        self.back.clear();
        if !forgotten.is_empty() {
            // `forget-deleted` ran beside this one.
            self.entries.retain(|path, e| e.gone == Gone::No || !forgotten.contains(path));
            self.forgotten.extend(forgotten);
            self.copies = None;
            self.changes = None;
        }
        for e in self.entries.values_mut().filter(|e| e.gone == Gone::New) {
            e.gone = Gone::Kept;
        }
        Ok(())
    }

    pub(crate) fn home(&self) -> PathBuf {
        self.options.env.home.clone()
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values().filter(|e| self.options.tools.contains(&e.tool))
    }

    /// The files of the chosen tools in a fixed order, so that equal copies
    /// always settle the same way.
    fn wanted(&mut self) -> Vec<&mut Entry> {
        let tools = &self.options.tools;
        let mut list: Vec<(&String, &mut Entry)> =
            self.entries.iter_mut().filter(|(_, e)| tools.contains(&e.tool)).collect();
        // Of two equal copies the one that is still there counts.
        list.sort_by(|a, b| (a.1.gone != Gone::No, a.0).cmp(&(b.1.gone != Gone::No, b.0)));
        list.into_iter().map(|(_, e)| e).collect()
    }

    fn silent_folders(&self) -> Vec<PathBuf> {
        let env = &self.options.env;
        let mut all: Vec<PathBuf> = self.options.tools.iter().flat_map(|t| t.roots(env)).collect();
        all.sort();
        all.dedup();
        all.retain(|root| !reach::answers(root, env));
        all
    }

    fn find_files(&self, errors: &mut Vec<String>) -> Vec<Found> {
        let mut found: Vec<(Tool, PathBuf, Format)> = vec![];
        for &tool in &self.options.tools {
            self.monitor.listing(tool);
            let mut roots = tool.roots(&self.options.env);
            roots.sort();
            roots.dedup();
            for root in roots.into_iter().filter(|r| !self.silent.contains(r)) {
                // These folders also hold large unrelated trees.
                if matches!(tool, Tool::OpenCode | Tool::Mimo) {
                    walk(tool, &root, 1, &mut found, errors);
                    walk(tool, &root.join("storage/message"), usize::MAX, &mut found, errors);
                } else if tool == Tool::Hermes {
                    walk(tool, &root, 1, &mut found, errors);
                    walk(tool, &root.join("profiles"), 2, &mut found, errors);
                } else {
                    walk(tool, &root, usize::MAX, &mut found, errors);
                }
            }
        }
        if !self.options.env.folders.is_empty() {
            // One added may lie around another, or be one of another tool.
            let mut places: HashMap<PathBuf, usize> = HashMap::new();
            let mut each: Vec<Vec<(Tool, PathBuf, Format)>> = vec![];
            for one in found {
                match places.get(&one.1) {
                    Some(&i) if each[i].iter().any(|other| other.0 == one.0) => {}
                    Some(&i) => each[i].push(one),
                    None => {
                        places.insert(one.1.clone(), each.len());
                        each.push(vec![one]);
                    }
                }
            }
            found = each.into_par_iter().filter_map(|tools| self.whose(tools)).collect();
        }
        // One by one this takes long when a virus scanner looks at every file.
        found.into_par_iter().filter_map(look).collect()
    }

    /// Decides whose log it is that several tools would read.
    fn whose(&self, mut tools: Vec<(Tool, PathBuf, Format)>) -> Option<(Tool, PathBuf, Format)> {
        if tools.len() < 2 {
            return tools.pop();
        }
        let env = &self.options.env;
        let is_usual = |(tool, path, _): &(Tool, PathBuf, Format)| {
            tool.usual_roots(env).iter().any(|root| path.starts_with(root))
        };
        let known = self.entries.get(&key(&tools[0].1)).filter(|e| !e.data.events.is_empty()).map(|e| e.tool);
        let i = (tools.iter().position(is_usual))
            .or_else(|| tools.iter().position(|t| Some(t.0) == known))
            .or_else(|| tools.iter().position(|t| t.2 == Format::Lines && has_usage(t.0, &t.1)))
            .unwrap_or(0);
        Some(tools.swap_remove(i))
    }
}

/// Whether the beginning of this log means something to this tool.
fn has_usage(tool: Tool, path: &Path) -> bool {
    let Ok(file) = File::open(path) else { return false };
    let (mut state, mut data) = (State::new(tool), FileData::default());
    let _ = read::lines(file.take(4 << 20), tool.filter(), false, |line| {
        sources::line(tool, &mut state, path, line, &mut data);
    });
    !data.events.is_empty()
}

fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn walk(tool: Tool, dir: &Path, depth: usize, found: &mut Vec<(Tool, PathBuf, Format)>, errors: &mut Vec<String>) {
    let list = match fs::read_dir(dir) {
        Ok(list) => list,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => return errors.push(format!("{}: {e}", dir.display())),
    };
    for item in list.flatten() {
        let Ok(kind) = item.file_type() else { continue };
        let path = item.path();
        if kind.is_dir() {
            if depth > 1 {
                walk(tool, &path, depth - 1, found, errors);
            }
        } else if let Some(format) = tool.format(&path) {
            found.push((tool, path, format));
        }
    }
}

/// Follows links to files; `walk` does not follow those to folders, as they
/// could go in circles.
fn look((tool, path, format): (Tool, PathBuf, Format)) -> Option<Found> {
    // Not from the folder listing: on Windows that can lag behind while a tool
    // keeps its log open, however old the listing says the file is.
    let meta = fs::metadata(&path).ok().filter(Metadata::is_file)?;
    let mut stamp = stamp(&meta);
    if format == Format::Sqlite {
        stamp.beside = beside(&path);
    } else if tool == Tool::Vibe {
        stamp.beside = sources::vibe::beside(&path)
            .iter()
            .fold(0, |h, p| hash(&[&h.to_le_bytes(), &changed(p).to_le_bytes()]));
    }
    Some(Found { tool, path, format, stamp })
}

fn stamp(meta: &Metadata) -> Stamp {
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64);
    Stamp { size: meta.len(), modified_ns, beside: 0 }
}

fn beside(path: &Path) -> u64 {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    changed(Path::new(&wal))
}

/// A number that differs after the file did; 0 if there is none.
fn changed(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| {
        let s = stamp(&m);
        hash(&[&s.size.to_le_bytes(), &s.modified_ns.to_le_bytes()])
    })
}

struct Outcome {
    entry: Option<Entry>,
    read: bool,
    /// Its requests may differ from before.
    changed: bool,
    /// What changed, if that can be told.
    changes: Option<Vec<Change>>,
    bytes: u64,
    /// Nothing is left for another turn.
    finished: bool,
    error: Option<String>,
}

fn update(f: &Found, mut old: Option<Entry>, file: &OneFile, deadline: Instant, keeps: bool, lists_new: bool) -> Outcome {
    if let Err(e) = File::open(&f.path) {
        if e.kind() == io::ErrorKind::NotFound {
            return gone(old, keeps);
        }
        // Locked for the moment, perhaps. Keep what is known.
        let error = Some(e.to_string());
        return Outcome { entry: old, read: true, changed: false, changes: None, bytes: 0, finished: true, error };
    }
    let before = old.as_mut().map(Before::of);
    let mut outcome = read(f, old, file, deadline, keeps);
    if let Some(e) = &mut outcome.entry {
        e.data.pack();
    }
    outcome.changed = match (&mut outcome.entry, before) {
        (Some(e), Some(before)) => {
            let moved = before.moved(e);
            let changed = moved || e.data.events.fingerprint() != before.outline.print;
            // In a file read anew, the numbers of texts can mean something else.
            if changed && e.grown && !moved {
                outcome.changes = e.data.events.changes_since(&before.outline);
            }
            e.counts = before.counts;
            changed
        }
        (Some(e), None) => {
            if lists_new {
                outcome.changes = e.data.events.changes_since(&Outline::default());
            }
            !e.data.events.is_empty()
        }
        (None, None) => false,
        _ => true,
    };
    outcome
}

/// What is needed to tell what reading on changed in a file.
struct Before {
    outline: Outline,
    counts: Vec<bool>,
    folders: usize,
}

impl Before {
    fn of(e: &mut Entry) -> Self {
        e.grown = true;
        let counts = std::mem::take(&mut e.counts);
        Self { outline: e.data.events.outline(), counts, folders: e.data.folders.len() }
    }

    /// Whether the folder of a session with older events became known only now.
    fn moved(&self, e: &Entry) -> bool {
        let new: HashSet<u32> = e.data.folders.iter().skip(self.folders).map(|f| f.0).collect();
        !new.is_empty() && e.data.events.iter().take(self.outline.len).any(|e| new.contains(&e.session))
    }
}

/// What reading a file came to.
struct Got {
    /// What is known of it now. After an error, at least what was known before.
    entry: Option<Entry>,
    bytes: u64,
    finished: bool,
    error: Option<io::Error>,
}

fn read(f: &Found, old: Option<Entry>, file: &OneFile, deadline: Instant, keeps: bool) -> Outcome {
    let Got { entry, bytes, finished, error } = match f.format {
        Format::Lines => read_lines(f, old, file),
        Format::ZstdLines => read_zstd(f, old, file),
        Format::Whole => read_whole(f, old),
        Format::Sqlite => read_database(f, old, file, deadline),
    };
    match error {
        Some(e) if e.kind() == io::ErrorKind::NotFound => gone(entry, keeps),
        error => {
            let error = error.map(|e| e.to_string());
            Outcome { entry, read: true, changed: true, changes: None, bytes, finished, error }
        }
    }
}

/// Deleted between listing and reading: nothing to report.
fn gone(old: Option<Entry>, keeps: bool) -> Outcome {
    let known = old.is_some();
    let entry = old.filter(|e| keeps && e.is_worth_keeping()).map(|e| Entry { gone: Gone::New, ..e });
    let changed = known && entry.is_none();
    Outcome { entry, read: false, changed, changes: None, bytes: 0, finished: true, error: None }
}

/// How long a file has to lie untouched before nobody can be writing it.
const SETTLED: Duration = Duration::from_secs(60);

/// Keeps what is known of a file that is half written, perhaps, until it can be read
/// again. Its old stamp makes the next look try that, unless the file lies like this
/// for a while: then only a change is worth another try.
fn still(mut old: Entry, f: &Found) -> Entry {
    let now = UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos() as i64);
    if now.saturating_sub(f.stamp.modified_ns) > SETTLED.as_nanos() as i64 {
        old.stamp = f.stamp;
        old.reader = f.tool.reader();
    }
    old
}

fn read_whole(f: &Found, old: Option<Entry>) -> Got {
    // They are a few megabytes at most, and all of one is held in memory.
    let text =
        if f.stamp.size > 256 << 20 { Err(io::Error::other("too large to be a log")) } else { fs::read(&f.path) };
    let text = match text {
        Ok(text) => text,
        Err(e) => {
            return Got { entry: old, bytes: 0, finished: true, error: Some(e) };
        }
    };
    let mut e = blank(f);
    let is_whole = sources::whole(f.tool, &f.path, &text, &mut e.data);
    let entry = match old {
        Some(old) if !is_whole => still(old, f),
        _ => e,
    };
    Got { entry: Some(entry), bytes: text.len() as u64, finished: true, error: None }
}

fn read_database(f: &Found, old: Option<Entry>, file: &OneFile, deadline: Instant) -> Got {
    let (known, fallback) = if old.as_ref().is_some_and(Entry::is_stale) { (None, old) } else { (old, None) };
    let mut fallback = fallback;
    let mut e = known.unwrap_or_else(|| again(f, &mut fallback));
    match sources::database(f.tool, &f.path, &mut e.state, &mut e.data, file, deadline) {
        Ok(finished) => {
            e.grown &= !f.tool.renumbers();
            e.stamp = if finished { f.stamp } else { Stamp::default() };
            let bytes = if finished { f.stamp.size } else { 0 };
            Got { entry: Some(e), bytes, finished, error: None }
        }
        // Busy or damaged. Keep what is known and look again next time.
        Err(error) => Got {
            entry: Some(as_it_was(e, fallback)),
            bytes: f.stamp.size,
            finished: true,
            error: Some(io::Error::other(error.to_string())),
        },
    }
}

/// A new entry for a log that has to be read from its beginning. Of some tools it goes
/// on with what `old` knew.
fn again(f: &Found, old: &mut Option<Entry>) -> Entry {
    let mut e = blank(f);
    if let Some(old) = old.as_mut().filter(|_| f.tool.takes_out()) {
        e.data = std::mem::take(&mut old.data);
        e.data.bad_lines = 0;
    }
    e
}

/// What to keep when that failed.
fn as_it_was(e: Entry, old: Option<Entry>) -> Entry {
    match old {
        Some(old) if old.tool.takes_out() => Entry { data: e.data, ..old },
        Some(old) => old,
        None => e,
    }
}

fn blank(f: &Found) -> Entry {
    let stamp = if f.format == Format::Sqlite { Stamp::default() } else { f.stamp };
    Entry {
        tool: f.tool,
        reader: f.tool.reader(),
        stamp,
        offset: 0,
        mark: 0,
        state: State::new(f.tool),
        data: FileData::default(),
        counts: vec![],
        grown: false,
        gone: Gone::No,
    }
}

/// Reads at most about one slice, going on from where `old` ended.
fn read_lines(f: &Found, old: Option<Entry>, progress: &OneFile) -> Got {
    let grew = old.as_ref().is_some_and(|e| {
        // What Cursor's servers told can be corrected in the middle.
        f.tool != Tool::Cursor
            && !e.is_stale()
            && f.stamp.size > e.stamp.size
            && File::open(&f.path).and_then(|mut file| read::mark(&mut file, e.offset)).is_ok_and(|m| m == e.mark)
    });
    let (known, mut fallback) = if grew { (old, None) } else { (None, old) };
    let mut e = known.unwrap_or_else(|| again(f, &mut fallback));
    let left = f.stamp.size.saturating_sub(e.offset);
    let mut limit = SLICE;
    loop {
        // What was added after the listing is welcome too.
        let to_end = limit >= left;
        let (used, result) = match read::open_at(&f.path, e.offset) {
            Ok(file) => {
                let file = file.take(if to_end { u64::MAX } else { limit });
                read::lines(progress.count(file), f.tool.filter(), to_end, |line| {
                    sources::line(f.tool, &mut e.state, &f.path, line, &mut e.data);
                })
            }
            Err(error) => (0, Err(error)),
        };
        if used == 0 && !to_end && result.is_ok() {
            limit *= 4; // A single line longer than that.
            continue;
        }
        e.offset += used;
        let mark = File::open(&f.path).and_then(|mut file| read::mark(&mut file, e.offset));
        // Without the right mark the next look starts at the beginning, so that no
        // line counts twice.
        e.mark = mark.as_ref().map_or(0, |&m| m);
        let error = result.err().or(mark.err());
        // Until the end is reached, any size beyond the offset is news.
        let is_done = to_end && error.is_none();
        e.stamp = if is_done { f.stamp } else { Stamp { size: e.offset, ..Stamp::default() } };
        let entry = match error {
            Some(_) if fallback.is_some() => Some(as_it_was(e, fallback)),
            Some(_) if e.offset == 0 => None,
            _ => Some(e),
        };
        return Got { entry, bytes: used, finished: to_end || error.is_some(), error };
    }
}

fn read_zstd(f: &Found, old: Option<Entry>, progress: &OneFile) -> Got {
    let mut e = blank(f);
    let file = match File::open(&f.path) {
        Ok(file) => io::BufReader::new(progress.count(file)),
        Err(error) => {
            return Got { entry: old, bytes: 0, finished: true, error: Some(error) };
        }
    };
    let mut text = read::Unzstd::new(file);
    let (bytes, result) = read::lines(&mut text, f.tool.filter(), true, |line| {
        sources::line(f.tool, &mut e.state, &f.path, line, &mut e.data);
    });
    // The end is missing or cannot be read: what is known may be the longer part.
    let is_part = text.cut || result.is_err();
    let entry = match old {
        Some(old) if is_part && old.data.events.len() > e.data.events.len() => {
            Some(if result.is_err() { old } else { still(old, f) })
        }
        None if result.is_err() && e.data.events.is_empty() => None,
        _ => Some(e),
    };
    Got { entry, bytes, finished: true, error: result.err() }
}

/// Tells for sure that an id is new, and wrongly that it is known now and then.
/// Takes a byte for each instead of the many of a real set.
#[derive(Default)]
struct Seen(Vec<u64>);

impl Seen {
    fn new<'a>(entries: impl Iterator<Item = &'a Entry> + Clone) -> Self {
        let events: usize = entries.clone().map(|e| e.data.events.len()).sum();
        let mut seen = Self(vec![0; (events / 4).next_power_of_two().max(1024)]);
        for e in entries.flat_map(|e| e.data.events.iter()) {
            seen.add(e.id);
            if e.alt != 0 {
                seen.add(e.alt);
            }
        }
        seen
    }

    /// Two bits for each id, as `(word, bit)`.
    fn bits(&self, id: u64) -> [(usize, u64); 2] {
        [id, id >> 32].map(|n| ((n >> 6) as usize % self.0.len(), 1 << (n % 64)))
    }

    fn add(&mut self, id: u64) {
        for (word, bit) in self.bits(id) {
            self.0[word] |= bit;
        }
    }

    fn may_have(&self, id: u64) -> bool {
        self.bits(id).iter().all(|&(word, bit)| self.0[word] & bit != 0)
    }
}

/// Ids are hashes already, so hashing them again would be a waste.
#[derive(Default)]
struct AsIs(u64);

impl Hasher for AsIs {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("only used for u64")
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

type IdMap<V> = HashMap<u64, V, BuildHasherDefault<AsIs>>;
type IdSet = HashSet<u64, BuildHasherDefault<AsIs>>;

/// The copy of a request that counts so far.
#[derive(Clone, Copy)]
struct Best {
    /// Number of the file, and of the request in it.
    at: (u32, u32),
    tokens: u64,
}

/// Decides for every request whether it counts; returns how many do not.
fn mark_copies(files: &mut [&mut Entry]) -> usize {
    for f in files.iter_mut() {
        f.counts.clear();
        f.counts.shrink_to(f.data.events.len());
        f.counts.resize(f.data.events.len(), true);
    }
    mark_codex_replays(files);
    mark_side_copies(files);

    // Most requests have no copy. Finding those that do first takes far less
    // memory than a map of all.
    let mut ids: Vec<u64> = Vec::with_capacity(files.iter().map(|f| f.counts.len()).sum());
    for f in files.iter() {
        ids.extend(f.events().map(|e| e.id));
    }
    ids.sort_unstable();
    let twice: IdSet = ids.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0]).collect();
    drop(ids);

    let mut best: IdMap<Best> = IdMap::default();
    let mut lost: Vec<(u32, u32)> = vec![];
    for (i, f) in (0u32..).zip(files.iter()) {
        if twice.is_empty() {
            break;
        }
        for (j, e) in (0u32..).zip(f.data.events.iter()) {
            if !f.counts[j as usize] || !twice.contains(&e.id) {
                continue;
            }
            let new = Best { at: (i, j), tokens: e.tokens.total() };
            best.entry(e.id)
                .and_modify(|kept| {
                    let worse = if new.tokens > kept.tokens { std::mem::replace(kept, new) } else { new };
                    lost.push(worse.at);
                })
                .or_insert(new);
        }
    }
    for (i, j) in lost {
        files[i as usize].counts[j as usize] = false;
    }
    files.iter().flat_map(|f| &f.counts).filter(|c| !**c).count()
}

/// A forked Codex thread begins with its parent's lines. As long as its token
/// counts are found in the parent too, they are the parent's.
fn mark_codex_replays(files: &mut [&mut Entry]) {
    let mut threads: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        if let State::Codex(s) = &f.state {
            threads.entry(&s.thread).or_default().push(i);
        }
    }
    // Many forks can share a parent.
    let mut counts: HashMap<&str, IdSet> = HashMap::new();
    let mut copied: Vec<(usize, IdSet)> = vec![];
    for (i, f) in files.iter().enumerate() {
        let State::Codex(s) = &f.state else { continue };
        let Some((parent, own)) = s.parent.as_deref().and_then(|p| Some((p, threads.get(p)?))) else {
            continue;
        };
        let known = counts
            .entry(parent)
            .or_insert_with(|| own.iter().flat_map(|&p| files[p].data.events.iter()).map(|e| e.alt).collect());
        let start: IdSet = f
            .data
            .events
            .iter()
            .filter(|e| e.alt != 0)
            .take_while(|e| e.maybe_copy && known.contains(&e.alt))
            .map(|e| e.alt)
            .collect();
        copied.push((i, start));
    }
    for (i, start) in copied {
        uncount(files[i], |e| e.maybe_copy && start.contains(&e.alt));
    }
}

/// A side conversation in Claude Code repeats its parent's answers under new
/// request ids. The message id stays the same.
fn mark_side_copies(files: &mut [&mut Entry]) {
    let claude = |f: &&&mut Entry| f.tool == Tool::Claude;
    let answers = |side: bool| {
        files
            .iter()
            .filter(claude)
            .flat_map(|f| f.data.events.iter())
            .filter(move |e| e.maybe_copy == side)
            .map(|e| e.alt)
    };
    let side: IdSet = answers(true).collect();
    let main: IdSet = answers(false).filter(|alt| side.contains(alt)).collect();
    if main.is_empty() {
        return;
    }
    for f in files.iter_mut().filter(|f| f.tool == Tool::Claude) {
        uncount(f, |e| e.maybe_copy && main.contains(&e.alt));
    }
}

fn uncount(f: &mut Entry, is_copy: impl Fn(&Event) -> bool) {
    for (e, counts) in f.data.events.iter().zip(&mut f.counts) {
        *counts &= !is_copy(&e);
    }
}
