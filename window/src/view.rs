//! What every skin draws, worked out once.

use jiff::{Timestamp, Zoned, tz::TimeZone};
use tokhog_core::{self as core, Forecast, Period, Session, Usage, Window};

use crate::hogs::Hogs;
use crate::life::Life;
use crate::settings::Settings;
use crate::worker::News;

/// What stands in place of an amount of money.
pub const HIDDEN: &str = "$\u{2022}\u{2022}\u{2022}";

thread_local! {
    /// Kept here instead of handed to all that draws, so that no place can forget it.
    /// All drawing happens on one thread.
    static PRIVATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Hides money and the names of projects from now on, or shows them again.
pub fn set_private(on: bool) {
    PRIVATE.set(on);
}

pub fn is_private() -> bool {
    PRIVATE.get()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Group {
    Tools,
    Models,
    Projects,
}

/// What the window shows.
#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Numbers,
    /// Everything that is not a total.
    More,
    /// The living hog with its race and trophies.
    Hog,
    Settings,
}

/// Where the person is, changed by clicks in a skin.
pub struct Nav {
    /// Today, this month or all time.
    pub period: usize,
    pub group: Group,
    /// Every row instead of the largest few.
    pub all: bool,
    pub page: Page,
    /// Asks for the small window.
    pub mini: bool,
    /// A new version was found and the person has not seen the page about it.
    pub new_version: bool,
    pub close: bool,
    /// Asks to hide or show money and names.
    pub private: bool,
    /// The living hog, whose head is the logo.
    pub life: Life,
    pub hogs: Hogs,
}

pub struct Row {
    pub name: String,
    pub usage: Usage,
    /// Still being read, so too low.
    pub unfinished: bool,
}

/// How much of a plan is used up.
pub struct Limit {
    pub tool: &'static str,
    /// Such as "5 hours" or "week".
    pub window: String,
    /// From 0 to 1, like `time`, the part of the window that has gone by.
    pub used: f32,
    pub time: f32,
    /// Used up, or it will be before it resets.
    pub hot: bool,
    pub resets: String,
    /// The most important end: when it runs out, or else when it resets.
    pub end: String,
    /// The same for narrow places.
    pub brief: String,
}

pub struct Alert {
    pub title: String,
    pub text: String,
}

pub struct View {
    pub title: String,
    pub total: Usage,
    /// The most tokens first.
    pub rows: Vec<Row>,
    pub groups: Vec<Group>,
    /// What matters most about the limits, if one is running out.
    pub headline: Option<(String, String)>,
    pub limits: Vec<Limit>,
    /// Which limits may have changed since they were last seen.
    pub as_of: Option<String>,
    pub cache_saved: Option<f64>,
    /// Spent, and the most the person wants to spend.
    pub budget: Option<(f64, f64)>,
    pub alert: Option<Alert>,
    /// What is being read, and how far that is.
    pub reading: Option<(String, Option<f32>)>,
    pub problems: String,
    pub decimals: usize,
    pub sample: bool,
}

impl View {
    pub fn new(news: &News, settings: &Settings, nav: &Nav) -> Self {
        let reading = news.reading.as_ref();
        let snapshot = &news.snapshot;
        let period: &Period = [&snapshot.today, &snapshot.month, &snapshot.all][nav.period];
        let unfinished = reading.map_or(&[][..], |r| &r.unfinished);
        let rows = match nav.group {
            Group::Tools => {
                rows((period.by_tool.iter()).map(|(t, u)| (t.title(), u, unfinished.contains(t))))
            }
            Group::Models => rows(period.by_model.iter().map(|(m, u)| (model(m), u, false))),
            Group::Projects => projects(period.by_project.iter().map(|(p, u)| {
                let name = if p.name.is_empty() {
                    "No project"
                } else {
                    &p.name
                };
                (name, u, false)
            })),
        };
        let now = Timestamp::now().as_millisecond();
        let spent = |p: &Period| p.total.cost_usd.unwrap_or(0.0);
        let budgets = [
            ("daily", spent(&snapshot.today), settings.budgets[0]),
            ("monthly", spent(&snapshot.month), settings.budgets[1]),
        ];
        let alert = news.spikes.first().map(|s| spike(s, settings.decimals));
        Self {
            title: title(nav.period),
            total: period.total,
            rows,
            groups: vec![Group::Tools, Group::Models, Group::Projects],
            headline: headline(&news.limits, now),
            limits: news.limits.iter().map(|l| limit(l, now)).collect(),
            as_of: as_of(&news.limits, now),
            cache_saved: period.total.cache_saved_usd.filter(|saved| *saved > 0.0),
            budget: budgets
                .get(nav.period)
                .and_then(|&(_, spent, most)| Some((spent, most?))),
            alert: alert.or_else(|| budgets.into_iter().find_map(near_budget)),
            reading: reading.map(describe),
            // They name files and folders.
            problems: match news.problems.len() {
                1.. if is_private() => "Some logs could not be read.".into(),
                _ => news.problems.join("\n"),
            },
            decimals: settings.decimals,
            sample: false,
        }
    }

    pub fn cost(&self, usage: &Usage) -> String {
        cost(usage, self.decimals)
    }

    /// For places without room for all the decimals.
    pub fn short_cost(&self, usage: &Usage) -> String {
        cost(usage, self.decimals.min(2))
    }

    pub fn money(&self, dollars: f64) -> String {
        money(dollars, self.decimals)
    }

    /// The rows to show, and what to call the way to the others if there is one.
    pub fn shown(&self, most: usize, nav: &Nav) -> (&[Row], Option<String>) {
        if self.rows.len() <= most + 1 {
            return (&self.rows, None);
        }
        if nav.all {
            return (&self.rows, Some("Show fewer".into()));
        }
        let (shown, rest) = self.rows.split_at(most);
        (shown, Some(format!("Show {} more", rest.len())))
    }

    /// Part of all tokens that is priced, in words, if not everything is.
    pub fn unpriced(&self) -> Option<String> {
        unpriced(self.total.unpriced_tokens)
    }

    /// What to say when there is nothing to list.
    pub fn nothing(&self, nav: &Nav) -> &'static str {
        match nav.period {
            _ if self.reading.is_some() => "Numbers appear here as they are found.",
            0 => "No usage found today yet.",
            1 => "No usage found this month yet.",
            _ => "No usage found on this computer. Settings lists the tools it looks for.",
        }
    }
}

/// What to say beside a sum that leaves out this many tokens.
pub fn unpriced(tokens: u64) -> Option<String> {
    (tokens > 0).then(|| format!("{} tokens have no known price", short(tokens)))
}

/// A model's name for the screen. A program that runs models on this computer can give
/// one the place of its file as a name, which tells more than private mode may.
pub fn model(name: &str) -> &str {
    if is_private() { bare_model(name) } else { name }
}

/// Without the seller, or the folders, in front. For pictures, which people share.
pub fn bare_model(name: &str) -> &str {
    let is_mark = |c| c == '/' || c == '\\';
    let name = name.trim_end_matches(is_mark);
    name.rsplit(is_mark).next().unwrap_or_default()
}

/// A folder for people to read, with `~` for their own.
pub fn folder(path: &std::path::Path, env: &core::Env) -> String {
    // One that the person chose can have a client's name in it.
    if is_private() && env.folders.iter().any(|(_, f)| f == path) {
        return "a folder".into();
    }
    match path.strip_prefix(&env.home) {
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        _ if is_private() => "a folder".into(),
        Err(_) => path.display().to_string(),
    }
}

/// Why a tool is, or is not, among the numbers.
pub fn found(tool: core::Tool, env: &core::Env, has_folder: bool, news: &News) -> String {
    let used = |p: &Period| p.by_tool.iter().any(|(t, u)| *t == tool && tokens(u) > 0);
    if used(&news.snapshot.today) {
        return "Found, last used today".into();
    }
    let days = news.story.iter().flat_map(|s| &s.days);
    if let Some(day) = days.rev().find(|d| d.tools.iter().any(|(t, _)| *t == tool)) {
        let form = if day.date.year() == Zoned::now().year() {
            "%-d %b"
        } else {
            "%-d %b %Y"
        };
        return format!("Found, last used {}", day.date.strftime(form));
    }
    if used(&news.snapshot.all) {
        return "Found".into();
    }
    if tool == core::Tool::Cursor {
        return "Import a usage file below to count it".into();
    }
    if has_folder && news.reading.is_some() {
        return "Found, its logs are being read".into();
    }
    if has_folder {
        return "Found, but nothing in its logs to count yet".into();
    }
    // Cline alone has a dozen places. One is enough of a hint, if this system has it.
    let is_elsewhere = |r: &&std::path::PathBuf| {
        let has = |name: &str| r.iter().any(|part| part == name);
        has("AppData") && !cfg!(windows) || has("Library") && !cfg!(target_os = "macos")
    };
    // One set by a variable can have a client's name in it too.
    let plain = core::Env {
        home: env.home.clone(),
        vars: Default::default(),
        folders: vec![],
        removed: vec![],
    };
    let roots = tool.roots(if is_private() { &plain } else { env });
    let usual = roots.iter().find(|r| !is_elsewhere(r)).or(roots.first());
    let usual = usual.map(|r| folder(r, env)).unwrap_or_default();
    format!("No logs found, for example in {usual}")
}

pub fn window(window: Window) -> String {
    match window {
        Window::FiveHour => "5 hours".to_owned(),
        Window::Week => "week".to_owned(),
        Window::Month => "month".to_owned(),
        Window::Minutes(n) if n >= 48 * 60 => format!("{} days", n / 1440),
        Window::Minutes(n) => format!("{} hours", n.div_ceil(60)),
    }
}

fn limit(l: &core::Limit, now: i64) -> Limit {
    let window = window(l.window);
    let window = match &l.name {
        Some(name) => format!("{name} {window}"),
        None => window,
    };
    let (time, left) = match (l.began_at, l.resets_at) {
        (Some(from), Some(to)) => {
            let part = (now - from) as f32 / (to - from).max(1) as f32;
            (part.clamp(0.0, 1.0), Some(until(to - now)))
        }
        _ => (0.0, None),
    };
    let resets = match &left {
        Some(left) => format!("resets in {left}"),
        None => "not started".into(),
    };
    let left = left.unwrap_or_default();
    let (hot, end, brief) = match l.forecast {
        Forecast::UsedUp => (true, "used up".into(), format!("back in {left}")),
        Forecast::RunsOut(at) => {
            let at = clock(at, now);
            (true, format!("runs out {at}"), format!("out {at}"))
        }
        Forecast::Lasts | Forecast::Unknown => (false, resets.clone(), left),
    };
    Limit {
        tool: l.tool.title(),
        window,
        used: (l.used_percent / 100.0) as f32,
        time,
        hot,
        resets,
        end,
        brief,
    }
}

/// The limit that stops the person first.
fn headline(limits: &[core::Limit], now: i64) -> Option<(String, String)> {
    let first = limits
        .iter()
        .filter_map(|l| match l.forecast {
            Forecast::UsedUp => Some((now, l)),
            Forecast::RunsOut(at) => Some((at, l)),
            _ => None,
        })
        .min_by_key(|(at, _)| *at)?;
    let (at, l) = first;
    let tool = l.tool.title();
    let shown = limit(l, now);
    let left = until(l.resets_at.unwrap_or(now) - now);
    let window = shown.window.replace(" hours", "-hour");
    let about = if l.is_estimate() { "An estimate. " } else { "" };
    Some(if l.forecast == Forecast::UsedUp {
        let small = format!("{about}The {window} limit resets in {left}.");
        (format!("{tool}\nis used up"), small)
    } else {
        let small = format!("{about}At this pace, before the {window} limit resets in {left}.");
        let at = clock(at, now);
        // "at 18:40", but "Fri 18:40" and "14 Jan 18:40".
        let at = if at.len() == "18:40".len() {
            format!("at {at}")
        } else {
            at
        };
        (format!("{tool} runs out\n{at}"), small)
    })
}

/// Limits that a tool told a while ago, since it tells only when used, and those
/// that are only estimates.
fn as_of(limits: &[core::Limit], now: i64) -> Option<String> {
    const OLD: i64 = 15 * 60_000;
    let mut words: Vec<String> = limits
        .iter()
        .filter(|l| l.is_estimate() || now - l.seen_at > OLD)
        .map(|l| {
            let tool = l.tool.title();
            if l.is_estimate() {
                format!("{tool} is an estimate")
            } else {
                format!("{tool} as of {}", clock(l.seen_at, now))
            }
        })
        .collect();
    words.dedup();
    (!words.is_empty()).then(|| words.join(", "))
}

fn spike(s: &Session, decimals: usize) -> Alert {
    let now = s.last_ten_minutes.cost_usd.unwrap_or(0.0);
    let usual = s.spike_over_usd.unwrap_or(0.0);
    let title = if usual > 0.0 && now / usual < 1000.0 {
        format!("Unusual: {:.0} times your normal use", now / usual)
    } else {
        "Unusual use".into()
    };
    let project = if s.project.name.is_empty() || is_private() {
        String::new()
    } else {
        format!(" in {}", s.project.name)
    };
    let spent = money(now, decimals.min(2));
    Alert {
        title,
        text: format!("{}{project}, {spent} in 10 minutes", s.tool.title()),
    }
}

fn near_budget((name, spent, most): (&str, f64, Option<f64>)) -> Option<Alert> {
    let most = most?;
    (spent >= most * 0.8).then(|| Alert {
        title: if spent >= most {
            format!("Your {name} budget is used up")
        } else {
            format!("Your {name} budget is almost used up")
        },
        text: format!("{} of {}", money(spent, 2), money(most, 2)),
    })
}

/// The most used limit, and whether it is an estimate.
pub fn most_used(limits: &[core::Limit]) -> Option<(Limit, bool)> {
    let now = Timestamp::now().as_millisecond();
    let most = limits
        .iter()
        .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))?;
    Some((limit(most, now), most.is_estimate()))
}

/// The same for the icon by the clock: its percent, whether it is running out, and
/// words.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn for_tray(limits: &[core::Limit]) -> Option<(u32, bool, String)> {
    let (shown, estimated) = most_used(limits)?;
    let percent = (shown.used * 100.0).round() as u32;
    let about = if estimated { "about " } else { "" };
    let words = format!("{} {}: {about}{percent}% used", shown.tool, shown.window);
    Some((percent, shown.hot, words))
}

/// A name for each warning that holds now. It stays the same until the thing
/// warned about is over.
pub fn warnings(news: &News, settings: &Settings) -> Vec<String> {
    let running_out = news
        .limits
        .iter()
        .filter(|l| matches!(l.forecast, Forecast::RunsOut(_) | Forecast::UsedUp));
    let mut list: Vec<String> = running_out
        .map(|l| format!("{} {:?} {:?}", l.tool.key(), l.name, l.window))
        .collect();
    list.extend(news.spikes.iter().map(|s| s.id.clone()));
    let periods = [&news.snapshot.today, &news.snapshot.month];
    for ((period, most), name) in periods
        .iter()
        .zip(settings.budgets)
        .zip(["daily", "monthly"])
    {
        let alert = near_budget((name, period.total.cost_usd.unwrap_or(0.0), most));
        list.extend(alert.map(|a| a.title));
    }
    list
}

/// "3 d 4 h", "1 h 50 m" or "12 m".
fn until(ms: i64) -> String {
    let minutes = (ms.max(0) + 59_999) / 60_000;
    let (d, h, m) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    match (d, h) {
        (0, 0) => format!("{m} m"),
        (0, _) => format!("{h} h {m} m"),
        _ => format!("{d} d {h} h"),
    }
}

/// The time of day, with the weekday unless it is today. That would mean several days
/// if it is most of a week away, so then with the date.
fn clock(ms: i64, now: i64) -> String {
    let zone = TimeZone::system();
    let at = |ms| {
        let time = Timestamp::from_millisecond(ms).unwrap_or_default();
        time.to_zoned(zone.clone())
    };
    let (then, now) = (at(ms), at(now));
    let form = if then.date() == now.date() {
        "%H:%M"
    } else if (then.date() - now.date()).get_days().abs() < 6 {
        "%a %H:%M"
    } else {
        "%-d %b %H:%M"
    };
    then.strftime(form).to_string()
}

fn title(period: usize) -> String {
    let now = Zoned::now();
    match period {
        0 => now.strftime("%A %-d %B").to_string(),
        1 => now.strftime("%B %Y").to_string(),
        _ => "All time".into(),
    }
}

fn rows<'a>(list: impl Iterator<Item = (&'a str, &'a Usage, bool)>) -> Vec<Row> {
    let mut rows: Vec<Row> = list
        .filter(|(_, usage, _)| tokens(usage) > 0)
        .map(|(name, usage, unfinished)| Row {
            name: name.to_owned(),
            usage: *usage,
            unfinished,
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(tokens(&r.usage)));
    rows
}

/// In private, the largest is "Project 1" and so on.
fn projects<'a>(list: impl Iterator<Item = (&'a str, &'a Usage, bool)>) -> Vec<Row> {
    let mut rows = rows(list);
    if is_private() {
        for (i, row) in rows.iter_mut().enumerate() {
            row.name = format!("Project {}", i + 1);
        }
    }
    rows
}

fn describe(reading: &crate::worker::Reading) -> (String, Option<f32>) {
    let names: Vec<&str> = reading.unfinished.iter().map(|t| t.title()).collect();
    let what = match names[..] {
        [] => "your logs".to_owned(),
        [one] => one.to_owned(),
        [one, two] => format!("{one} and {two}"),
        [one, ..] => format!("{one} and {} other tools", names.len() - 1),
    };
    if reading.total_bytes == 0 {
        return (format!("Reading {what}..."), None);
    }
    let part = (reading.done_bytes as f32 / reading.total_bytes as f32).min(1.0);
    (
        format!("Reading {what}, {:.0}%", (part * 100.0).floor()),
        Some(part),
    )
}

pub fn tokens(usage: &Usage) -> u64 {
    usage.input + usage.output + usage.cache_read + usage.cache_write
}

fn cost(usage: &Usage, decimals: usize) -> String {
    usage
        .cost_usd
        .map_or("no price".into(), |dollars| money(dollars, decimals))
}

pub fn money(dollars: f64, decimals: usize) -> String {
    if is_private() {
        return HIDDEN.into();
    }
    let smallest = 1.0 / 10f64.powi(decimals as i32);
    if dollars > 0.0 && dollars < smallest / 2.0 {
        // Never shows a small cost as nothing.
        return format!("<${smallest:.decimals$}");
    }
    let text = format!("{dollars:.decimals$}");
    let whole = text.split('.').next().unwrap_or_default().len();
    format!("${}{}", group_digits(&text[..whole]), &text[whole..])
}

pub fn short(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        // Up to what would round to 1000.0.
        1_000..999_950 => format!("{:.1}K", n as f64 / 1e3),
        999_950..999_950_000 => format!("{:.1}M", n as f64 / 1e6),
        _ => format!("{:.1}B", n as f64 / 1e9),
    }
}

pub fn group_digits(digits: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Made-up numbers that fill every part of a skin, for pictures.
pub fn sample(decimals: usize, nav: &Nav) -> View {
    let usage = |millions: f64, dollars| Usage {
        cache_read: (millions * 1e6) as u64,
        cost_usd: Some(dollars),
        ..Usage::default()
    };
    let list: &[(&str, f64, f64)] = match nav.group {
        Group::Tools => &[
            ("Claude Code", 19.8, 9.6140),
            ("Codex", 11.4, 5.0825),
            ("OpenCode", 6.1, 2.3310),
            ("Gemini CLI", 2.4, 0.9087),
            ("Copilot CLI", 0.9, 0.3120),
            ("Kimi", 0.3, 0.1010),
            ("Qwen Code", 0.2, 0.0580),
            ("Cline", 0.1, 0.0300),
        ],
        Group::Models => &[
            ("claude-opus-5-6", 21.0, 12.1000),
            ("gpt-6.2-sol", 11.4, 5.0825),
            ("claude-haiku-5-5", 8.8, 1.2547),
        ],
        Group::Projects => &[
            ("web-shop", 24.1, 11.2047),
            ("tokhog", 12.6, 5.3315),
            ("notes", 4.5, 1.9010),
        ],
    };
    let limit = |tool, window: &str, used, time, left: &str, out: Option<&str>| Limit {
        tool,
        window: window.into(),
        used,
        time,
        hot: out.is_some(),
        resets: format!("resets in {left}"),
        end: out.map_or(format!("resets in {left}"), |at| format!("runs out {at}")),
        brief: out.map_or(left.into(), |at| format!("out {at}")),
    };
    View {
        title: title(nav.period),
        total: usage(41.2, 18.4372),
        rows: list
            .iter()
            .map(|&(name, millions, dollars)| Row {
                name: name.into(),
                usage: usage(millions, dollars),
                unfinished: false,
            })
            .collect(),
        groups: vec![Group::Tools, Group::Models, Group::Projects],
        headline: Some((
            "Codex runs out\nFri 23:00".into(),
            "At this pace, before the week limit resets in 2 d 6 h.".into(),
        )),
        as_of: None,
        limits: vec![
            limit("Claude Code", "5 hours", 0.64, 0.63, "1 h 50 m", None),
            limit("Claude Code", "week", 0.41, 0.55, "3 d 4 h", None),
            limit("Codex", "5 hours", 0.22, 0.37, "3 h 10 m", None),
            limit("Codex", "week", 0.78, 0.68, "2 d 6 h", Some("Fri 23:00")),
        ],
        cache_saved: Some(61.2050),
        budget: Some((18.4372, 25.0)),
        alert: Some(Alert {
            title: "Unusual: 4 times your normal session".into(),
            text: "Codex in project web-shop".into(),
        }),
        reading: None,
        problems: String::new(),
        decimals,
        sample: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_place_on_the_disk_is_left_out() {
        for (name, bare) in [
            ("gpt-5.4", "gpt-5.4"),
            ("openai/gpt-5.4", "gpt-5.4"),
            ("/home/me/secret/a.gguf", "a.gguf"),
            ("C:\\Users\\me\\secret\\a.gguf", "a.gguf"),
            ("C:\\secret\\model\\", "model"),
            ("", ""),
        ] {
            assert_eq!(bare_model(name), bare);
        }
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(group_digits("999"), "999");
        assert_eq!(group_digits("1840000"), "1,840,000");
        assert_eq!(short(999), "999");
        assert_eq!(short(1_300), "1.3K");
        assert_eq!(short(999_949), "999.9K");
        assert_eq!(short(999_950), "1.0M");
        assert_eq!(short(999_950_000), "1.0B");
        assert_eq!(short(388_000_000), "388.0M");
    }

    #[test]
    fn costs_are_never_shown_as_less_than_they_are_known() {
        let usage = |cost_usd| Usage {
            cost_usd,
            ..Usage::default()
        };
        assert_eq!(cost(&usage(None), 2), "no price");
        assert_eq!(cost(&usage(Some(0.0003)), 2), "<$0.01");
        assert_eq!(cost(&usage(Some(0.0003)), 4), "$0.0003");
        assert_eq!(cost(&usage(Some(5213.6)), 0), "$5,214");
        assert_eq!(cost(&usage(Some(5213.6)), 2), "$5,213.60");
    }

    #[test]
    fn limits_say_what_ends_first() {
        const HOUR: i64 = 3_600_000;
        let now = Timestamp::now().as_millisecond();
        let week = core::Limit {
            tool: core::Tool::Codex,
            plan: None,
            name: None,
            window: Window::Week,
            used_percent: 78.0,
            began_at: Some(now - 114 * HOUR),
            resets_at: Some(now + 54 * HOUR),
            seen_at: now,
            forecast: Forecast::RunsOut(now + 32 * HOUR),
        };
        let short = core::Limit {
            window: Window::FiveHour,
            began_at: None,
            resets_at: None,
            forecast: Forecast::Unknown,
            used_percent: 0.0,
            seen_at: now - 2 * HOUR,
            ..week.clone()
        };
        let shown = limit(&week, now);
        assert!(shown.hot && shown.end.starts_with("runs out "));
        assert_eq!(shown.resets, "resets in 2 d 6 h");
        assert!((shown.time - 0.679).abs() < 0.001);
        assert_eq!(limit(&short, now).end, "not started");
        assert!(headline(std::slice::from_ref(&short), now).is_none());
        let both = [short, week];
        let (large, small) = headline(&both, now).unwrap();
        assert!(large.starts_with("Codex runs out"));
        assert!(small.contains("the week limit resets in 2 d 6 h"));
        assert!(as_of(&both, now).unwrap().starts_with("Codex as of "));
        assert!(as_of(&both[1..], now).is_none());
        assert_eq!(until(90 * 60_000), "1 h 30 m");
    }

    #[test]
    fn tells_why_a_tool_is_missing() {
        let env = core::Env {
            home: "/home/me".into(),
            vars: Default::default(),
            folders: vec![],
            removed: vec![],
        };
        let mut news = News {
            snapshot: Default::default(),
            limits: vec![],
            sessions: vec![],
            spikes: vec![],
            extras: None,
            story: None,
            problems: vec![],
            reading: None,
            took: Default::default(),
        };
        let words = |tool, has_folder, news: &News| found(tool, &env, has_folder, news);
        use self::core::Tool::{Codex, Cursor, OpenCode};
        let missing = words(OpenCode, false, &news).replace('\\', "/");
        assert_eq!(
            missing,
            "No logs found, for example in ~/.local/share/opencode"
        );
        assert!(words(Cursor, false, &news).starts_with("Import"));
        let mut own = env.clone();
        let place = "/home/me/clients/acme/.claude".to_owned();
        own.vars.insert("CLAUDE_CONFIG_DIR".into(), place);
        let claude = self::core::Tool::Claude;
        assert!(found(claude, &own, false, &news).contains("acme"));
        set_private(true);
        assert!(!found(claude, &own, false, &news).contains("acme"));
        set_private(false);
        assert!(words(Codex, true, &news).contains("nothing in its logs"));
        news.reading = Some(Default::default());
        assert!(!words(Codex, true, &news).contains("nothing in its logs"));
        news.reading = None;
        let day = crate::trophies::tests::day(jiff::civil::date(2025, 3, 22), Codex, 10, 9);
        news.story = Some(std::sync::Arc::new(core::Story {
            days: vec![day],
            years: vec![],
        }));
        assert_eq!(words(Codex, true, &news), "Found, last used 22 Mar 2025");
    }

    #[test]
    fn a_time_far_away_has_its_date() {
        const DAY: i64 = 24 * 3_600_000;
        let now: Zoned = "2026-12-24T12:00:00[UTC]".parse().unwrap();
        let now = now.timestamp().as_millisecond();
        let is_date = |days: i64| clock(now + days * DAY, now).contains(['N', 'D', 'J']);
        assert_eq!(clock(now, now).len(), 5);
        assert!(![-5, -1, 1, 5].into_iter().any(is_date));
        assert!([-40, -6, 6, 7, 21].into_iter().all(is_date));
        let limit = core::Limit {
            tool: core::Tool::Codex,
            plan: None,
            name: None,
            window: Window::Month,
            used_percent: 78.0,
            began_at: Some(now - 9 * DAY),
            resets_at: Some(now + 21 * DAY),
            seen_at: now,
            forecast: Forecast::RunsOut(now + 14 * DAY),
        };
        let (large, _) = headline(&[limit], now).unwrap();
        assert!(large.starts_with("Codex runs out\n7 Jan "), "{large}");
    }

    #[test]
    fn budgets_warn_from_four_fifths() {
        assert!(near_budget(("daily", 7.9, Some(10.0))).is_none());
        assert!(near_budget(("daily", 8.0, None)).is_none());
        let close = near_budget(("daily", 8.0, Some(10.0))).unwrap();
        assert_eq!(close.title, "Your daily budget is almost used up");
        let over = near_budget(("daily", 11.0, Some(10.0))).unwrap();
        assert_eq!(over.title, "Your daily budget is used up");
    }

    #[test]
    fn rows_are_in_order_of_tokens_without_empty_ones() {
        let usage = |input, dollars| Usage {
            input,
            cost_usd: Some(dollars),
            ..Usage::default()
        };
        let list = [
            ("dear", usage(5, 9.0)),
            ("much", usage(8, 1.0)),
            ("none", usage(0, 0.0)),
        ];
        let sorted = rows(list.iter().map(|(n, u)| (*n, u, false)));
        let names: Vec<&str> = sorted.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["much", "dear"]);
    }

    #[test]
    fn private_mode_hides_money_and_names() {
        let used = |n| Usage {
            input: n,
            ..Usage::default()
        };
        let (a, b) = (used(5), used(9));
        let list = || [("secret", &a, false), ("other", &b, false)].into_iter();
        assert_eq!(projects(list())[0].name, "other");
        assert_eq!(money(3.0, 2), "$3.00");
        set_private(true);
        assert_eq!(projects(list())[1].name, "Project 2");
        assert_eq!(money(3.0, 2), HIDDEN);
        assert_eq!(money(0.0, 2), HIDDEN);
        let budget = near_budget(("daily", 9.0, Some(10.0))).unwrap();
        assert!(!budget.text.contains(|c: char| c.is_ascii_digit()));
        set_private(false);
    }
}
