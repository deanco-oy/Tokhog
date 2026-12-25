//! Tokhog Wrapped: a year on six cards. They never name a project.

use std::collections::HashMap;
use std::ops::Range;

use egui::{
    Align2, Color32, ColorImage, Context, FontDefinitions, FontId, Painter, Pos2, Rect,
    TextureHandle, Ui, Vec2, vec2,
};
use jiff::{Zoned, civil::Date};
use tokhog_core::{Story, Tool, Totals};

use crate::hogs::{self, Large, Mood, Pose};
use crate::life::weight;
use crate::look::{self, bold, rgb, text};
use crate::outfit::Worn;
use crate::pen::medal;
use crate::picture;
use crate::trophies::{self, Trophy};
use crate::view::{self, group_digits, is_private, money, short};

/// A card, in points of its own. Pictures for phones often have this shape.
pub const SIZE: Vec2 = Vec2::new(360.0, 450.0);
pub const CARDS: usize = 6;
const SIDE: f32 = 26.0;
const CREAM: u32 = 0xFFF1DC;
const PLUM: u32 = 0x4A0A33;

/// The year to look back on: the latest with use, but in January still the one
/// before.
pub fn year(story: &Story) -> Option<i16> {
    let today = Zoned::now().date();
    choose(story, today)
}

fn choose(story: &Story, today: Date) -> Option<i16> {
    let years: Vec<i16> = story.years.iter().map(|y| y.year).collect();
    let before = today.year() - 1;
    if today.month() == 1 && years.contains(&before) {
        return Some(before);
    }
    years.last().copied()
}

pub struct Wrapped {
    pub year: i16,
    /// The first day counted, if the year had begun long before.
    since: Option<Date>,
    totals: Totals,
    tools: Vec<(Tool, u64)>,
    models: Vec<(String, u64)>,
    sessions: usize,
    hours: [u64; 24],
    days: usize,
    busiest: (Date, u64),
    longest: u32,
    kind: Kind,
    trophies: Vec<Trophy>,
}

/// A kind of hog, and why.
type Kind = (&'static str, &'static str);

impl Wrapped {
    pub fn new(story: &Story) -> Option<Self> {
        let year = year(story)?;
        let of_year = story.years.iter().find(|y| y.year == year)?;
        let days: Vec<_> = (story.days.iter())
            .filter(|d| d.date.year() == year)
            .cloned()
            .collect();
        let first = days.first()?.date;
        let mut totals = Totals::default();
        let mut tools: Vec<(Tool, u64)> = vec![];
        let mut hours = [0_u64; 24];
        for day in &days {
            totals.add(&day.totals);
            for &(tool, n) in &day.tools {
                match tools.iter_mut().find(|(t, _)| *t == tool) {
                    Some((_, sum)) => *sum += n,
                    None => tools.push((tool, n)),
                }
            }
            for (sum, &n) in hours.iter_mut().zip(&day.hours) {
                *sum += u64::from(n);
            }
        }
        tools.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let mut models: Vec<(String, u64)> = vec![];
        for (name, n) in &of_year.models {
            // Without the seller's name in front, so one model can come twice.
            let name = view::bare_model(name);
            match models.iter_mut().find(|(m, _)| m == name) {
                Some((_, sum)) => *sum += n,
                None => models.push((name.to_owned(), *n)),
            }
        }
        models.retain(|(_, n)| *n > 0);
        models.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
        let size = |d: &tokhog_core::StoryDay| d.totals.tokens.total();
        let busiest = days.iter().max_by_key(|d| size(d))?;
        let weekend: u64 = (days.iter())
            .filter(|d| d.date.weekday().to_monday_zero_offset() >= 5)
            .map(size)
            .sum();
        Some(Self {
            year,
            since: (first.day_of_year() > 7).then_some(first),
            kind: kind(&hours, weekend, tools.len(), &totals),
            tools,
            models,
            sessions: of_year.sessions,
            hours,
            days: days.len(),
            busiest: (busiest.date, size(busiest)),
            longest: trophies::runs(&days).into_iter().max().unwrap_or(0),
            totals,
            trophies: trophies::of_year(story, year),
        })
    }

    pub fn file(&self, card: usize) -> String {
        format!("tokhog-wrapped-{}-{}.png", self.year, card + 1)
    }
}

fn kind(hours: &[u64; 24], weekend: u64, tools: usize, totals: &Totals) -> Kind {
    let all = hours.iter().sum::<u64>().max(1) as f64;
    let part = |list: &[usize]| list.iter().map(|&h| hours[h]).sum::<u64>() as f64 / all;
    let tokens = totals.tokens.total().max(1) as f64;
    if part(&[22, 23, 0, 1, 2, 3, 4]) >= 0.35 {
        ("a Night hog", "Best work after dark.")
    } else if part(&[5, 6, 7, 8]) >= 0.3 {
        ("an Early hog", "Up before the rooster.")
    } else if weekend as f64 / tokens >= 0.4 {
        ("a Weekend hog", "Saturday is for shipping.")
    } else if tools >= 5 {
        ("a Curious hog", "Every tool deserves a sniff.")
    } else if totals.tokens.cache_read as f64 / tokens >= 0.9 {
        ("a Thrifty hog", "Never reads anything twice.")
    } else {
        ("a Steady hog", "Day in, day out.")
    }
}

/// The large hogs of the tools shown, only loaded for this.
pub struct Tools(HashMap<Tool, TextureHandle>);

impl Tools {
    pub fn load(ctx: &Context, wrapped: &Wrapped) -> Self {
        let tools = wrapped.tools.iter().take(3).map(|&(tool, _)| tool);
        Self(tools.map(|t| (t, hogs::large(ctx, t.title()))).collect())
    }
}

/// Cards as pictures to share, handed over one by one.
pub fn pictures(
    fonts: FontDefinitions,
    wrapped: &Wrapped,
    worn: &Worn,
    numbers: Range<usize>,
    take: impl FnMut(usize, ColorImage) -> bool,
) {
    let load = |ctx: &Context| (Large::for_pictures(ctx, worn), Tools::load(ctx, wrapped));
    let draw = |ui: &mut Ui, (large, tools): &(Large, Tools), number| {
        card(ui, ui.max_rect(), wrapped, (large, tools), number);
    };
    picture::render(fonts, SIZE, load, numbers, draw, take);
}

/// The pictures that cards are made of.
type Art<'a> = (&'a Large, &'a Tools);

/// Where a card is drawn, and how large.
struct Card<'a> {
    p: &'a Painter,
    from: Pos2,
    scale: f32,
}

impl Card<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.from + vec2(x, y) * self.scale
    }

    /// Words that get smaller where `wide` is too little for them.
    fn write(&self, at: (f32, f32), align: Align2, wide: f32, s: &str, font: FontId, color: u32) {
        let mut font = FontId::new(font.size * self.scale, font.family);
        let color = rgb(color);
        let galley = (self.p).layout_no_wrap(s.to_owned(), font.clone(), color);
        let most = wide * self.scale;
        if galley.size().x > most {
            font.size *= most / galley.size().x * 0.99;
        }
        let at = self.at(at.0, at.1);
        self.p.text(at, align, s, font, color);
    }

    fn left(&self, y: f32, s: &str, font: FontId, color: u32) {
        let wide = SIZE.x - 2.0 * SIDE;
        self.write((SIDE, y), Align2::LEFT_CENTER, wide, s, font, color);
    }

    fn middle(&self, y: f32, s: &str, font: FontId, color: u32) {
        let wide = SIZE.x - 2.0 * SIDE;
        let at = (SIZE.x / 2.0, y);
        self.write(at, Align2::CENTER_CENTER, wide, s, font, color);
    }

    /// A name at the left and a value at the right.
    fn pair(&self, y: f32, x: f32, name: &str, value: &str, size: f32, color: u32) {
        let end = (SIZE.x - SIDE, y);
        self.write(end, Align2::RIGHT_CENTER, 170.0, value, bold(size), color);
        let galley = (self.p).layout_no_wrap(value.to_owned(), bold(size), Color32::BLACK);
        let room = SIZE.x - SIDE - x - galley.size().x.min(170.0) - 10.0;
        self.write((x, y), Align2::LEFT_CENTER, room, name, text(size), color);
    }

    fn block(&self, min: (f32, f32), max: (f32, f32), round: f32, color: Color32) {
        let rect = Rect::from_min_max(self.at(min.0, min.1), self.at(max.0, max.1));
        self.p.rect_filled(rect, round * self.scale, color);
    }

    fn tool(&self, art: Art, tool: Tool, center: (f32, f32), size: f32) {
        if let Some(texture) = art.1.0.get(&tool) {
            let size = Vec2::splat(size * self.scale);
            let rect = Rect::from_center_size(self.at(center.0, center.1), size);
            look::picture(self.p, texture, rect);
        }
    }
}

fn share(n: u64, all: u64) -> String {
    match n as f64 / all.max(1) as f64 * 100.0 {
        ..1.0 => "under 1%".into(),
        part => format!("{part:.0}%"),
    }
}

fn day_month(date: Date) -> String {
    date.strftime("%-d %B").to_string()
}

/// Draws a card over the width of `rect`.
pub fn card(ui: &Ui, rect: Rect, w: &Wrapped, art: Art, number: usize) {
    const DRAW: [fn(&Card, &Wrapped, Art); CARDS] =
        [cover, favourite, models, rhythm, numbers, cups];
    // Background, and the words at the bottom.
    const COLORS: [(u32, u32); CARDS] = [
        (PLUM, 0xFF8A8F),
        (0xF7D34E, PLUM),
        (0x6FC7B7, 0x0C3641),
        (0x9DB2FF, 0x1B1F4B),
        (0xFF8A8F, PLUM),
        (0xF59A4A, PLUM),
    ];
    let scale = rect.width() / SIZE.x;
    let rect = Rect::from_min_size(rect.min, SIZE * scale);
    let p = ui.painter().with_clip_rect(rect);
    let (back, ink) = COLORS[number];
    p.rect_filled(rect, 0, rgb(back));
    let card = Card {
        p: &p,
        from: rect.min,
        scale,
    };
    DRAW[number](&card, w, art);
    let y = SIZE.y - 24.0;
    (art.0.living).logo(&p, card.at(SIDE + 9.0, y), 20.0 * scale);
    let at = (SIDE + 26.0, y);
    card.write(at, Align2::LEFT_CENTER, 140.0, "Tokhog", bold(14.0), ink);
    let at = (SIZE.x - SIDE, y);
    let words = w.year.to_string();
    card.write(at, Align2::RIGHT_CENTER, 100.0, &words, bold(14.0), ink);
}

fn cover(card: &Card, w: &Wrapped, art: Art) {
    let tokens = w.totals.tokens.total();
    card.middle(38.0, "My year with AI", text(21.0), CREAM);
    card.middle(84.0, &w.year.to_string(), bold(66.0), 0xFF8A8F);
    let feet = card.at(SIZE.x / 2.0, 296.0);
    let pose = Pose::new(Mood::Party, 1.45);
    (art.0.living).whole(card.p, feet, 172.0 * card.scale, &pose);
    let words = format!("{} tokens", short(tokens));
    card.middle(332.0, &words, bold(42.0), CREAM);
    let words = format!("That feeds a hog of {}", weight(tokens));
    card.middle(367.0, &words, text(17.0), CREAM);
    if let Some(since) = w.since {
        let words = format!("Counted from {}", day_month(since));
        card.middle(391.0, &words, text(13.0), 0xD9A9B5);
    }
}

fn favourite(card: &Card, w: &Wrapped, art: Art) {
    let all = w.totals.tokens.total();
    card.middle(38.0, "My favourite tool", text(21.0), PLUM);
    let Some(&(tool, n)) = w.tools.first() else {
        return;
    };
    card.tool(art, tool, (SIZE.x / 2.0, 150.0), 176.0);
    card.middle(268.0, tool.title(), bold(40.0), PLUM);
    let words = format!("{} of my tokens", share(n, all));
    card.middle(301.0, &words, text(17.0), PLUM);
    for (i, &(tool, n)) in w.tools.iter().skip(1).take(2).enumerate() {
        let y = 345.0 + i as f32 * 36.0;
        card.tool(art, tool, (SIDE + 14.0, y), 30.0);
        card.pair(y, SIDE + 38.0, tool.title(), &share(n, all), 18.0, PLUM);
    }
}

fn models(card: &Card, w: &Wrapped, _: Art) {
    const INK: u32 = 0x0C3641;
    let all = w.totals.tokens.total();
    card.left(38.0, "The model I leaned on", text(21.0), INK);
    let Some((first, most)) = w.models.first() else {
        return;
    };
    card.left(82.0, first, bold(36.0), INK);
    for (i, (name, n)) in w.models.iter().take(5).enumerate() {
        let y = 134.0 + i as f32 * 48.0;
        card.pair(y, SIDE, name, &share(*n, all), 17.0, INK);
        let wide = SIZE.x - 2.0 * SIDE;
        let part = (*n as f64 / (*most).max(1) as f64) as f32;
        let (top, bottom) = (y + 14.0, y + 24.0);
        let track = Color32::from_black_alpha(32);
        card.block((SIDE, top), (SIDE + wide, bottom), 5.0, track);
        let end = SIDE + (wide * part).max(10.0);
        card.block((SIDE, top), (end, bottom), 5.0, rgb(INK));
    }
    if w.models.len() > 1 {
        let words = format!("{} models in all", w.models.len());
        card.left(388.0, &words, text(15.0), INK);
    }
}

fn rhythm(card: &Card, w: &Wrapped, _: Art) {
    const INK: u32 = 0x1B1F4B;
    card.left(38.0, "I am", text(21.0), INK);
    card.left(76.0, w.kind.0, bold(40.0), INK);
    card.left(109.0, w.kind.1, text(17.0), INK);
    let most = w.hours.iter().max().copied().unwrap_or(0).max(1);
    let wide = (SIZE.x - 2.0 * SIDE) / 24.0;
    let mut busiest = 0;
    for (hour, &n) in w.hours.iter().enumerate() {
        if n > w.hours[busiest] {
            busiest = hour;
        }
        let x = SIDE + hour as f32 * wide;
        let high = (n as f64 / most as f64) as f32 * 110.0;
        let color = if n == most { PLUM } else { 0x5363C4 };
        let top = 262.0 - high.max(3.0);
        card.block((x, top), (x + wide - 3.0, 262.0), 2.0, rgb(color));
        if hour % 6 == 0 {
            let at = (x + wide / 2.0 - 1.5, 276.0);
            let words = format!("{hour}:00");
            let align = if hour == 0 {
                Align2::LEFT_CENTER
            } else {
                Align2::CENTER_CENTER
            };
            let at = if hour == 0 { (x, at.1) } else { at };
            card.write(at, align, 60.0, &words, text(12.5), INK);
        }
    }
    let (day, _) = w.busiest;
    let rows = [
        ("Busiest hour", format!("{busiest}:00")),
        ("Busiest day", day_month(day)),
        ("Longest run", days(w.longest as usize)),
    ];
    for (i, (name, value)) in rows.iter().enumerate() {
        card.pair(312.0 + i as f32 * 30.0, SIDE, name, value, 18.0, INK);
    }
}

fn days(n: usize) -> String {
    format!("{n} day{}", if n == 1 { "" } else { "s" })
}

fn numbers(card: &Card, w: &Wrapped, _: Art) {
    card.left(38.0, "What it was worth", text(21.0), PLUM);
    let round = |dollars: f64| {
        let whole = group_digits(&format!("{:.0}", dollars.max(0.0)));
        if dollars < 100.0 || is_private() {
            money(dollars, 2)
        } else {
            format!("${whole}")
        }
    };
    let mut y = 156.0;
    let (all, unpriced) = (w.totals.tokens.total(), w.totals.unpriced_tokens);
    if all > 0 && unpriced >= all {
        card.left(90.0, &short(all), bold(62.0), PLUM);
        card.left(132.0, "tokens without a known price", text(17.0), PLUM);
    } else {
        card.left(90.0, &round(w.totals.cost), bold(62.0), PLUM);
        card.left(132.0, "at API prices", text(17.0), PLUM);
        if let Some(note) = view::unpriced(unpriced) {
            card.left(y, &note, text(15.0), PLUM);
            y += 23.0;
        }
    }
    if w.totals.cache_saved > 0.0 {
        let words = format!("and {} saved by the cache", round(w.totals.cache_saved));
        card.left(y, &words, text(17.0), PLUM);
    }
    let count = |n: u64| group_digits(&n.to_string());
    let (_, most) = w.busiest;
    let rows = [
        ("Days with AI", count(w.days as u64)),
        ("Sessions", count(w.sessions as u64)),
        ("Requests", count(w.totals.requests)),
        ("Most in a day", short(most)),
        ("Tokens written", short(w.totals.tokens.output)),
    ];
    for (i, (name, value)) in rows.iter().enumerate() {
        let y = 214.0 + i as f32 * 38.0;
        card.pair(y, SIDE, name, value, 20.0, PLUM);
        let line = Color32::from_black_alpha(28);
        card.block((SIDE, y + 18.0), (SIZE.x - SIDE, y + 19.2), 0.0, line);
    }
}

fn cups(card: &Card, w: &Wrapped, art: Art) {
    const MOST: usize = 12;
    card.left(38.0, "My trophies", text(21.0), PLUM);
    let words = match w.trophies.len() {
        0 => "None yet".to_owned(),
        n => format!("{n} won"),
    };
    card.left(78.0, &words, bold(40.0), PLUM);
    let palette = look::Skin::Classic.palette(false);
    for (i, trophy) in w.trophies.iter().take(MOST).enumerate() {
        let (column, row) = (i % 3, i / 3);
        let x = 78.0 + column as f32 * 102.0;
        let y = 142.0 + row as f32 * 74.0;
        let center = card.at(x, y);
        let radius = 22.0 * card.scale;
        medal(card.p, art.0, center, radius, trophy, &palette);
        let at = (x, y + 34.0);
        let name = trophy.name;
        card.write(at, Align2::CENTER_CENTER, 96.0, name, bold(13.0), PLUM);
    }
}

/// How much of the page a card takes when it is `wide`.
pub fn high(wide: f32) -> f32 {
    wide * SIZE.y / SIZE.x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trophies::tests::day;
    use jiff::{ToSpan, civil::date};
    use tokhog_core::StoryYear;

    fn story() -> Story {
        let mut days: Vec<_> = (0..5)
            .map(|i| day(date(2026, 11, 3) + i.days(), Tool::Claude, 1000, 23))
            .collect();
        days.push(day(date(2027, 1, 2), Tool::Codex, 5, 9));
        let year = |year, models: &[(&str, u64)]| StoryYear {
            year,
            models: models.iter().map(|&(m, n)| (m.to_owned(), n)).collect(),
            sessions: 2,
        };
        Story {
            days,
            years: vec![
                year(2026, &[("a/x", 3000), ("y", 1500), ("b/x", 500)]),
                year(2027, &[("y", 5)]),
            ],
        }
    }

    #[test]
    fn january_still_looks_back() {
        let story = story();
        assert_eq!(choose(&story, date(2027, 1, 31)), Some(2026));
        assert_eq!(choose(&story, date(2027, 2, 1)), Some(2027));
        assert_eq!(choose(&Story::default(), date(2027, 2, 1)), None);
    }

    #[test]
    fn a_year_is_added_up_from_its_own_days() {
        let mut story = story();
        story.days.pop();
        story.years.pop();
        let w = Wrapped::new(&story).unwrap();
        assert_eq!((w.year, w.days, w.longest), (2026, 5, 5));
        assert_eq!(w.since, Some(date(2026, 11, 3)));
        assert_eq!(w.models[0], ("x".to_owned(), 3500));
        assert_eq!(w.kind.0, "a Night hog");
        assert_eq!(w.totals.tokens.total(), 5000);
        assert_eq!(w.file(0), "tokhog-wrapped-2026-1.png");
    }
}
