//! What is going on right now, and whether it is out of the ordinary.

use std::collections::HashMap;

use crate::events::session_bit;
use crate::live::Usage;
use crate::price::Prices;
use crate::projects::{Project, Projects};
use crate::report::{Totals, cost};
use crate::scan::Scanner;
use crate::sources::Tool;

/// A session is compared by what it spends in a stretch of this length.
const STRETCH: i64 = 10 * 60_000;
const COMPARE_DAYS: i64 = 14;
/// Fewer stretches than this say nothing about what is usual.
const ENOUGH: usize = 30;
const SMALLEST_SPIKE_USD: f64 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub tool: Tool,
    pub id: String,
    pub project: Project,
    /// The model used last.
    pub model: String,
    /// Unix times in milliseconds of its first and last use.
    pub first: i64,
    pub last: i64,
    pub total: Usage,
    pub last_ten_minutes: Usage,
    /// Set while it spends far more than usual: what a session of the past two
    /// weeks typically spent in ten minutes, in USD.
    pub spike_over_usd: Option<f64>,
}

#[derive(Default)]
struct Sum<'a> {
    model: &'a str,
    folder: &'a str,
    first: i64,
    last: i64,
    total: Totals,
    recent: Totals,
}

pub(crate) fn active(
    scanner: &Scanner,
    prices: &Prices,
    projects: &mut Projects,
    usual: &mut Option<Usual>,
    within: i64,
    now: i64,
) -> Vec<Session> {
    let mut sums: HashMap<(Tool, &str), Sum> = HashMap::new();
    for f in scanner.files() {
        for e in f.picked(|b| b.newest > now - within).filter(|e| e.ts > now - within) {
            sums.entry((f.tool, &f.data.strings[e.session as usize])).or_default();
        }
    }
    if sums.is_empty() {
        return vec![];
    }
    for f in scanner.files() {
        let strings = &f.data.strings;
        // Most sessions are over, and most events belong to one of those.
        let is_active: Vec<bool> = strings.iter().map(|s| sums.contains_key(&(f.tool, s.as_str()))).collect();
        let bits = (0..).zip(&is_active).filter(|(_, a)| **a).fold(0, |bits, (i, _)| bits | session_bit(i));
        if bits == 0 {
            continue;
        }
        let mut found: Vec<Option<_>> = strings.iter().map(|_| None).collect();
        let folders: HashMap<u32, u32> = f.data.folders.iter().copied().collect();
        for e in f.picked(|b| b.may_have(bits)).filter(|e| is_active[e.session as usize]) {
            let model = &strings[e.model as usize];
            let price = *found[e.model as usize].get_or_insert_with(|| prices.find(model));
            let usd = cost(f.tool, price, &e);
            let session = strings[e.session as usize].as_str();
            let Some(sum) = sums.get_mut(&(f.tool, session)) else { continue };
            let saved = price.map_or(0.0, |p| p.saved(&e));
            sum.total.count(&e, usd, saved);
            if e.ts > now - STRETCH {
                sum.recent.count(&e, usd, saved);
            }
            if sum.first == 0 || e.ts < sum.first {
                sum.first = e.ts;
                sum.folder = folders.get(&e.session).map_or("", |&i| &strings[i as usize]);
            }
            if e.ts >= sum.last {
                sum.last = e.ts;
                sum.model = model;
            }
        }
    }
    // What is usual hardly changes from one look to the next.
    if usual.as_ref().is_none_or(|u| !(u.at..u.at + STRETCH).contains(&now)) {
        *usual = Some(Usual::new(scanner, prices, now));
    }
    let spike = usual.as_ref().and_then(|u| u.spike);
    let mut list: Vec<Session> = sums
        .into_iter()
        .map(|((tool, id), s)| Session {
            tool,
            id: id.to_owned(),
            project: if s.folder.is_empty() { Project::default() } else { projects.find(s.folder).clone() },
            model: s.model.to_owned(),
            first: s.first,
            last: s.last,
            total: Usage::from(&s.total),
            last_ten_minutes: Usage::from(&s.recent),
            spike_over_usd: spike.filter(|u| s.recent.cost >= u.from).map(|u| u.typical),
        })
        .collect();
    list.sort_by(|a, b| b.last.cmp(&a.last).then_with(|| (a.tool, &a.id).cmp(&(b.tool, &b.id))));
    list
}

/// What sessions spent in the past two weeks.
pub(crate) struct Usual {
    at: i64,
    /// `None` if there is too little to tell.
    spike: Option<Spike>,
}

impl Usual {
    fn new(scanner: &Scanner, prices: &Prices, now: i64) -> Self {
        let from = now - COMPARE_DAYS * 24 * 60 * 60_000;
        let mut stretches: HashMap<(Tool, &str, i64), f64> = HashMap::new();
        for f in scanner.files() {
            let strings = &f.data.strings;
            let mut found: HashMap<u32, _> = HashMap::new();
            for e in f.picked(|b| b.newest >= from).filter(|e| e.ts >= from && e.ts <= now - STRETCH) {
                let price = *found.entry(e.model).or_insert_with(|| prices.find(&strings[e.model as usize]));
                let usd = cost(f.tool, price, &e).unwrap_or(0.0);
                let session = strings[e.session as usize].as_str();
                *stretches.entry((f.tool, session, e.ts / STRETCH)).or_default() += usd;
            }
        }
        Self { at: now, spike: Spike::of(stretches.into_values().filter(|&usd| usd > 0.0).collect()) }
    }
}

#[derive(Clone, Copy)]
struct Spike {
    typical: f64,
    from: f64,
}

impl Spike {
    /// A spike is twice what 95 of 100 stretches stayed below. Going by the
    /// middle alone would call every heavy user's normal work a spike.
    fn of(mut spent: Vec<f64>) -> Option<Self> {
        if spent.len() < ENOUGH {
            return None;
        }
        spent.sort_by(f64::total_cmp);
        let high = spent[spent.len() * 95 / 100];
        Some(Self { typical: spent[spent.len() / 2], from: (2.0 * high).max(SMALLEST_SPIKE_USD) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub used_percent: f64,
    /// What it comes to by the end if spending goes on like this. `None` in the
    /// first twentieth of the period, when that would be a wild guess.
    pub projected_usd: Option<f64>,
    /// When it runs out at that pace, if before the end.
    pub runs_out_at: Option<i64>,
}

/// Compares spending with a budget for the period from `start` to `end`. All
/// times are Unix times in milliseconds.
pub fn budget(limit_usd: f64, spent_usd: f64, start: i64, end: i64, now: i64) -> Budget {
    let (length, gone) = ((end - start) as f64, (now - start) as f64);
    let pace = (gone >= length / 20.0 && gone > 0.0).then(|| spent_usd / gone);
    let runs_out = pace
        .filter(|&p| p > 0.0 && spent_usd < limit_usd)
        .map(|p| now + ((limit_usd - spent_usd) / p) as i64)
        .filter(|&at| at < end);
    Budget {
        used_percent: if limit_usd > 0.0 { spent_usd / limit_usd * 100.0 } else { 100.0 },
        projected_usd: pace.map(|p| p * length),
        runs_out_at: runs_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_spending_to_the_end_of_the_period() {
        let b = budget(100.0, 60.0, 0, 1000, 500);
        assert_eq!((b.used_percent, b.projected_usd, b.runs_out_at), (60.0, Some(120.0), Some(833)));
        let b = budget(200.0, 60.0, 0, 1000, 500);
        assert_eq!((b.projected_usd, b.runs_out_at), (Some(120.0), None));
        assert_eq!(budget(100.0, 9.0, 0, 1000, 10).projected_usd, None);
    }

    #[test]
    fn a_spike_is_far_above_the_busy_stretches() {
        let mut spent = vec![0.5; 94];
        spent.extend([4.0; 6]);
        let u = Spike::of(spent).unwrap();
        assert_eq!((u.typical, u.from), (0.5, 8.0));
        assert!(Spike::of(vec![1.0; 29]).is_none());
    }
}
