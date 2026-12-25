//! Keeps the counter up to date on its own thread, away from drawing.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use jiff::{Timestamp, ToSpan, Zoned, civil::Date};
use notify::event::ModifyKind;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokhog_core::{
    Answer, CommandCodePlan, Env, Filter, GroupBy, Limit, Live, Session, Snapshot, Story, Tool,
    WhatIf,
};

/// Logs often grow many times a second. Count them together, and less often
/// where a look takes long, so that it stays near a twentieth of one core.
fn gather(took: Duration) -> Duration {
    (took * 20).clamp(Duration::from_secs(2), Duration::from_secs(15))
}

/// Looks without being told too, because the system can miss a change.
fn look(took: Duration) -> Duration {
    let least = if TELLS_LATE { 10 } else { 30 };
    (took * 100).clamp(Duration::from_secs(least), Duration::from_secs(60))
}

/// These may tell of a change only once the file is closed, and some tools keep their
/// log open for hours.
const TELLS_LATE: bool = cfg!(any(windows, target_os = "macos"));

/// The cache can be many megabytes, and without the last hour the next start only
/// takes a moment longer.
const SAVE: Duration = Duration::from_secs(3600);
/// After reading this much at the start, it is saved at once.
const MUCH: u64 = 50_000_000;
/// Nobody looks at a hidden window. Its icon and warnings can wait this long.
const HIDDEN: Duration = Duration::from_secs(60);
/// How long a part of a long read lasts, and so the longest wait for a click.
const STEP: Duration = Duration::from_millis(200);
/// How often every file is looked at, not only those the system said changed.
/// It can miss some, and misses all while the computer sleeps.
const LOOK_AT_ALL: Duration = Duration::from_secs(300);
/// How old the numbers of the "More" page may get.
const KEEP: Duration = Duration::from_secs(60);
/// The same for the story of the days while nobody looks at it. The living hog only
/// takes from it what a usual day is.
const KEEP_STORY: Duration = Duration::from_secs(3600);
/// How often the numbers move during a long read.
const SHOW: Duration = Duration::from_secs(1);
/// Sessions used since then can still be spending.
const ACTIVE: Duration = Duration::from_secs(600);
/// Quitting must not hang on a slow disk. The cache is only a shortcut.
const QUIT: Duration = Duration::from_secs(2);

enum Ask {
    Changed(Vec<PathBuf>),
    /// Something may have changed that nobody named.
    LookAtAll,
    Tools(Vec<Tool>),
    /// Where the folders are other ones.
    Folders(Env),
    Refresh(Option<Duration>),
    Hidden(bool),
    Extras(Option<Option<String>>),
    Story(bool),
    CommandCode(Option<CommandCodePlan>),
    Told(Vec<Answer>),
    ForgetLimits(Tool),
    Quit,
}

/// How far a read is that has not finished.
#[derive(Clone, Default)]
pub struct Reading {
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// Tools whose totals are still too low.
    pub unfinished: Vec<Tool>,
}

pub struct News {
    pub snapshot: Snapshot,
    pub limits: Vec<Limit>,
    /// Used in the last ten minutes, the latest first.
    pub sessions: Vec<Session>,
    /// Those that suddenly spend far more than usual.
    pub spikes: Vec<Session>,
    /// Only while the person looks at them.
    pub extras: Option<Extras>,
    /// `None` until everything was read once.
    pub story: Option<Arc<Story>>,
    pub problems: Vec<String>,
    /// `None` when the totals are complete.
    pub reading: Option<Reading>,
    /// How long reading and adding up took.
    pub took: Duration,
}

/// What takes a look at every request.
#[derive(Clone)]
pub struct Extras {
    pub models: Vec<&'static str>,
    /// This month's work at the prices of the model named.
    pub what_if: Option<(String, WhatIf)>,
    pub week: Week,
}

/// The last seven days, today included.
#[derive(Clone)]
pub struct Week {
    /// Such as "18 to 24 December".
    pub dates: String,
    pub cost: f64,
    pub tokens: u64,
    /// Those that `cost` leaves out.
    pub unpriced_tokens: u64,
    /// The name of each day and what it cost.
    pub days: Vec<(String, f64)>,
    pub tool: String,
    pub model: String,
}

pub struct Worker {
    ask: Sender<Ask>,
    pub news: Receiver<News>,
    /// Closes when the thread ends.
    ended: Receiver<()>,
}

impl Worker {
    /// `wake` is called after each piece of news.
    pub fn start(
        env: Env,
        data_dir: PathBuf,
        tools: Vec<Tool>,
        command_code: Option<CommandCodePlan>,
        refresh: Option<Duration>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (ask, asked) = mpsc::channel();
        let (tell, news) = mpsc::channel();
        let (running, ended) = mpsc::channel();
        let again = ask.clone();
        std::thread::spawn(move || {
            let _running = running;
            let tell = move |n| {
                let _ = tell.send(n);
                wake();
            };
            let live = Live::open_in(env.clone(), data_dir.clone(), tools.clone());
            let start = Start {
                env,
                tools,
                data_dir,
                command_code,
                refresh,
            };
            run(live, start, again, &asked, tell);
        });
        Self { ask, news, ended }
    }

    /// One that never looks at anything, for `--sample`.
    pub fn idle() -> Self {
        let (ask, _) = mpsc::channel();
        let (_, news) = mpsc::channel();
        let (_, ended) = mpsc::channel();
        Self { ask, news, ended }
    }

    /// Looks in the folders of the person's that this has, beside the usual ones.
    pub fn set_folders(&self, env: Env) {
        let _ = self.ask.send(Ask::Folders(env));
    }

    pub fn set_tools(&self, tools: Vec<Tool>) {
        let _ = self.ask.send(Ask::Tools(tools));
    }

    /// The time between updates while logs grow. `None` chooses it.
    pub fn set_refresh(&self, refresh: Option<Duration>) {
        let _ = self.ask.send(Ask::Refresh(refresh));
    }

    /// The plan whose limits are to be estimated.
    pub fn set_command_code(&self, plan: Option<CommandCodePlan>) {
        let _ = self.ask.send(Ask::CommandCode(plan));
    }

    /// Keeps the numbers for the "More" page up to date, with this model's prices,
    /// or stops that.
    pub fn set_extras(&self, wanted: Option<Option<String>>) {
        let _ = self.ask.send(Ask::Extras(wanted));
    }

    /// Keeps the story of the days up to date while someone looks at it.
    pub fn set_story(&self, wanted: bool) {
        let _ = self.ask.send(Ask::Story(wanted));
    }

    /// Looks less often while nobody can see the numbers.
    pub fn set_hidden(&self, hidden: bool) {
        let _ = self.ask.send(Ask::Hidden(hidden));
    }

    /// Takes over what a tool said about its limits.
    pub fn teller(&self) -> impl Fn(Vec<Answer>) + Send + 'static {
        let ask = self.ask.clone();
        move |answers| {
            let _ = ask.send(Ask::Told(answers));
        }
    }

    pub fn forget_limits(&self, tool: Tool) {
        let _ = self.ask.send(Ask::ForgetLimits(tool));
    }

    pub fn look_now(&self) {
        let _ = self.ask.send(Ask::LookAtAll);
    }
}

impl Drop for Worker {
    /// Waits a little, so that the cache is saved.
    fn drop(&mut self) {
        let _ = self.ask.send(Ask::Quit);
        let _ = self.ended.recv_timeout(QUIT);
    }
}

struct Start {
    env: Env,
    tools: Vec<Tool>,
    data_dir: PathBuf,
    command_code: Option<CommandCodePlan>,
    refresh: Option<Duration>,
}

fn run(mut live: Live, start: Start, ask: Sender<Ask>, asked: &Receiver<Ask>, tell: impl Fn(News)) {
    let Start {
        mut env,
        mut tools,
        data_dir,
        mut command_code,
        mut refresh,
    } = start;
    live.set_command_code_plan(command_code);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let _ = match event {
            // Our own reading must not count as a change.
            Ok(e) if matches!(e.kind, EventKind::Access(_)) || is_only_a_folder(&e) => return,
            Ok(e) if !e.need_rescan() && !e.paths.is_empty() => ask.send(Ask::Changed(e.paths)),
            _ => ask.send(Ask::LookAtAll),
        };
    })
    .ok();
    let mut watched = BTreeSet::new();
    let mut hidden = false;
    let mut due = Due::default();
    let mut last = Last::default();
    let mut saved = Instant::now();
    // While a read goes on that was left for something asked.
    let mut busy = false;
    // Whatever was known when the window closed last time.
    tell(last.news(&mut live, Some(Reading::default())));
    loop {
        // Watch first, so that nothing written while reading is missed.
        if let Some(watcher) = &mut watcher {
            watch(watcher, &mut watched, live.folders());
        }
        let begin = Instant::now();
        let mut shown = begin;
        let mut changed = false;
        let mut ask = None;
        // What changed meanwhile has to wait until that read is finished, as it may be
        // past those files.
        let all = !busy && (watcher.is_none() || due.is_all());
        let mut paths = if busy { vec![] } else { due.take(all) };
        if TELLS_LATE && !all && !busy {
            paths.extend(live.maybe_open());
        }
        // A look at a few files says nothing about the others.
        let told = last.problems.clone();
        if all {
            last.problems.clear();
        } else {
            let is_looked_at = |p: &String| {
                (paths.iter()).any(|path| p.starts_with(&format!("{}: ", path.display())))
            };
            last.problems.retain(|p| !is_looked_at(p));
        }
        while ask.is_none() {
            let step = if all {
                live.step(STEP)
            } else {
                live.step_for(&paths, STEP)
            };
            changed |= step.changed;
            for error in step.errors {
                if !last.problems.contains(&error) {
                    last.problems.push(error);
                }
            }
            let errors_changed = last.problems != told;
            last.took = begin.elapsed();
            let done = step.finished;
            // Forecasts and spikes also move with the time.
            let timed =
                last.limits || last.sessions || last.story_is_old() || !live.limits().is_empty();
            let news = changed || errors_changed || last.is_other_day() || timed;
            if done && (news || last.reading.is_some()) || !done && shown.elapsed() >= SHOW {
                shown = Instant::now();
                changed = false;
                let reading = (!done).then_some(Reading {
                    done_bytes: step.done_bytes,
                    total_bytes: step.total_bytes,
                    unfinished: step.unfinished,
                });
                tell(last.news(&mut live, reading));
            }
            let much = last.first && step.done_bytes >= MUCH;
            if saved.elapsed() >= SAVE || done && much {
                saved = Instant::now();
                // Only makes the next start slower.
                let _ = live.save();
            }
            last.first &= !done;
            busy = !done;
            if done {
                break;
            }
            ask = asked.try_iter().find_map(|a| due.add(a));
        }
        match ask.or_else(|| {
            wait(
                asked,
                &mut due,
                begin.elapsed(),
                refresh,
                hidden,
                last.next_reset(),
            )
        }) {
            None | Some(Ask::Changed(_) | Ask::LookAtAll) => {}
            Some(ask @ (Ask::Tools(_) | Ask::Folders(_))) => {
                let _ = live.save();
                match ask {
                    Ask::Tools(new) => tools = new,
                    Ask::Folders(new) => env = new,
                    _ => {}
                }
                live = Live::open_in(env.clone(), data_dir.clone(), tools.clone());
                live.set_command_code_plan(command_code);
                due.looked = None;
                busy = false;
                // Those were about other logs.
                last.story = None;
                last.extras = None;
                tell(last.news(&mut live, Some(Reading::default())));
            }
            Some(Ask::Refresh(new)) => refresh = new,
            Some(Ask::Hidden(new)) => hidden = new,
            Some(Ask::Extras(wanted)) => {
                last.wanted = wanted;
                last.extras = None;
                tell(last.news(&mut live, last.reading.clone()));
            }
            Some(Ask::Story(wanted)) => {
                last.story_wanted = wanted;
                if wanted {
                    tell(last.news(&mut live, last.reading.clone()));
                }
            }
            Some(Ask::CommandCode(plan)) => {
                command_code = plan;
                live.set_command_code_plan(plan);
                // Without limits left, nothing else would tell the window.
                last.limits = true;
            }
            // Not kept only means that they are asked for again.
            Some(Ask::Told(answers)) => drop(live.tell(&answers)),
            Some(Ask::ForgetLimits(tool)) => drop(live.forget_limits(tool)),
            Some(Ask::Quit) => {
                let _ = live.save();
                return;
            }
        }
    }
}

/// What is to be looked at next.
#[derive(Default)]
struct Due {
    paths: BTreeSet<PathBuf>,
    /// When everything was looked at. By the clock on the wall, which goes on
    /// while the computer sleeps.
    looked: Option<SystemTime>,
}

impl Due {
    /// Notes what changed, and gives back anything else that is asked.
    fn add(&mut self, ask: Ask) -> Option<Ask> {
        match ask {
            Ask::Changed(paths) => self.paths.extend(paths),
            Ask::LookAtAll => self.looked = None,
            other => return Some(other),
        }
        None
    }

    fn is_all(&self) -> bool {
        let since = self.looked.and_then(|t| t.elapsed().ok());
        since.is_none_or(|t| t >= LOOK_AT_ALL)
    }

    fn take(&mut self, all: bool) -> Vec<PathBuf> {
        if all {
            self.looked = Some(SystemTime::now());
        }
        std::mem::take(&mut self.paths).into_iter().collect()
    }
}

/// What the window was told last.
struct Last {
    day: Option<Date>,
    wanted: Option<Option<String>>,
    /// Kept for a minute, because it takes more time than the rest.
    extras: Option<(Instant, Extras)>,
    story: Option<(Instant, Arc<Story>)>,
    story_wanted: bool,
    problems: Vec<String>,
    reading: Option<Reading>,
    limits: bool,
    /// When they start afresh, in Unix milliseconds.
    resets: Vec<i64>,
    sessions: bool,
    took: Duration,
    /// Until everything was read once.
    first: bool,
}

impl Default for Last {
    fn default() -> Self {
        Self {
            day: None,
            wanted: None,
            extras: None,
            story: None,
            story_wanted: false,
            problems: vec![],
            reading: None,
            limits: false,
            resets: vec![],
            sessions: false,
            took: Duration::ZERO,
            first: true,
        }
    }
}

impl Last {
    /// "Today" moves on at midnight without any new log.
    fn is_other_day(&self) -> bool {
        self.day != Some(Zoned::now().date())
    }

    /// How long until a limit starts afresh, to tell that at once.
    fn next_reset(&self) -> Option<Duration> {
        let now = Timestamp::now().as_millisecond();
        let left = self.resets.iter().filter(|&&at| at > now).min()? - now;
        // A moment later it has surely happened.
        Some(Duration::from_millis(left as u64 + 500))
    }

    /// Not while the logs are being read, because then it would be told too early.
    fn story_is_old(&self) -> bool {
        let keep = if self.story_wanted { KEEP } else { KEEP_STORY };
        let old = (self.story.as_ref()).is_none_or(|(at, _)| at.elapsed() >= keep);
        old && self.reading.is_none()
    }

    fn news(&mut self, live: &mut Live, reading: Option<Reading>) -> News {
        self.day = Some(Zoned::now().date());
        if self.reading.is_some() && reading.is_none() {
            // It was made of a part of the logs.
            self.extras = None;
        }
        self.reading = reading.clone();
        let limits = live.limits();
        let sessions = live.sessions(ACTIVE);
        let mut spikes = sessions.clone();
        spikes.retain(|s| s.spike_over_usd.is_some());
        self.extras = self.extras.take().filter(|(t, _)| t.elapsed() < KEEP);
        if let (Some(model), None) = (&self.wanted, &self.extras) {
            self.extras = Some((Instant::now(), extras(live, model.as_deref())));
        }
        self.limits = !limits.is_empty();
        self.resets = limits.iter().filter_map(|l| l.resets_at).collect();
        self.sessions = !sessions.is_empty();
        if self.story_is_old() {
            let zone = Zoned::now().time_zone().clone();
            self.story = Some((Instant::now(), Arc::new(live.story(&zone))));
        }
        News {
            snapshot: live.snapshot(),
            limits,
            sessions,
            spikes,
            extras: self.extras.as_ref().map(|(_, e)| e.clone()),
            story: self.story.as_ref().map(|(_, s)| s.clone()),
            problems: self.problems.clone(),
            reading,
            took: self.took,
        }
    }
}

fn extras(live: &Live, model: Option<&str>) -> Extras {
    let now = Zoned::now();
    let today = now.date();
    let first = today.saturating_sub(6.days());
    let filter = Filter {
        since: Some(first),
        until: Some(today),
        zone: now.time_zone().clone(),
    };
    let days = live.report(GroupBy::Day, &filter);
    // Rows come with the most expensive first, but here use is what counts.
    let most = |by| {
        let rows = live.report(by, &filter).rows;
        let most = rows.into_iter().max_by_key(|r| r.totals.tokens.total());
        most.map_or(String::new(), |r| match (by, r.tools.first()) {
            (GroupBy::Tool, Some(tool)) => tool.title().to_owned(),
            _ => r.key,
        })
    };
    let month = today.first_of_month().to_zoned(now.time_zone().clone());
    let month = month.map_or(0, |t| t.timestamp().as_millisecond());
    let dates = if first.month() == today.month() {
        format!("{} to {}", first.day(), today.strftime("%-d %B"))
    } else {
        format!(
            "{} to {}",
            first.strftime("%-d %B"),
            today.strftime("%-d %B")
        )
    };
    Extras {
        models: live.priced_models(),
        what_if: model.and_then(|m| Some((m.to_owned(), live.what_if(m, &Tool::ALL, month)?))),
        week: Week {
            dates,
            cost: days.total.cost,
            tokens: days.total.tokens.total(),
            unpriced_tokens: days.total.unpriced_tokens,
            days: (0..7)
                .map(|i| {
                    let day = first.saturating_add(i.days());
                    let key = day.to_string();
                    let cost = days.rows.iter().find(|r| r.key == key);
                    let cost = cost.map_or(0.0, |r| r.totals.cost);
                    (day.strftime("%a").to_string(), cost)
                })
                .collect(),
            tool: most(GroupBy::Tool),
            model: most(GroupBy::Model),
        },
    }
}

/// Sleeps until logs changed, the next look is due or something is asked.
fn wait(
    asked: &Receiver<Ask>,
    due: &mut Due,
    took: Duration,
    refresh: Option<Duration>,
    hidden: bool,
    reset: Option<Duration>,
) -> Option<Ask> {
    let mut gather = refresh.unwrap_or_else(|| gather(took));
    if hidden {
        gather = gather.max(HIDDEN);
    }
    let mut until = Instant::now() + look(took).max(gather);
    if let Some(reset) = reset {
        until = until.min(Instant::now() + reset);
    }
    // Some may have come while reading.
    let mut gathering = !due.paths.is_empty() || due.looked.is_none();
    if gathering {
        until = until.min(Instant::now() + gather);
    }
    loop {
        match asked.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(ask) => {
                if let Some(other) = due.add(ask) {
                    return Some(other);
                }
                if !gathering {
                    gathering = true;
                    until = until.min(Instant::now() + gather);
                }
            }
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => return Some(Ask::Quit),
        }
    }
}

/// Windows also calls a folder changed when a file is made in it, and tells of the file
/// on its own. A new, renamed or deleted folder comes as something else.
fn is_only_a_folder(event: &notify::Event) -> bool {
    event.kind == EventKind::Modify(ModifyKind::Any)
        && !event.need_rescan()
        && !event.paths.is_empty()
        && event.paths.iter().all(|p| p.is_dir())
}

/// Folders appear when a tool is installed and go when it is removed.
fn watch(watcher: &mut RecommendedWatcher, watched: &mut BTreeSet<PathBuf>, folders: Vec<PathBuf>) {
    let wanted: BTreeSet<PathBuf> = folders.into_iter().collect();
    for gone in watched.difference(&wanted) {
        let _ = watcher.unwatch(gone);
    }
    let mut now: BTreeSet<PathBuf> = watched.intersection(&wanted).cloned().collect();
    for new in wanted.difference(watched) {
        // One that cannot be watched is tried again at the next look.
        if watcher.watch(new, RecursiveMode::Recursive).is_ok() {
            now.insert(new.clone());
        }
    }
    *watched = now;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::Path;

    fn line(id: &str, output: u64) -> String {
        format!(
            r#"{{"type":"assistant","uuid":"{id}","sessionId":"s","timestamp":"2026-12-01T10:00:00.000Z","requestId":"req_{id}","message":{{"id":"msg_{id}","type":"message","role":"assistant","model":"claude-sonnet-5-6","content":[],"usage":{{"input_tokens":10,"output_tokens":{output},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        )
    }

    fn start(home: &Path, tools: Vec<Tool>) -> Worker {
        let env = Env {
            home: home.to_owned(),
            vars: Default::default(),
            folders: vec![],
            removed: vec![],
        };
        Worker::start(env, home.join("data"), tools, None, None, || {})
    }

    fn output(worker: &Worker, seconds: u64) -> Option<u64> {
        loop {
            let wait = Duration::from_secs(seconds);
            let news = worker.news.recv_timeout(wait).ok()?;
            if news.reading.is_none() {
                return Some(news.snapshot.all.total.output);
            }
        }
    }

    #[test]
    fn shows_new_lines_and_nothing_when_quiet() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p");
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("s.jsonl");
        fs::write(&log, line("a", 5) + "\n").unwrap();

        let worker = start(home.path(), vec![Tool::Claude]);
        assert_eq!(output(&worker, 5), Some(5));
        let mut file = OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(file, "{}", line("b", 7)).unwrap();
        // The file is still open. A slow computer gathers changes for up to 15 seconds.
        assert_eq!(output(&worker, 20), Some(12));
        assert_eq!(output(&worker, 5), None);
    }

    #[test]
    fn a_folder_with_a_new_file_is_no_news() {
        let home = tempfile::tempdir().unwrap();
        let log = home.path().join("s.jsonl");
        fs::write(&log, "").unwrap();
        let event = |kind, path: &Path| notify::Event::new(kind).add_path(path.to_owned());
        let changed = EventKind::Modify(ModifyKind::Any);
        assert!(is_only_a_folder(&event(changed, home.path())));
        assert!(!is_only_a_folder(&event(changed, &log)));
        assert!(!is_only_a_folder(&event(
            changed,
            &home.path().join("gone")
        )));
        let made = EventKind::Create(notify::event::CreateKind::Any);
        assert!(!is_only_a_folder(&event(made, home.path())));
        assert!(!is_only_a_folder(&notify::Event::new(changed)));
    }

    #[test]
    fn a_problem_is_told_until_it_is_over() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p");
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("s.jsonl");
        fs::write(&log, line("a", 5) + "\n").unwrap();
        // Something that cannot be listed.
        let other = home.path().join(".config/claude/projects");
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::write(&other, "").unwrap();

        let worker = start(home.path(), vec![Tool::Claude]);
        let problems = |output: u64| {
            loop {
                let news = worker.news.recv_timeout(Duration::from_secs(20)).unwrap();
                if news.reading.is_none() && news.snapshot.all.total.output == output {
                    return news.problems.len();
                }
            }
        };
        assert_eq!(problems(5), 1);
        let mut file = OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(file, "{}", line("b", 7)).unwrap();
        drop(file);
        assert_eq!(problems(12), 1);
        fs::remove_file(&other).unwrap();
        worker.look_now();
        assert_eq!(problems(12), 0);
    }

    #[test]
    fn use_without_a_price_is_not_told_as_free() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p");
        fs::create_dir_all(&dir).unwrap();
        let now = Timestamp::now().to_string();
        let one = line("a", 90).replace("2026-12-01T10:00:00.000Z", &now);
        fs::write(
            dir.join("s.jsonl"),
            one.replace("claude-sonnet-5-6", "my-private-model") + "\n",
        )
        .unwrap();
        let worker = start(home.path(), vec![Tool::Claude]);
        worker.set_extras(Some(None));
        let week = loop {
            let news = worker.news.recv_timeout(Duration::from_secs(20)).unwrap();
            if let (None, Some(extras)) = (news.reading, news.extras) {
                break extras.week;
            }
        };
        assert_eq!((week.tokens, week.unpriced_tokens), (100, 100));
        assert_eq!(
            crate::more::week_words(&week),
            ("100 tokens".into(), "have no known price".into(), None)
        );
        let part = Week {
            unpriced_tokens: 40,
            cost: 3.0,
            ..week
        };
        let (large, small, note) = crate::more::week_words(&part);
        assert_eq!(
            (large.as_str(), small.as_str()),
            ("$3.00", "100 tokens, at API prices")
        );
        assert_eq!(note.unwrap(), "40 tokens have no known price");
        // One that is really free.
        assert_eq!(
            crate::more::week_words(&Week {
                unpriced_tokens: 0,
                cost: 0.0,
                ..part
            })
            .0,
            "$0.00"
        );
    }

    #[test]
    fn choosing_tools_changes_the_totals_and_quitting_saves() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("s.jsonl"), line("a", 5) + "\n").unwrap();

        let worker = start(home.path(), vec![Tool::Claude]);
        assert_eq!(output(&worker, 5), Some(5));
        worker.set_tools(vec![]);
        assert_eq!(output(&worker, 5), Some(0));
        worker.set_tools(vec![Tool::Claude]);
        assert_eq!(output(&worker, 5), Some(5));
        drop(worker);
        assert!(home.path().join("data/cache.bin").is_file());
    }

    /// Enough to be read for a while.
    fn much(home: &Path) {
        let dir = home.join(".claude/projects/much");
        fs::create_dir_all(&dir).unwrap();
        let now = Timestamp::now().to_string();
        for f in 0..20 {
            let lines = (0..20_000).map(|i| line(&format!("{f}-{i}"), 1) + "\n");
            let text = lines.collect::<String>();
            let text = text.replace("2026-12-01T10:00:00.000Z", &now);
            fs::write(dir.join(format!("{f}.jsonl")), text).unwrap();
        }
    }

    #[test]
    fn what_changes_during_a_long_read_is_counted_after_it() {
        let home = tempfile::tempdir().unwrap();
        much(home.path());
        let worker = start(home.path(), vec![Tool::Claude]);
        let wait = Duration::from_secs(60);
        worker.news.recv_timeout(wait).unwrap();
        let news = worker.news.recv_timeout(wait).unwrap();
        if news.reading.is_none() {
            return; // A computer too fast to test this with.
        }
        let log = home.path().join(".claude/projects/much/0.jsonl");
        // The newest is read first, so this one was by now, or it is read with its end.
        let mut file = OpenOptions::new().append(true).open(log).unwrap();
        writeln!(file, "{}", line("late", 700_000_000)).unwrap();
        drop(file);
        std::thread::sleep(Duration::from_millis(100));
        worker.set_extras(Some(None));
        let begin = Instant::now();
        let mut done = false;
        loop {
            assert!(begin.elapsed() < Duration::from_secs(200), "not counted");
            let Ok(news) = worker.news.recv_timeout(Duration::from_secs(1)) else {
                continue;
            };
            let sum = news.snapshot.all.total;
            if news.reading.is_none() && !done {
                done = true;
                // Not what was known while reading.
                let of_week = news.extras.unwrap().week.tokens;
                assert!(of_week >= sum.input + sum.output - 700_000_010);
            }
            if sum.output > 700_000_000 {
                break;
            }
        }
    }

    #[test]
    fn other_tools_come_with_their_own_story() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("s.jsonl"), line("a", 5) + "\n").unwrap();
        let days = |worker: &Worker| loop {
            let news = worker.news.recv_timeout(Duration::from_secs(9)).unwrap();
            if news.reading.is_none() {
                break news.story.unwrap().days.len();
            }
        };
        let worker = start(home.path(), vec![Tool::Codex]);
        assert_eq!(days(&worker), 0);
        worker.set_tools(vec![Tool::Claude]);
        assert_eq!(days(&worker), 1);
    }
}
