//! What a window needs: open once, refresh often, draw from plain data.

use std::path::PathBuf;
use std::time::Duration;

use jiff::{Timestamp, Zoned, tz::TimeZone};

use crate::event::{Event, Tokens};
use crate::estimate::{self, CommandCodePlan};
use crate::limits::{self, Limit};
use crate::projects::{Project, Projects};
use crate::sessions::{self, Session, Usual};
use crate::price::Prices;
use crate::report::{Filter, GroupBy, Report, Totals, Sums, build, cost, midnight};
use crate::scan::{Deleted, Options, Progress, ScanStats, Scanner};
use crate::story::{Story, story};
use crate::sources::{Env, Tool};
use crate::told::{Answer, Told};

/// Keeps the counts of the chosen tools up to date. It does its work inside
/// `refresh` and `snapshot`, so call those away from the drawing thread.
pub struct Live {
    scanner: Scanner,
    prices: Prices,
    projects: Projects,
    told: Told,
    /// Those of the last snapshot.
    sums: Option<Sums>,
    usual: Option<Usual>,
    command_code: Option<CommandCodePlan>,
    /// What was spent at Command Code, if there is a plan to compare it with.
    spent: Vec<(i64, f64)>,
    env: Env,
    tools: Vec<Tool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Estimated cost in USD at list prices. `None` when no price is known for
    /// any of the tokens.
    pub cost_usd: Option<f64>,
    /// How much more it would have cost without cached prompts. Less than nothing
    /// if filling the cache cost more than it saved. `None` like `cost_usd`.
    pub cache_saved_usd: Option<f64>,
    /// Tokens left out of the cost because their model has no known price.
    pub unpriced_tokens: u64,
}

impl From<&Totals> for Usage {
    fn from(t: &Totals) -> Self {
        let Tokens { input, output, cache_read, cache_write, .. } = t.tokens;
        let unknown = t.unpriced_tokens > 0 && t.unpriced_tokens == t.tokens.total();
        Self {
            input,
            output,
            cache_read,
            cache_write,
            cost_usd: (!unknown).then_some(t.cost),
            cache_saved_usd: (!unknown).then_some(t.cache_saved),
            unpriced_tokens: t.unpriced_tokens,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Period {
    pub total: Usage,
    /// The most expensive first.
    pub by_tool: Vec<(Tool, Usage)>,
    /// The most expensive first.
    pub by_model: Vec<(String, Usage)>,
    /// Whose service answered, for the tools whose logs name one: OpenCode and
    /// MiMo Code. Parts of what `by_tool` has for them, so do not add the two.
    /// `Tool::provider_title` turns the name into one for people.
    pub by_provider: Vec<((Tool, String), Usage)>,
    /// The most expensive first. Work without a known folder has an empty name.
    pub by_project: Vec<(Project, Usage)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub today: Period,
    pub month: Period,
    pub all: Period,
}

/// The same work at the prices of two models.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WhatIf {
    pub actual_usd: f64,
    pub other_usd: f64,
    /// Tokens of models without a known price, in neither sum.
    pub left_out_tokens: u64,
}

impl Live {
    /// Opens the counter with `tools` and keeps its cache in `data_dir`. A
    /// [`snapshot`](Self::snapshot) then has the totals saved last time. No logs
    /// are read before the first [`step`](Self::step).
    pub fn open(data_dir: PathBuf, tools: Vec<Tool>) -> Self {
        Self::open_in(Env::current(), data_dir, tools)
    }

    /// Like [`open`](Self::open), looking for logs in the given environment.
    pub fn open_in(env: Env, data_dir: PathBuf, tools: Vec<Tool>) -> Self {
        let options = Options {
            env: env.clone(),
            tools: tools.clone(),
            cache: Some(data_dir.join("cache.bin")),
            // The command line keeps its own cache but shares this.
            kept: Some(env.data_dir().join("kept.bin")),
            rebuild: false,
        };
        let told = Told::load(data_dir.join("limits.bin"));
        let mut scanner = Scanner::new(options);
        scanner.count_saved();
        let projects = Projects::new(env.home.clone());
        Self { scanner, prices: Prices::bundled(), projects, told, sums: None, usual: None, command_code: None, spent: vec![], env, tools }
    }

    /// Reads for about as long as `budget`, the newest first, and says how far it
    /// got. Take a [`snapshot`](Self::snapshot) whenever `changed` is set.
    pub fn step(&mut self, budget: Duration) -> Progress {
        let progress = self.scanner.step(budget);
        self.look_again(progress.changed);
        progress
    }

    /// Like [`step`](Self::step), but looks only at these files, which a watcher
    /// of [`folders`](Self::folders) saw changing. That takes a small part of the
    /// time. Watchers miss things, so take a normal step every few minutes too.
    pub fn step_for(&mut self, changed: &[PathBuf], budget: Duration) -> Progress {
        let progress = self.scanner.step_for(changed, budget);
        self.look_again(progress.changed);
        progress
    }

    /// Files for [`step_for`](Self::step_for) that a tool may have open. A Mac tells of
    /// a change only once the file is closed, so these need a look without that.
    pub fn maybe_open(&self) -> Vec<PathBuf> {
        self.scanner.maybe_open(Duration::from_secs(3600))
    }

    /// Reads everything that was added since the last time. `changed` in the answer says
    /// whether a new [`snapshot`](Self::snapshot) can differ.
    pub fn refresh(&mut self) -> ScanStats {
        let stats = self.scanner.refresh();
        self.look_again(stats.changed);
        stats
    }

    /// Forgets what was made from the requests, if more than a few changed.
    fn look_again(&mut self, changed: bool) {
        if changed {
            self.add_up_command_code();
        }
        if self.scanner.much_is_new() {
            self.sums = None;
            self.usual = None;
        }
    }

    /// Writes the cache, so that the next start is quick. Worth doing every
    /// few seconds while `step` is not finished, and when closing.
    pub fn save(&mut self) -> std::io::Result<()> {
        self.scanner.save()
    }

    /// What still counts though a tool has deleted its log. Reads the requests of
    /// those, so ask when it is to be shown.
    pub fn deleted(&self) -> Deleted {
        self.scanner.deleted()
    }

    /// Stops counting logs that are gone, of all tools. This cannot be undone.
    pub fn forget_deleted(&mut self) -> std::io::Result<()> {
        let done = self.scanner.forget_deleted();
        self.look_again(true);
        done
    }

    /// Adds up the three periods in this computer's time zone. "Today" moves on
    /// at midnight without any new log, so take a new one then too.
    pub fn snapshot(&mut self) -> Snapshot {
        self.snapshot_at(&Zoned::now())
    }

    pub fn snapshot_at(&mut self, now: &Zoned) -> Snapshot {
        let start = |day| midnight(day, now.time_zone()).unwrap_or(i64::MIN);
        let today = now.date();
        let starts = [start(today), start(today.first_of_month()), i64::MIN];
        let news = self.scanner.news();
        let updated = match (&mut self.sums, &news) {
            (Some(sums), Some(news)) => sums.update(&self.scanner, &self.prices, starts, news),
            _ => false,
        };
        if !updated {
            self.sums = None;
        }
        let sums = self.sums.get_or_insert_with(|| Sums::new(&self.scanner, &self.prices, starts));
        let mut projects: Vec<(Project, [Totals; 3])> = vec![];
        for (folder, t) in &sums.folders {
            let project = if folder.is_empty() { &Project::default() } else { self.projects.find(folder) };
            match projects.iter_mut().find(|(p, _)| p == project) {
                Some((_, sum)) => sum.iter_mut().zip(t).for_each(|(a, b)| a.add(b)),
                None => projects.push((project.clone(), t.clone())),
            }
        }
        let period = |i: usize| {
            let mut total = Totals::default();
            let mut tools: Vec<(Tool, Totals)> = vec![];
            let mut models: Vec<(String, Totals)> = vec![];
            for ((tool, model), t) in sums.models.iter().filter(|s| s.1[i].requests > 0) {
                total.add(&t[i]);
                add_to(&mut tools, tool, &t[i]);
                add_to(&mut models, model, &t[i]);
            }
            let providers = sums.providers.iter().filter(|p| p.1[i].requests > 0);
            let projects = projects.iter().filter(|p| p.1[i].requests > 0).map(|(p, t)| (p.clone(), t[i].clone()));
            Period {
                total: Usage::from(&total),
                by_tool: ordered(tools),
                by_model: ordered(models),
                by_provider: ordered(providers.map(|(p, sum)| (p.clone(), sum[i].clone())).collect()),
                by_project: ordered(projects.collect()),
            }
        };
        Snapshot { today: period(0), month: period(1), all: period(2) }
    }

    /// Any other view, such as the days of a week or the projects of a month.
    /// Reads every request, so ask when something is to be shown, not all the time.
    pub fn report(&self, by: GroupBy, filter: &Filter) -> Report {
        build(&self.scanner, &self.prices, by, filter)
    }

    /// How the person worked, day by day. Reads every request, like `report`.
    pub fn story(&self, zone: &TimeZone) -> Story {
        story(&self.scanner, &self.prices, zone)
    }

    /// What the requests since `start` (Unix time in milliseconds) would have cost
    /// on another model, for the chosen tools. Assumes the same token counts,
    /// though each maker counts differently and models write more or less.
    /// `None` if the model has no known price.
    pub fn what_if(&self, model: &str, tools: &[Tool], start: i64) -> Option<WhatIf> {
        let other = self.prices.find(model)?;
        let mut sum = WhatIf::default();
        for f in self.scanner.files().filter(|f| tools.contains(&f.tool)) {
            let prices: Vec<_> = f.data.strings.iter().map(|_| std::cell::OnceCell::new()).collect();
            for e in f.events().filter(|e| e.ts >= start) {
                let m = e.model as usize;
                let own = *prices[m].get_or_init(|| self.prices.find(&f.data.strings[m]));
                // Only what has both prices can be compared.
                if let Some(usd) = cost(f.tool, own, &e) {
                    // Neither a fast lane nor a place belongs to the other model.
                    let e = Event { speed: Default::default(), us_only: false, ..e };
                    sum.actual_usd += usd;
                    sum.other_usd += other.cost(&e);
                } else {
                    sum.left_out_tokens += e.tokens.total();
                }
            }
        }
        Some(sum)
    }

    /// Models with a known price, for a list to choose from.
    pub fn priced_models(&self) -> Vec<&'static str> {
        self.prices.models()
    }

    /// What is known about plan limits, always in the same order. Quick, so ask
    /// after every [`step`](Self::step): limits can change when no total does.
    pub fn limits(&self) -> Vec<Limit> {
        self.limits_at(Timestamp::now().as_millisecond())
    }

    pub fn limits_at(&self, now: i64) -> Vec<Limit> {
        let mut list = limits::limits(&self.scanner, &self.told.limits, now);
        if let Some(plan) = self.command_code {
            list.extend(limits::estimated(plan, &self.spent, now));
            list.sort_by_key(|l| l.tool);
        }
        list
    }

    /// Adds an estimate of Command Code's limits to [`limits`](Self::limits), for
    /// this plan. No log names the plan, so the person has to.
    pub fn set_command_code_plan(&mut self, plan: Option<CommandCodePlan>) {
        self.command_code = plan;
        self.add_up_command_code();
    }

    fn add_up_command_code(&mut self) {
        let now = Timestamp::now().as_millisecond();
        self.spent = match self.command_code {
            Some(_) => estimate::spent(&self.scanner, &self.prices, now),
            None => vec![],
        };
    }

    /// Takes over the limits that a tool answered when asked. Keep asking, and
    /// the forecast follows.
    pub fn tell(&mut self, answers: &[Answer]) -> std::io::Result<()> {
        self.tell_at(answers, Timestamp::now().as_millisecond())
    }

    pub fn tell_at(&mut self, answers: &[Answer], now: i64) -> std::io::Result<()> {
        self.told.add(answers, now)
    }

    /// Forgets those answers, for when the person no longer wants to ask.
    pub fn forget_limits(&mut self, tool: Tool) -> std::io::Result<()> {
        self.told.forget(tool)
    }

    /// Sessions that used something in the last `within`, the latest first, and
    /// whether any of them suddenly uses far more than usual.
    pub fn sessions(&mut self, within: Duration) -> Vec<Session> {
        self.sessions_at(within, Timestamp::now().as_millisecond())
    }

    pub fn sessions_at(&mut self, within: Duration, now: i64) -> Vec<Session> {
        let within = within.as_millis() as i64;
        sessions::active(&self.scanner, &self.prices, &mut self.projects, &mut self.usual, within, now)
    }

    /// Folders to watch, with everything below them. Those of tools that are
    /// not installed are left out, so ask again now and then.
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut list: Vec<PathBuf> =
            self.tools.iter().flat_map(|t| t.roots(&self.env)).filter(|p| crate::reach::answers(p, &self.env) && p.is_dir()).collect();
        list.sort();
        list.dedup();
        list
    }
}

fn add_to<K: Clone + PartialEq>(rows: &mut Vec<(K, Totals)>, key: &K, t: &Totals) {
    match rows.iter_mut().find(|(k, _)| k == key) {
        Some((_, sum)) => sum.add(t),
        None => rows.push((key.clone(), t.clone())),
    }
}

fn ordered<K: Ord>(mut rows: Vec<(K, Totals)>) -> Vec<(K, Usage)> {
    rows.sort_by(|(ka, a), (kb, b)| {
        (b.cost.total_cmp(&a.cost)).then(b.tokens.total().cmp(&a.tokens.total())).then(ka.cmp(kb))
    });
    rows.into_iter().map(|(k, t)| (k, Usage::from(&t))).collect()
}

/// The window hands it to a background thread.
const _: fn() = || {
    fn send<T: Send + 'static>() {}
    send::<Live>();
};
