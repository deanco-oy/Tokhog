//! What the person can win, all worked out from the logs.

use jiff::civil::Date;
use tokhog_core::{Story, StoryDay};

pub struct Trophy {
    /// Its name in the settings file.
    pub key: &'static str,
    pub name: &'static str,
    /// How to win it.
    pub how: &'static str,
    /// From 0 to 1, which is won.
    pub part: f32,
    /// The day it was won, where the logs tell.
    pub date: Option<Date>,
}

impl Trophy {
    pub fn won(&self) -> bool {
        self.part >= 1.0
    }
}

/// Those won once stay won, even if the logs that tell of it are gone.
pub fn keep(list: &mut [Trophy], kept: &[String]) {
    for trophy in list {
        if kept.iter().any(|k| k == trophy.key) {
            trophy.part = 1.0;
        }
    }
}

/// Those won in `year`.
pub fn of_year(story: &Story, year: i16) -> Vec<Trophy> {
    let until = |last: i16| {
        let mut story = story.clone();
        story.days.retain(|d| d.date.year() <= last);
        story.years.retain(|y| y.year <= last);
        all(&story).into_iter().filter(Trophy::won)
    };
    let before: Vec<_> = until(year - 1).map(|t| t.key).collect();
    until(year).filter(|t| !before.contains(&t.key)).collect()
}

/// Counts up day by day until a goal is reached.
struct Goal {
    sum: f64,
    most: f64,
    goal: f64,
    date: Option<Date>,
}

impl Goal {
    fn new(goal: f64) -> Self {
        Self {
            sum: 0.0,
            most: 0.0,
            goal,
            date: None,
        }
    }

    fn add(&mut self, date: Date, n: f64) {
        self.set(date, self.sum + n);
    }

    fn set(&mut self, date: Date, n: f64) {
        self.sum = n;
        self.most = self.most.max(n);
        if n >= self.goal && self.date.is_none() {
            self.date = Some(date);
        }
    }
}

/// How many days in a row had use, up to and with each day.
pub fn runs(days: &[StoryDay]) -> Vec<u32> {
    let mut list: Vec<u32> = Vec::with_capacity(days.len());
    for (i, day) in days.iter().enumerate() {
        let follows = i > 0 && days[i - 1].date.tomorrow().is_ok_and(|d| d == day.date);
        list.push(if follows { list[i - 1] + 1 } else { 1 });
    }
    list
}

pub fn all(story: &Story) -> Vec<Trophy> {
    let mut list = vec![];
    let mut give = |key, name, how, goal: Goal| {
        list.push(Trophy {
            key,
            name,
            how,
            part: (goal.most / goal.goal).clamp(0.0, 1.0) as f32,
            date: goal.date,
        });
    };
    let days = &story.days;
    let count = |goal: f64, of: &dyn Fn(&StoryDay) -> f64| {
        let mut sum = Goal::new(goal);
        days.iter().for_each(|d| sum.add(d.date, of(d)));
        sum
    };
    let best = |goal: f64, of: &dyn Fn(&StoryDay) -> f64| {
        let mut best = Goal::new(goal);
        days.iter().for_each(|d| best.set(d.date, of(d)));
        best
    };
    let tokens = |d: &StoryDay| d.totals.tokens.total() as f64;
    let worked = |d: &StoryDay, from: usize, to: usize| {
        f64::from(u8::from(d.hours[from..to].iter().any(|&n| n > 0)))
    };

    give(
        "million",
        "First million",
        "Use a million tokens",
        count(1e6, &tokens),
    );
    give(
        "billion",
        "First billion",
        "Use a billion tokens",
        count(1e9, &tokens),
    );
    give(
        "hundred-billion",
        "Galactic hog",
        "Use 100 billion tokens",
        count(1e11, &tokens),
    );
    give(
        "big-lunch",
        "Big lunch",
        "Use 100 million tokens in a day",
        best(1e8, &tokens),
    );
    give(
        "night-owl",
        "Night owl",
        "Work after midnight on 10 nights",
        count(10.0, &|d| worked(d, 0, 5)),
    );
    give(
        "early-bird",
        "Early bird",
        "Start at 5 or 6 on 10 mornings",
        count(10.0, &|d| worked(d, 5, 7) * (1.0 - worked(d, 0, 5))),
    );
    give(
        "round-the-clock",
        "Round the clock",
        "Work in 16 hours of one day",
        best(16.0, &|d| d.hours.iter().filter(|&&n| n > 0).count() as f64),
    );

    let runs = runs(days);
    let run = |goal| {
        let mut run = Goal::new(goal);
        for (day, &n) in days.iter().zip(&runs) {
            run.set(day.date, f64::from(n));
        }
        run
    };
    give("on-a-roll", "On a roll", "Work 7 days in a row", run(7.0));
    give(
        "unstoppable",
        "Unstoppable",
        "Work 30 days in a row",
        run(30.0),
    );
    let mut weekends = Goal::new(4.0);
    for (day, &n) in days.iter().zip(&runs) {
        if n > 1 && day.date.weekday() == jiff::civil::Weekday::Sunday {
            weekends.add(day.date, 1.0);
        }
    }
    give(
        "weekend-warrior",
        "Weekend warrior",
        "Work both days of 4 weekends",
        weekends,
    );
    let mut rest = Goal::new(3.0);
    for pair in days.windows(2) {
        let between = pair[0].date.until(pair[1].date).map_or(0, |s| s.get_days());
        rest.set(pair[1].date, f64::from(between - 1));
    }
    give(
        "touch-grass",
        "Touched grass",
        "Take 3 days off in a row",
        rest,
    );

    give(
        "cache-king",
        "Cache king",
        "Read 95% from cache on a busy day",
        best(0.95, &|d| {
            let t = &d.totals.tokens;
            let read = t.total().saturating_sub(t.output).max(1);
            if t.total() < 10_000_000 {
                0.0
            } else {
                t.cache_read as f64 / read as f64
            }
        }),
    );
    give(
        "penny-saver",
        "Penny saver",
        "Save $100 with the cache",
        count(100.0, &|d| d.totals.cache_saved),
    );

    let tools = |goal| {
        let mut seen = vec![];
        let mut met = Goal::new(goal);
        for day in days {
            for (tool, _) in &day.tools {
                if !seen.contains(tool) {
                    seen.push(*tool);
                }
            }
            met.set(day.date, seen.len() as f64);
        }
        met
    };
    give("full-pen", "Full pen", "Use 5 different tools", tools(5.0));
    give(
        "whole-farm",
        "Whole farm",
        "Use 10 different tools",
        tools(10.0),
    );
    let mut models: Vec<&str> = (story.years.iter())
        .flat_map(|y| &y.models)
        .filter(|(_, n)| *n > 0)
        .map(|(name, _)| name.as_str())
        .collect();
    models.sort_unstable();
    models.dedup();
    let mut taster = Goal::new(10.0);
    taster.most = models.len() as f64;
    give("taster", "Model taster", "Try 10 different models", taster);
    list
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use jiff::{ToSpan, civil::date};
    use tokhog_core::{Tool, Totals};

    pub fn day(date: Date, tool: Tool, tokens: u64, hour: usize) -> StoryDay {
        let mut totals = Totals::default();
        totals.tokens.cache_read = tokens;
        let mut hours = [0; 24];
        hours[hour] = 1;
        StoryDay {
            date,
            totals,
            tools: vec![(tool, tokens)],
            hours,
        }
    }

    #[test]
    fn trophies_belong_to_their_year_and_stay() {
        let old = day(date(2025, 5, 3), Tool::Claude, 2_000_000, 12);
        let new = day(date(2026, 5, 3), Tool::Claude, 5_000, 12);
        let mut story = Story {
            days: vec![old, new],
            years: vec![],
        };
        let of = |story: &Story, year| -> Vec<_> {
            of_year(story, year).into_iter().map(|t| t.key).collect()
        };
        assert_eq!(of(&story, 2025), ["million"]);
        assert_eq!(of(&story, 2026), ["touch-grass"]);
        story.days.remove(0);
        let mut list = all(&story);
        assert!(!list[0].won());
        keep(&mut list, &["million".into()]);
        assert!(list[0].won() && !list[1].won());
    }

    #[test]
    fn trophies_are_won_on_the_right_day() {
        // Friday to the Sunday nine days later, then a break of four days.
        let first = date(2026, 12, 4);
        let mut days: Vec<_> = (0..10)
            .map(|i| day(first + i.days(), Tool::Claude, 200_000, 2))
            .collect();
        days.push(day(date(2026, 12, 18), Tool::Codex, 20_000_000, 6));
        let story = Story {
            days,
            years: vec![],
        };
        let list = all(&story);
        let find = |key| list.iter().find(|t| t.key == key).unwrap();
        assert_eq!(find("million").date, Some(date(2026, 12, 8)));
        assert_eq!(find("on-a-roll").date, Some(date(2026, 12, 10)));
        assert_eq!(find("night-owl").date, Some(date(2026, 12, 13)));
        assert_eq!(find("touch-grass").date, Some(date(2026, 12, 18)));
        assert_eq!(find("cache-king").date, Some(date(2026, 12, 18)));
        assert_eq!(find("weekend-warrior").part, 0.5);
        assert_eq!(find("early-bird").part, 0.1);
        assert!(!find("billion").won() && find("billion").part > 0.0);
        let mut keys: Vec<_> = list.iter().map(|t| t.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), list.len());
        assert!(all(&Story::default()).iter().all(|t| !t.won()));
    }
}
