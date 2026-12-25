use std::collections::HashMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use rayon::prelude::*;

use crate::cache::Entry;
use crate::event::{Event, Tokens};
use crate::price::{ModelPrice, Prices};
use crate::projects::{Project, Projects};
use crate::scan::{Changes, Scanner};
use crate::sources::Tool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupBy {
    Day,
    Month,
    Model,
    Session,
    Tool,
    /// Whose service answered, for tools that work with several.
    Provider,
    Project,
}

pub struct Filter {
    /// First and last day to count, in `zone`.
    pub since: Option<Date>,
    pub until: Option<Date>,
    pub zone: TimeZone,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub tokens: Tokens,
    pub requests: u64,
    /// Estimated cost in USD at list prices.
    pub cost: f64,
    /// How much more that would be without cached prompts. Models without a
    /// known price are left out.
    pub cache_saved: f64,
    /// Tokens of models without a known price or recorded cost, not in `cost`.
    pub unpriced_tokens: u64,
}

impl Totals {
    pub(crate) fn count(&mut self, e: &Event, cost: Option<f64>, saved: f64) {
        self.cache_saved += saved;
        self.tokens.add(&e.tokens);
        self.requests += u64::from(e.requests);
        match cost {
            Some(cost) => self.cost += cost,
            None => self.unpriced_tokens += e.tokens.total(),
        }
    }

    fn remove(&mut self, other: &Totals) {
        self.tokens.remove(&other.tokens);
        self.requests = self.requests.saturating_sub(other.requests);
        self.cost -= other.cost;
        self.cache_saved -= other.cache_saved;
        self.unpriced_tokens = self.unpriced_tokens.saturating_sub(other.unpriced_tokens);
    }

    pub fn add(&mut self, other: &Totals) {
        self.tokens.add(&other.tokens);
        self.requests += other.requests;
        self.cost += other.cost;
        self.cache_saved += other.cache_saved;
        self.unpriced_tokens += other.unpriced_tokens;
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    /// The day, month, model, session id or tool the row is about.
    pub key: String,
    pub tools: Vec<Tool>,
    /// Models used, the one with the most tokens first.
    pub models: Vec<String>,
    pub first: Timestamp,
    pub last: Timestamp,
    pub totals: Totals,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub rows: Vec<Row>,
    pub total: Totals,
    /// Models that have neither a price nor a recorded cost.
    pub unpriced_models: Vec<String>,
}

#[derive(Default)]
struct Group {
    tools: Vec<Tool>,
    /// Tokens by model.
    models: Vec<(u32, u64)>,
    first: i64,
    last: i64,
    totals: Totals,
}

impl Group {
    fn seen(&mut self, tool: Tool, model: u32, tokens: u64, first: i64, last: i64) {
        if self.models.is_empty() {
            (self.first, self.last) = (first, last);
        }
        self.first = self.first.min(first);
        self.last = self.last.max(last);
        if !self.tools.contains(&tool) {
            self.tools.push(tool);
        }
        match self.models.iter_mut().find(|(m, _)| *m == model) {
            Some((_, n)) => *n += tokens,
            None => self.models.push((model, tokens)),
        }
    }

    fn merge(&mut self, other: Group) {
        for &tool in &other.tools {
            for &(model, tokens) in &other.models {
                // Tokens must be added once, not once per tool.
                let tokens = if tool == other.tools[0] { tokens } else { 0 };
                self.seen(tool, model, tokens, other.first, other.last);
            }
        }
        self.totals.add(&other.totals);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Date(Date),
    Name(u32),
    Session(Tool, u32),
    Tool(Tool),
    Provider(Tool, Option<u32>),
    Project(u32),
}

/// Gives equal texts from different files the same number.
#[derive(Default)]
struct Names<'a> {
    numbers: HashMap<&'a str, u32>,
    names: Vec<&'a str>,
}

impl<'a> Names<'a> {
    fn number(&mut self, name: &'a str) -> u32 {
        *self.numbers.entry(name).or_insert_with(|| {
            self.names.push(name);
            self.names.len() as u32 - 1
        })
    }
}

pub(crate) fn cost(tool: Tool, price: Option<ModelPrice>, e: &Event) -> Option<f64> {
    match tool {
        // Runs on the person's own computer.
        Tool::LmStudio => Some(0.0),
        // A tool that writes 0 for a model without a price does not know it either.
        _ => price.map(|p| p.cost(e)).or(e.recorded_cost.filter(|&c| c > 0.0)),
    }
}

type Three = [Totals; 3];

/// Totals since each of three times, the latest first. Kept, so that a window
/// that asks every few seconds only has to add what is new.
pub(crate) struct Sums {
    starts: [i64; 3],
    pub models: HashMap<(Tool, String), Three>,
    /// For the tools whose logs name one.
    pub providers: HashMap<(Tool, String), Three>,
    /// By the folder the session worked in; empty when unknown.
    pub folders: HashMap<String, Three>,
}

impl Sums {
    pub fn new(scanner: &Scanner, prices: &Prices, starts: [i64; 3]) -> Self {
        let mut sums =
            Self { starts, models: HashMap::new(), providers: HashMap::new(), folders: HashMap::new() };
        scanner.files().for_each(|f| sums.add_file(f, prices));
        sums
    }

    /// Makes up for what changed. `false` if that is not possible.
    pub fn update(&mut self, scanner: &Scanner, prices: &Prices, starts: [i64; 3], news: &Changes) -> bool {
        if starts != self.starts {
            return false;
        }
        for (path, changes) in news {
            let Some(f) = scanner.file(path) else { return false };
            for c in changes {
                if let Some(old) = &c.old {
                    self.change(f, prices, old, Totals::remove);
                }
                self.change(f, prices, &c.new, Totals::add);
            }
        }
        true
    }

    fn change(&mut self, f: &Entry, prices: &Prices, e: &Event, change: fn(&mut Totals, &Totals)) {
        // Each period lies within the next one.
        let Some(smallest) = self.starts.iter().position(|&s| e.ts >= s) else { return };
        let text = |i: u32| f.data.strings[i as usize].clone();
        let price = prices.find(&f.data.strings[e.model as usize]);
        let mut one = Totals::default();
        one.count(e, cost(f.tool, price, e), price.map_or(0.0, |p| p.saved(e)));
        let folder = f.data.folders.iter().find(|(session, _)| *session == e.session);
        let model = self.models.entry((f.tool, text(e.model))).or_default();
        let folder = self.folders.entry(folder.map_or(String::new(), |f| text(f.1))).or_default();
        let provider = e.provider.map(|p| self.providers.entry((f.tool, text(p))).or_default());
        for sums in [Some(model), Some(folder), provider].into_iter().flatten() {
            sums[smallest..].iter_mut().for_each(|t| change(t, &one));
        }
    }

    fn add_file(&mut self, f: &Entry, prices: &Prices) {
        let strings = &f.data.strings;
        // One slot per text of the file; only those that are models, or
        // sessions, fill up.
        type Slot<'a> = Option<(Option<ModelPrice<'a>>, Box<Three>)>;
        let mut own: Vec<Slot> = strings.iter().map(|_| None).collect();
        let mut sessions: Vec<Option<Box<Three>>> = strings.iter().map(|_| None).collect();
        let mut services: HashMap<u32, Three> = HashMap::new();
        for e in f.events() {
            let m = e.model as usize;
            let (price, totals) = own[m].get_or_insert_with(|| (prices.find(&strings[m]), Default::default()));
            let cost = cost(f.tool, *price, &e);
            let saved = price.map_or(0.0, |p| p.saved(&e));
            // Each period lies within the next one, so count in the smallest.
            if let Some(i) = self.starts.iter().position(|&s| e.ts >= s) {
                totals[i].count(&e, cost, saved);
                sessions[e.session as usize].get_or_insert_default()[i].count(&e, cost, saved);
                if let Some(p) = e.provider {
                    services.entry(p).or_default()[i].count(&e, cost, saved);
                }
            }
        }
        for (p, totals) in services {
            add_all(self.providers.entry((f.tool, strings[p as usize].clone())).or_default(), totals);
        }
        for (name, slot) in strings.iter().zip(own) {
            if let Some((_, totals)) = slot {
                add_all(self.models.entry((f.tool, name.clone())).or_default(), *totals);
            }
        }
        for &(session, folder) in &f.data.folders {
            if let Some(totals) = sessions[session as usize].take() {
                add_all(self.folders.entry(strings[folder as usize].clone()).or_default(), *totals);
            }
        }
        for totals in sessions.into_iter().flatten() {
            add_all(self.folders.entry(String::new()).or_default(), *totals);
        }
    }
}

/// Adds what was counted in the smallest period only.
fn add_all(sums: &mut Three, mut more: Three) {
    for i in 1..3 {
        let smaller = more[i - 1].clone();
        more[i].add(&smaller);
    }
    sums.iter_mut().zip(&more).for_each(|(a, b)| a.add(b));
}

/// Adds up the requests a scanner has found.
pub fn build(scanner: &Scanner, prices: &Prices, by: GroupBy, filter: &Filter) -> Report {
    let files: Vec<&Entry> = scanner.files().collect();
    let mut all = Names::default();
    let numbers: Vec<Vec<u32>> = files
        .iter()
        .map(|f| f.data.strings.iter().map(|s| all.number(s)).collect())
        .collect();
    let names = all.names;
    // For each file, the project of each session.
    let mut projects: Vec<Project> = vec![Project::default()];
    let mut project_of: Vec<HashMap<u32, u32>> = files.iter().map(|_| HashMap::new()).collect();
    if by == GroupBy::Project {
        let mut finder = Projects::new(scanner.home());
        for (f, of) in files.iter().zip(&mut project_of) {
            for &(session, folder) in &f.data.folders {
                let project = finder.find(&f.data.strings[folder as usize]);
                let i = projects.iter().position(|p| p == project).unwrap_or_else(|| {
                    projects.push(project.clone());
                    projects.len() - 1
                });
                of.insert(session, i as u32);
            }
        }
    }
    let price: Vec<Option<ModelPrice>> = names.iter().map(|n| prices.find(n)).collect();
    let start = filter.since.and_then(|d| midnight(d, &filter.zone));
    let end = filter
        .until
        .and_then(|d| midnight(d.checked_add(1.day()).ok()?, &filter.zone));

    type Sums = (HashMap<Key, Group>, HashMap<u32, u64>);
    let (groups, unpriced) = files
        .par_iter()
        .zip(&numbers)
        .zip(&project_of)
        .fold(Default::default, |mut sums: Sums, ((f, numbers), project_of)| {
            let mut dates = Dates { zone: &filter.zone, known: HashMap::new() };
            for e in f.events() {
                if start.is_some_and(|s| e.ts < s) || end.is_some_and(|s| e.ts >= s) {
                    continue;
                }
                let model = numbers[e.model as usize];
                let tokens = e.tokens.total();
                let cost = cost(f.tool, price[model as usize], &e);
                let key = match by {
                    GroupBy::Day => Key::Date(dates.of(e.ts)),
                    GroupBy::Month => Key::Date(dates.of(e.ts).first_of_month()),
                    GroupBy::Model => Key::Name(model),
                    GroupBy::Session => Key::Session(f.tool, numbers[e.session as usize]),
                    GroupBy::Tool => Key::Tool(f.tool),
                    GroupBy::Provider => Key::Provider(f.tool, e.provider.map(|p| numbers[p as usize])),
                    GroupBy::Project => Key::Project(project_of.get(&e.session).copied().unwrap_or(0)),
                };
                let group = sums.0.entry(key).or_default();
                group.seen(f.tool, model, tokens, e.ts, e.ts);
                group.totals.count(&e, cost, price[model as usize].map_or(0.0, |p| p.saved(&e)));
                if cost.is_none() {
                    *sums.1.entry(model).or_default() += tokens;
                }
            }
            sums
        })
        .reduce(Default::default, |mut a, b| {
            for (k, g) in b.0 {
                a.0.entry(k).or_default().merge(g);
            }
            for (m, n) in b.1 {
                *a.1.entry(m).or_default() += n;
            }
            a
        });

    let mut report = Report::default();
    let mut unpriced_models: Vec<String> =
        unpriced.keys().map(|&m| names[m as usize].to_owned()).collect();
    unpriced_models.sort();
    report.unpriced_models = unpriced_models;
    for (key, mut g) in groups {
        report.total.add(&g.totals);
        g.tools.sort();
        g.models.sort_by_key(|&(m, n)| (std::cmp::Reverse(n), names[m as usize]));
        report.rows.push(Row {
            key: match key {
                Key::Date(d) if by == GroupBy::Month => d.strftime("%Y-%m").to_string(),
                Key::Date(d) => d.to_string(),
                Key::Name(m) => names[m as usize].to_owned(),
                Key::Session(_, s) => names[s as usize].to_owned(),
                Key::Tool(t) => t.key().to_owned(),
                Key::Provider(t, None) => t.title().to_owned(),
                Key::Provider(t, Some(p)) => format!("{} via {}", t.title(), Tool::provider_title(names[p as usize])),
                Key::Project(0) => "(unknown)".to_owned(),
                Key::Project(p) => projects[p as usize].folder.clone(),
            },
            tools: g.tools,
            models: g.models.iter().map(|&(m, _)| names[m as usize].to_owned()).collect(),
            first: time(g.first),
            last: time(g.last),
            totals: g.totals,
        });
    }
    match by {
        GroupBy::Day | GroupBy::Month => report.rows.sort_by(|a, b| a.key.cmp(&b.key)),
        GroupBy::Session => report.rows.sort_by(|a, b| (a.last, &a.key).cmp(&(b.last, &b.key))),
        GroupBy::Model | GroupBy::Tool | GroupBy::Provider | GroupBy::Project => report.rows.sort_by(|a, b| {
            (b.totals.cost.total_cmp(&a.totals.cost))
                .then(b.totals.tokens.total().cmp(&a.totals.tokens.total()))
                .then(a.key.cmp(&b.key))
        }),
    }
    report
}

pub(crate) fn time(ms: i64) -> Timestamp {
    Timestamp::from_millisecond(ms).unwrap_or_default()
}

pub(crate) fn midnight(d: Date, zone: &TimeZone) -> Option<i64> {
    Some(d.to_zoned(zone.clone()).ok()?.timestamp().as_millisecond())
}

/// Dates by quarter of an hour. No time zone changes its offset in between.
struct Dates<'a> {
    zone: &'a TimeZone,
    known: HashMap<i64, Date>,
}

impl Dates<'_> {
    fn of(&mut self, ms: i64) -> Date {
        let zone = self.zone;
        *self
            .known
            .entry(ms.div_euclid(15 * 60 * 1000))
            .or_insert_with(|| time(ms).to_zoned(zone.clone()).date())
    }
}
