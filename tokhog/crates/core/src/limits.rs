//! How much of a plan is used up, and whether it will last.

use std::collections::{BTreeMap, HashMap};

use crate::estimate::{self, CommandCodePlan};
use crate::scan::Scanner;
use crate::sources::Tool;
use crate::told::{Kept, SAME_WINDOW};

const MINUTE: i64 = 60_000;
/// A tool not used for this long may not have the plan any more.
const FORGET: i64 = 35 * 24 * 60 * MINUTE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Window {
    FiveHour,
    Week,
    Month,
    Minutes(u32),
}

impl Window {
    fn of(minutes: u32) -> Self {
        match minutes {
            300 => Window::FiveHour,
            10_080 => Window::Week,
            // Some months are longer than others.
            40_320..=44_640 => Window::Month,
            other => Window::Minutes(other),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forecast {
    /// Too early to tell, or nothing used since the last reset.
    Unknown,
    /// At this pace it lasts until the reset.
    Lasts,
    /// At this pace it is used up at this Unix time in milliseconds.
    RunsOut(i64),
    UsedUp,
}

/// All times are Unix times in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub tool: Tool,
    /// The plan as the tool calls it, such as `plus`.
    pub plan: Option<String>,
    /// Set for limits of their own beside the normal one, such as for one model.
    pub name: Option<String>,
    pub window: Window,
    pub used_percent: f64,
    /// `None` after a reset, until the tool is used again.
    pub began_at: Option<i64>,
    pub resets_at: Option<i64>,
    /// The tool tells only while it is used, so this is how old the news is.
    pub seen_at: i64,
    pub forecast: Forecast,
}

impl Limit {
    /// Worked out from the logs, which can miss use on other computers and
    /// special prices. The other limits come from the tool or its service.
    pub fn is_estimate(&self) -> bool {
        self.tool == Tool::CommandCode
    }
}

struct Point<'a> {
    first: i64,
    last: i64,
    used: f64,
    resets_at: i64,
    plan: Option<&'a str>,
    name: Option<&'a str>,
}

/// Command Code's limits, from what was spent there.
pub(crate) fn estimated(plan: CommandCodePlan, spent: &[(i64, f64)], now: i64) -> Vec<Limit> {
    let one = |(minutes, usd): (u32, f64)| {
        let (began, sums) = estimate::window(spent, minutes, now)?;
        let point = |&(at, sum): &(i64, f64)| Point {
            first: at,
            last: at,
            used: (sum / usd * 100.0).min(100.0),
            resets_at: began + i64::from(minutes) * MINUTE,
            plan: Some(plan.title()),
            name: None,
        };
        limit(Tool::CommandCode, minutes, true, sums.iter().map(point).collect(), now)
    };
    plan.windows().into_iter().filter_map(one).collect()
}

/// Sorted by tool, then the normal limit before others, then the short window
/// before the long one.
pub(crate) fn limits(scanner: &Scanner, told: &[Kept], now: i64) -> Vec<Limit> {
    // By tool, limit and window length.
    let mut series: BTreeMap<(Tool, &str, u32), Vec<Point>> = BTreeMap::new();
    for f in scanner.files().filter(|f| f.tool == Tool::Codex) {
        let text = |i: u32| f.data.strings[i as usize].as_str();
        for r in &f.data.limits {
            series.entry((Tool::Codex, text(r.limit), r.minutes)).or_default().push(Point {
                first: r.first,
                last: r.last,
                used: r.used.into(),
                resets_at: r.resets_at,
                plan: r.plan.map(text),
                name: r.name.map(text),
            });
        }
    }
    for k in told {
        let points = k.used.iter().zip(1..).map(|(&(at, used), i)| Point {
            first: at,
            last: k.used.get(i).map_or(k.seen_at, |next| next.0),
            used,
            resets_at: k.resets_at,
            plan: k.plan.as_deref(),
            name: k.name.as_deref(),
        });
        series.entry((k.tool, &k.id, k.minutes)).or_default().extend(points);
    }
    // A window that its limit no longer reports is gone from the plan.
    let mut newest = HashMap::new();
    for ((tool, limit, _), points) in &series {
        let last = points.iter().map(|p| p.last).max().unwrap_or(0);
        let known = newest.entry((*tool, *limit)).or_insert(last);
        *known = last.max(*known);
    }

    let mut out: Vec<Limit> = series
        .into_iter()
        .filter_map(|((tool, id, minutes), points)| {
            let last = points.iter().map(|p| p.last).max()?;
            // Codex names its normal limit so, whether told or in the logs.
            let normal = if tool == Tool::Codex { id == "codex" } else { points.last()?.name.is_none() };
            (last == newest[&(tool, id)]).then(|| limit(tool, minutes, normal, points, now))?
        })
        .collect();
    out.sort_by(|a, b| (a.tool, &a.name, a.window).cmp(&(b.tool, &b.name, b.window)));
    out
}

fn limit(tool: Tool, minutes: u32, normal: bool, mut points: Vec<Point>, now: i64) -> Option<Limit> {
    points.sort_by_key(|p| (p.last, p.first));
    let latest = points.last()?;
    let (seen_at, resets_at, used) = (latest.last, latest.resets_at, latest.used);
    if now - seen_at > FORGET {
        return None;
    }
    let mut limit = Limit {
        tool,
        plan: latest.plan.map(str::to_owned),
        name: (!normal).then(|| latest.name.unwrap_or("other").to_owned()),
        window: Window::of(minutes),
        used_percent: used,
        began_at: Some(resets_at - i64::from(minutes) * MINUTE),
        resets_at: Some(resets_at),
        seen_at,
        forecast: Forecast::Unknown,
    };
    if resets_at <= now {
        limit.used_percent = 0.0;
        (limit.began_at, limit.resets_at) = (None, None);
        return normal.then_some(limit);
    }
    points.retain(|p| (p.resets_at - resets_at).abs() < SAME_WINDOW);
    points.sort_by_key(|p| p.first);
    limit.forecast = forecast(&points, i64::from(minutes) * MINUTE, resets_at, used, now);
    Some(limit)
}

/// Goes on at the pace of the last fifth of the window: an hour of five, a day
/// and a half of a week. A break counts, so the forecast relaxes during one.
fn forecast(points: &[Point], length: i64, resets_at: i64, used: f64, now: i64) -> Forecast {
    if used >= 100.0 {
        return Forecast::UsedUp;
    }
    let began = resets_at - length;
    let look_back = now - length / 5;
    let (from, before) = if look_back <= began {
        (began, 0.0)
    } else {
        match points.iter().rfind(|p| p.first <= look_back) {
            Some(p) => (look_back, p.used),
            // Nothing was noted before. What was used by then is unknown.
            None => points.first().map_or((now, used), |p| (p.first, p.used)),
        }
    };
    if now - from < length / 30 {
        return Forecast::Unknown;
    }
    let pace = (used - before).max(0.0) / (now - from) as f64;
    let out = now as f64 + (100.0 - used) / pace;
    if out < resets_at as f64 { Forecast::RunsOut(out as i64) } else { Forecast::Lasts }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * MINUTE;

    fn five_hours(readings: &[(i64, f64)], now: i64) -> Limit {
        let point = |&(at, used)| Point { first: at, last: at, used, resets_at: 5 * HOUR, plan: None, name: None };
        limit(Tool::Codex, 300, true, readings.iter().map(point).collect(), now).unwrap()
    }

    #[test]
    fn follows_the_pace_of_the_last_hour() {
        // Half used in the first hour: the other half goes in the second.
        assert_eq!(five_hours(&[(HOUR, 50.0)], HOUR).forecast, Forecast::RunsOut(2 * HOUR));
        // 10 percent an hour lately, after a fast start.
        let calm = [(HOUR, 50.0), (2 * HOUR, 60.0), (3 * HOUR, 70.0)];
        assert_eq!(five_hours(&calm, 3 * HOUR).forecast, Forecast::Lasts);
        // The same share, then a break of an hour.
        assert_eq!(five_hours(&[(HOUR, 90.0)], 2 * HOUR + 1).forecast, Forecast::Lasts);
        assert_eq!(five_hours(&[(HOUR, 100.0)], HOUR).forecast, Forecast::UsedUp);
        assert_eq!(five_hours(&[(MINUTE, 3.0)], MINUTE).forecast, Forecast::Unknown);
    }

    #[test]
    fn starts_from_nothing_after_a_reset() {
        let l = five_hours(&[(4 * HOUR, 80.0)], 5 * HOUR);
        assert_eq!((l.used_percent, l.resets_at, l.seen_at), (0.0, None, 4 * HOUR));
        assert_eq!(l.forecast, Forecast::Unknown);
    }
}
