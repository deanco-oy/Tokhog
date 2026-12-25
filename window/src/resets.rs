//! Notices when a limit that stopped the person, or nearly did, starts afresh.

use std::collections::BTreeMap;

use tokhog_core::{Limit, Tool, Window};

/// Only a limit this full is worth telling about.
const FULL: f64 = 80.0;
/// From here on the tool does no more work.
const STOPPED: f64 = 99.5;
const FRESH: f64 = 20.0;

/// The words for one message.
#[derive(Debug, PartialEq)]
pub struct Reset {
    pub title: String,
    pub text: String,
}

type Name = (Tool, Option<String>, Window);

#[derive(Default)]
pub struct Resets(BTreeMap<Name, (f64, Option<i64>)>);

impl Resets {
    /// Takes the limits as they are `now`, in Unix milliseconds.
    pub fn follow(&mut self, limits: &[Limit], now: i64) -> Vec<Reset> {
        let name = |l: &Limit| -> Name { (l.tool, l.name.clone(), l.window) };
        let new: BTreeMap<_, _> = limits
            .iter()
            .map(|l| (name(l), (l.used_percent, l.resets_at)))
            .collect();
        let mut list = vec![];
        for (name, &(used, resets_at)) in self.0.iter().filter(|(_, l)| l.0 >= FULL) {
            let fresh = match new.get(name) {
                Some(&(used, _)) => used <= FRESH,
                // Limits of one model are not listed until it is used again.
                None => resets_at.is_some_and(|at| at <= now),
            };
            let (tool, of, window) = name;
            // The week can be used up although the five hours are fresh.
            let stopped = (limits.iter())
                .any(|l| l.tool == *tool && l.name == *of && l.used_percent >= STOPPED);
            if fresh && !stopped {
                let who = match of {
                    Some(of) => format!("{} ({of})", tool.title()),
                    None => tool.title().to_owned(),
                };
                let title = if used >= STOPPED {
                    format!("{who} is back!")
                } else {
                    format!("{who} is fresh again")
                };
                let which = crate::view::window(*window).replace(" hours", "-hour");
                list.push(Reset {
                    title,
                    text: format!("Your {which} limit has reset."),
                });
            }
        }
        list.sort_by(|a, b| a.title.cmp(&b.title));
        // Two windows that end together are one piece of news.
        list.dedup_by(|a, b| a.title == b.title);
        self.0 = new;
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokhog_core::Forecast;

    fn limit(window: Window, used: f64, name: Option<&str>) -> Limit {
        Limit {
            tool: Tool::Codex,
            plan: None,
            name: name.map(str::to_owned),
            window,
            used_percent: used,
            began_at: None,
            resets_at: Some(100),
            seen_at: 0,
            forecast: Forecast::Unknown,
        }
    }

    #[test]
    fn tells_once_when_a_full_limit_is_fresh() {
        let mut r = Resets::default();
        let five = |used| limit(Window::FiveHour, used, None);
        let week = |used| limit(Window::Week, used, None);
        assert!(r.follow(&[five(0.0), week(50.0)], 0).is_empty());
        assert!(r.follow(&[five(100.0), week(60.0)], 1).is_empty());
        let told = r.follow(&[five(0.0), week(60.0)], 100);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].title, "Codex is back!");
        assert_eq!(told[0].text, "Your 5-hour limit has reset.");
        assert!(r.follow(&[five(0.0), week(60.0)], 101).is_empty());
        r.follow(&[five(85.0), week(60.0)], 102);
        let told = r.follow(&[five(1.0), week(60.0)], 103);
        assert_eq!(told[0].title, "Codex is fresh again");
        // Half full never was in the way.
        r.follow(&[five(50.0), week(60.0)], 104);
        assert!(r.follow(&[five(0.0), week(60.0)], 105).is_empty());
    }

    #[test]
    fn a_full_week_still_stops_it() {
        let mut r = Resets::default();
        let of = |five, week| {
            [
                limit(Window::FiveHour, five, None),
                limit(Window::Week, week, None),
            ]
        };
        r.follow(&of(100.0, 100.0), 0);
        assert!(r.follow(&of(0.0, 100.0), 1).is_empty());
        assert_eq!(
            r.follow(&of(0.0, 0.0), 2)[0].text,
            "Your week limit has reset."
        );
    }

    #[test]
    fn a_limit_of_one_model_goes_when_it_resets() {
        let mut r = Resets::default();
        r.follow(&[limit(Window::Week, 100.0, Some("spark"))], 0);
        // Turned off in the settings, not reset.
        assert!(r.follow(&[], 50).is_empty());
        r.follow(&[limit(Window::Week, 100.0, Some("spark"))], 60);
        assert_eq!(r.follow(&[], 100)[0].title, "Codex (spark) is back!");
    }
}
