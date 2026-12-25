//! Command Code's plan limits, worked out from the logs. Its command shows them
//! only inside a chat, and no log has them.

use crate::price::Prices;
use crate::report::cost;
use crate::scan::Scanner;
use crate::sources::Tool;

/// Its name as a provider in OpenCode.
const PROVIDER: &str = "commandcode";
const MINUTE: i64 = 60_000;
/// Long enough that a wrong guess for the first week has mostly passed.
const LOOK_BACK: i64 = 35 * 24 * 60 * MINUTE;

/// A plan with its limits as of 2026-12-23, in USD of use at list prices. The
/// monthly limit is left out, because nothing here tells when a month begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandCodePlan {
    Go,
    Goat,
    Pro,
    Max10,
    Max20,
    TeamPro,
}

impl CommandCodePlan {
    pub const ALL: [Self; 6] = [Self::Go, Self::Goat, Self::Pro, Self::Max10, Self::Max20, Self::TeamPro];

    /// For settings and the command line; stays the same.
    pub fn key(self) -> &'static str {
        match self {
            Self::Go => "go",
            Self::Goat => "goat",
            Self::Pro => "pro",
            Self::Max10 => "max-10x",
            Self::Max20 => "max-20x",
            Self::TeamPro => "team-pro",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Go => "Go",
            Self::Goat => "GOAT",
            Self::Pro => "Pro",
            Self::Max10 => "Max 10x",
            Self::Max20 => "Max 20x",
            Self::TeamPro => "Team Pro",
        }
    }

    /// Lengths in minutes, with the limit for each.
    pub(crate) fn windows(self) -> [(u32, f64); 2] {
        let (five_hours, week) = match self {
            Self::Go => (3.0, 6.0),
            Self::Goat => (20.0, 50.0),
            Self::Pro => (22.0, 55.0),
            Self::Max10 => (45.0, 90.0),
            Self::Max20 => (90.0, 180.0),
            Self::TeamPro => (12.0, 24.0),
        };
        [(300, five_hours), (10_080, week)]
    }
}

/// When something was spent at Command Code, by time, and how much.
pub(crate) fn spent(scanner: &Scanner, prices: &Prices, now: i64) -> Vec<(i64, f64)> {
    let from = now - LOOK_BACK;
    let mut list = vec![];
    for f in scanner.files() {
        let own = f.tool == Tool::CommandCode;
        let provider = (0..).zip(&f.data.strings).find(|(_, s)| *s == PROVIDER).map(|(i, _)| i);
        if !own && provider.is_none() {
            continue;
        }
        for e in f.picked(|b| b.newest >= from).filter(|e| e.ts >= from) {
            if own || e.provider == provider {
                let price = prices.find(&f.data.strings[e.model as usize]);
                list.push((e.ts, cost(f.tool, price, &e).unwrap_or(0.0)));
            }
        }
    }
    list.sort_by_key(|s| s.0);
    list
}

/// The latest window: when it began, and how the sum in it grew. The first
/// request after one has ended begins the next.
pub(crate) fn window(spent: &[(i64, f64)], minutes: u32, now: i64) -> Option<(i64, Vec<(i64, f64)>)> {
    let length = i64::from(minutes) * MINUTE;
    let mut spent = spent.iter().filter(|s| s.0 <= now).peekable();
    let mut began = spent.peek()?.0;
    let mut sums: Vec<(i64, f64)> = vec![];
    for &(ts, usd) in spent {
        if ts >= began + length {
            began = ts;
            sums.clear();
        }
        sums.push((ts, sums.last().map_or(0.0, |s| s.1) + usd));
    }
    Some((began, sums))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_begins_with_the_first_request_after_the_last_one() {
        let spent = [(0, 1.0), (299 * MINUTE, 2.0), (310 * MINUTE, 3.0), (400 * MINUTE, 4.0)];
        assert_eq!(window(&spent, 300, 299 * MINUTE).unwrap(), (0, vec![(0, 1.0), (299 * MINUTE, 3.0)]));
        let (began, sums) = window(&spent, 300, 500 * MINUTE).unwrap();
        assert_eq!((began, sums.last()), (310 * MINUTE, Some(&(400 * MINUTE, 7.0))));
        assert_eq!(window(&spent, 10_080, 500 * MINUTE).unwrap().1.last().unwrap().1, 10.0);
        assert!(window(&[], 300, 0).is_none());
    }
}
