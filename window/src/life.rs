//! The living hog: how it feels and how much it has eaten.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use jiff::Zoned;
use tokhog_core::Story;

use crate::hogs::Mood;
use crate::view::{most_used, tokens};
use crate::worker::News;

/// How long the party after a reset lasts.
pub const PARTY: Duration = Duration::from_secs(600);
/// A limit this full makes the hog sweat.
const NEARLY_FULL: f32 = 0.9;

#[derive(Default)]
pub struct Life {
    pub mood: Mood,
    /// Tokens eaten today.
    pub eaten: u64,
    /// The same against a usual day. `None` without one to compare with.
    pub part: Option<f32>,
    /// How full each limit was.
    limits: HashMap<String, f64>,
    party: Option<Instant>,
}

impl Life {
    pub fn follow(&mut self, news: &News) {
        for l in &news.limits {
            let name = format!("{} {:?} {:?}", l.tool.key(), l.name, l.window);
            let before = self.limits.insert(name, l.used_percent);
            // Only a limit that had filled up is worth a party.
            if before.is_some_and(|b| b >= 60.0) && l.used_percent <= 20.0 {
                self.party = Some(Instant::now());
            }
        }
        self.party = self.party.filter(|t| t.elapsed() < PARTY);
        let most = most_used(&news.limits);
        let near = most.is_some_and(|(l, _)| l.hot || l.used >= NEARLY_FULL);
        self.mood = if self.party.is_some() {
            Mood::Party
        } else if news.sessions.is_empty() {
            Mood::Asleep
        } else if near {
            Mood::Worried
        } else {
            Mood::Awake
        };
        self.eaten = tokens(&news.snapshot.today.total);
        let usual = news.story.as_ref().and_then(|s| usual(s));
        self.part = usual.map(|n| self.eaten as f32 / n as f32);
    }

    /// The body's width against its height.
    pub fn wide(&self) -> f32 {
        let part = self.part.unwrap_or(1.0);
        0.85 + 0.9 * part / (1.0 + part)
    }

    pub fn words(&self) -> (String, String) {
        let size = match self.part {
            None => "Settling in",
            Some(..0.1) => "Hungry",
            Some(..0.6) => "Snacking",
            Some(..1.3) => "Well fed",
            Some(..2.5) => "Round",
            Some(_) => "Stuffed",
        };
        let feels = match self.mood {
            Mood::Awake => "at work",
            Mood::Asleep => "asleep",
            Mood::Worried => "near a limit",
            Mood::Party => "partying",
        };
        let ate = match self.eaten {
            0 => "Nothing eaten today yet".to_owned(),
            n => format!("Ate {} today", weight(n)),
        };
        let than = match self.part {
            Some(part) if part >= 2.0 => format!(", {part:.0} times a usual day"),
            Some(part) if self.eaten > 0 => {
                format!(", {:.0}% of a usual day", part * 100.0)
            }
            _ => String::new(),
        };
        (format!("{size} and {feels}"), format!("{ate}{than}."))
    }
}

/// A million tokens weigh a kilogram.
pub fn weight(tokens: u64) -> String {
    let kilos = tokens as f64 / 1e6;
    match kilos {
        // Up to what would round to 1000 g, 10.0 kg or 1000 kg.
        ..0.9995 => format!("{:.0} g", kilos * 1000.0),
        ..9.95 => format!("{kilos:.1} kg"),
        ..999.5 => format!("{kilos:.0} kg"),
        ..100_000.0 => format!("{:.1} tonnes", kilos / 1000.0),
        _ => format!("{:.0} tonnes", kilos / 1000.0),
    }
}

/// The middle one of the last 30 days with use before today.
fn usual(story: &Story) -> Option<u64> {
    let today = Zoned::now().date();
    let before = story.days.iter().rev().filter(|d| d.date < today);
    let mut list: Vec<u64> = before.take(30).map(|d| d.totals.tokens.total()).collect();
    list.sort_unstable();
    // A day or two say little about what is usual.
    (list.get(list.len() / 2).copied()).filter(|&n| n > 0 && list.len() >= 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hog_is_weighed() {
        assert_eq!(weight(340_000), "340 g");
        assert_eq!(weight(999_999), "1.0 kg");
        assert_eq!(weight(2_500_000), "2.5 kg");
        assert_eq!(weight(9_990_000), "10 kg");
        assert_eq!(weight(999_900_000), "1.0 tonnes");
        assert_eq!(weight(34_100_000), "34 kg");
        assert_eq!(weight(1_250_000_000), "1.2 tonnes");
        assert_eq!(weight(150_600_000_000), "151 tonnes");
    }

    #[test]
    fn it_grows_but_stays_in_the_window() {
        let wide = |part| {
            Life {
                part: Some(part),
                ..Life::default()
            }
            .wide()
        };
        assert!(wide(0.0) < wide(1.0) && wide(1.0) < wide(3.0));
        assert!(wide(1000.0) < 1.8);
    }
}
