use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use rayon::prelude::*;

use crate::cache::Entry;
use crate::price::Prices;
use crate::report::{Totals, cost, time};
use crate::scan::Scanner;
use crate::sources::Tool;

/// Everything the logs still tell about how someone worked, day by day. Tools delete
/// old logs, and what was deleted before Tokhog first ran is missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Story {
    /// Days with use, the oldest first.
    pub days: Vec<StoryDay>,
    /// Years with use, the oldest first.
    pub years: Vec<StoryYear>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoryDay {
    pub date: Date,
    pub totals: Totals,
    /// Tokens for each tool used, in the order of `Tool::ALL`.
    pub tools: Vec<(Tool, u64)>,
    /// Requests in each hour of the day.
    pub hours: [u32; 24],
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoryYear {
    pub year: i16,
    /// Tokens for each model, the most first.
    pub models: Vec<(String, u64)>,
    pub sessions: usize,
}

#[derive(Default)]
struct Day {
    totals: Totals,
    tools: BTreeMap<Tool, u64>,
    hours: [u32; 24],
}

#[derive(Default)]
struct Year<'a> {
    models: HashMap<&'a str, u64>,
    sessions: HashSet<(Tool, &'a str)>,
}

type Parts<'a> = (BTreeMap<Date, Day>, BTreeMap<i16, Year<'a>>);

pub(crate) fn story(scanner: &Scanner, prices: &Prices, zone: &TimeZone) -> Story {
    let files: Vec<&Entry> = scanner.files().collect();
    let (days, years) = files
        .par_iter()
        .fold(Parts::default, |mut parts, f| {
            add_file(&mut parts, f, prices, zone);
            parts
        })
        .reduce(Parts::default, merge);
    Story {
        days: days
            .into_iter()
            .map(|(date, d)| StoryDay {
                date,
                totals: d.totals,
                tools: d.tools.into_iter().collect(),
                hours: d.hours,
            })
            .collect(),
        years: years
            .into_iter()
            .map(|(year, y)| {
                let mut models: Vec<_> = y.models.into_iter().map(|(m, n)| (m.to_owned(), n)).collect();
                models.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                StoryYear { year, models, sessions: y.sessions.len() }
            })
            .collect(),
    }
}

fn add_file<'a>((days, years): &mut Parts<'a>, f: &'a Entry, prices: &Prices, zone: &TimeZone) {
    let strings = &f.data.strings;
    let known: Vec<_> = strings.iter().map(|_| std::cell::OnceCell::new()).collect();
    // No time zone changes its offset within a quarter of an hour, and requests of one
    // file mostly follow each other.
    let (mut quarter, mut date, mut hour) = (i64::MIN, Date::default(), 0);
    for e in f.events() {
        let new = e.ts.div_euclid(15 * 60 * 1000);
        if new != quarter {
            let at = time(e.ts).to_zoned(zone.clone());
            (quarter, date, hour) = (new, at.date(), at.hour() as usize);
        }
        let m = e.model as usize;
        let price = *known[m].get_or_init(|| prices.find(&strings[m]));
        let tokens = e.tokens.total();
        let day = days.entry(date).or_default();
        day.totals.count(&e, cost(f.tool, price, &e), price.map_or(0.0, |p| p.saved(&e)));
        *day.tools.entry(f.tool).or_default() += tokens;
        day.hours[hour] = day.hours[hour].saturating_add(e.requests);
        let year = years.entry(date.year()).or_default();
        *year.models.entry(&strings[m]).or_default() += tokens;
        year.sessions.insert((f.tool, &strings[e.session as usize]));
    }
}

fn merge<'a>(mut a: Parts<'a>, b: Parts<'a>) -> Parts<'a> {
    for (date, more) in b.0 {
        let day = a.0.entry(date).or_default();
        day.totals.add(&more.totals);
        for (tool, n) in more.tools {
            *day.tools.entry(tool).or_default() += n;
        }
        day.hours.iter_mut().zip(more.hours).for_each(|(a, b)| *a = a.saturating_add(b));
    }
    for (number, more) in b.1 {
        let year = a.1.entry(number).or_default();
        for (model, n) in more.models {
            *year.models.entry(model).or_default() += n;
        }
        year.sessions.extend(more.sessions);
    }
    a
}
