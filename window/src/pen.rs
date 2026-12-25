//! The "Hog" page: the living hog, the race of the week and the trophies.

use std::time::{Duration, Instant};

use egui::{
    self, Align2, Color32, Painter, Pos2, Rect, RichText, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use jiff::{ToSpan, Zoned, civil::Date};
use tokhog_core::{Story, Tool};

use crate::hogs::{Hogs, Large, Living, Mood, Pose};
use crate::life::Life;
use crate::look::{Palette, band, bar, bold, clicked, fit, rgb, right, text};
use crate::more::{heading, words};
use crate::outfit::THINGS;
use crate::settings::Settings;
use crate::trophies::{self, Trophy};
use crate::view::short;
use crate::wrapped;

const RACE: Duration = Duration::from_secs(6);
/// Time between the pictures of the race.
const FRAME: Duration = Duration::from_millis(33);
/// Twice a second is enough for breathing, and costs next to nothing.
const BREATH: Duration = Duration::from_millis(500);
/// The colour of the logo's snout, and those of the confetti.
const PLUM: u32 = 0x4A0A33;
const PAPER: [u32; 4] = [0xF7D34E, 0x6FC7B7, 0x9DB2FF, 0xFF8A8F];

/// What the person did on the page.
#[derive(Default)]
pub struct Done {
    /// Asked for the pictures of the year.
    pub wrapped: bool,
    /// Turned the pet on or off.
    pub pet: bool,
    /// Put on or took off the thing with this key.
    pub thing: Option<&'static str>,
}

/// What the page remembers while it is open.
#[derive(Default)]
pub struct State {
    /// When the race began.
    race: Option<Instant>,
    /// Whether the things to wear are shown.
    dressing: bool,
}

pub fn page(
    ui: &mut Ui,
    c: &Palette,
    (hogs, large): (&Hogs, &Large),
    life: &Life,
    story: Option<&Story>,
    settings: &Settings,
    state: &mut State,
) -> Done {
    let mut done = Done::default();
    scene(ui, c, large, life);
    let Some(story) = story else {
        words(ui, c, "Looking through your logs...");
        return done;
    };
    let mut list = trophies::all(story);
    trophies::keep(&mut list, settings.trophies.as_deref().unwrap_or_default());
    ui.horizontal(|ui| {
        if ui
            .add(egui::Button::new("Dress up").selected(state.dressing))
            .clicked()
        {
            state.dressing = !state.dressing;
        }
        if let Some(year) = wrapped::year(story) {
            let button = ui.button(format!("Tokhog Wrapped {year}"));
            done.wrapped = button.clicked();
        }
    });
    if state.dressing {
        done.thing = wardrobe(ui, c, &hogs.living, &list, settings);
    }
    if cfg!(windows) {
        let mut on = settings.pet;
        let words = "Desktop pet: let it walk on the taskbar";
        done.pet = ui.checkbox(&mut on, words).changed();
    }
    run(ui, c, hogs, story, &mut state.race);
    cups(ui, c, large, list, settings.trophies.as_deref());
    ui.add_space(10.0);
    done
}

/// Everything it can wear. What is not unlocked yet is faint.
fn wardrobe(
    ui: &mut Ui,
    c: &Palette,
    living: &Living,
    trophies: &[Trophy],
    settings: &Settings,
) -> Option<&'static str> {
    const COLUMNS: usize = 6;
    const GAP: f32 = 5.0;
    let mut chosen = None;
    let mut told = None;
    let things: Vec<_> = (THINGS.iter().enumerate())
        .filter_map(|(i, t)| Some((i, t, trophies.iter().find(|y| y.key == t.trophy)?)))
        .collect();
    let side = (ui.available_width() - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
    for row in things.chunks(COLUMNS) {
        let line = band(ui, side);
        for (n, &(i, thing, trophy)) in row.iter().enumerate() {
            let corner = line.min + vec2(n as f32 * (side + GAP), 0.0);
            let rect = Rect::from_min_size(corner, vec2(side, side));
            let on = settings.wears.iter().any(|k| k == thing.key);
            // Worn things can always be taken off.
            let open = trophy.won() || on;
            let p = ui.painter();
            // Some things are dark themselves.
            let back = if ui.visuals().dark_mode {
                c.soft.gamma_multiply(if open { 0.7 } else { 0.25 })
            } else if open {
                c.track
            } else {
                Color32::TRANSPARENT
            };
            let color = if open {
                Color32::WHITE
            } else {
                Color32::from_white_alpha(80)
            };
            p.rect_filled(rect, 6, back);
            let edge = if on { (2.5, c.main) } else { (1.0, c.track) };
            p.rect_stroke(rect, 6, edge, StrokeKind::Inside);
            living.thing(p, rect.shrink(6.0), i, color);
            let name = if open {
                thing.name.to_owned()
            } else {
                format!("{}: win \"{}\"", thing.name, trophy.name)
            };
            if clicked(ui, rect, &name, c.ink) && open {
                chosen = Some(thing.key);
            }
            if ui.rect_contains_pointer(rect) {
                told = Some(name);
            }
        }
    }
    let usual = "Each trophy unlocks something to wear.";
    words(ui, c, told.as_deref().unwrap_or(usual));
    chosen
}

fn scene(ui: &mut Ui, c: &Palette, large: &Large, life: &Life) {
    let rect = band(ui, 172.0);
    // A still picture unless someone is looking.
    let beat = if ui.input(|i| i.focused) {
        ui.ctx().request_repaint_after(BREATH);
        (ui.input(|i| i.time) / BREATH.as_secs_f64()) as usize
    } else {
        0
    };
    let p = ui.painter();
    let feet = pos2(rect.center().x, rect.bottom() - 10.0);
    let wide = life.wide() * if beat % 2 == 1 { 1.02 } else { 1.0 };
    let ground = vec2(70.0 * wide + 14.0, 7.0);
    p.add(Shape::ellipse_filled(feet, ground, c.track));
    (large.living).whole(p, feet, 142.0, &Pose::new(life.mood, wide));
    let side = pos2(feet.x + 62.0 + 18.0 * wide, rect.top() + 62.0);
    match life.mood {
        Mood::Asleep => {
            for i in 0..=(beat % 3) {
                let i = i as f32;
                let at = side + vec2(i * 13.0, -i * 17.0);
                let font = bold(15.0 + 5.0 * i);
                p.text(at, Align2::CENTER_CENTER, "z", font, c.soft);
            }
        }
        Mood::Party => {
            for i in 0..26_usize {
                // Scattered, but the same each time.
                let across = (i * 89 % 100) as f32 / 100.0;
                let down = ((i * 37 + beat * 9) % 100) as f32 / 100.0;
                let at = rect.lerp_inside(vec2(across, down));
                let bit = Rect::from_center_size(at, vec2(5.0, 7.0));
                p.rect_filled(bit, 1, rgb(PAPER[i % PAPER.len()]));
            }
        }
        Mood::Awake | Mood::Worried => {}
    }
    let (first, second) = life.words();
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(first).font(bold(c.unit + 3.0)).color(c.ink));
        ui.label(RichText::new(second).font(text(c.unit - 1.0)).color(c.soft));
    });
    ui.add_space(4.0);
}

/// What a tool used up to and with each of the seven days.
struct Lane {
    tool: Tool,
    sums: [u64; 7],
}

fn lanes(story: &Story, today: Date) -> Vec<Lane> {
    let first = today.saturating_sub(6.days());
    let mut lanes: Vec<Lane> = vec![];
    for day in (story.days.iter()).filter(|d| d.date >= first && d.date <= today) {
        let i = first.until(day.date).map_or(0, |s| s.get_days()) as usize;
        for &(tool, n) in &day.tools {
            let lane = match lanes.iter().position(|l| l.tool == tool) {
                Some(i) => &mut lanes[i],
                None => {
                    lanes.push(Lane { tool, sums: [0; 7] });
                    lanes.last_mut().expect("one was just added")
                }
            };
            lane.sums[i..].iter_mut().for_each(|s| *s += n);
        }
    }
    lanes.sort_by_key(|l| std::cmp::Reverse(l.sums[6]));
    lanes.retain(|l| l.sums[6] > 0);
    lanes
}

/// What `lane` had used after `days`, which need not be whole.
fn at(lane: &Lane, days: f32) -> f64 {
    let whole = (days as usize).min(6);
    let before = whole.checked_sub(1).map_or(0, |i| lane.sums[i]) as f64;
    let after = lane.sums[whole] as f64;
    before + (after - before) * f64::from((days - whole as f32).clamp(0.0, 1.0))
}

fn run(ui: &mut Ui, c: &Palette, hogs: &Hogs, story: &Story, race: &mut Option<Instant>) {
    const MOST: usize = 6;
    heading(ui, c, "Race of the week");
    let today = Zoned::now().date();
    let lanes = lanes(story, today);
    let Some(first) = lanes.first() else {
        return words(ui, c, "Nobody ran in the last seven days.");
    };
    let most = first.sums[6] as f64;
    let since = race.get_or_insert_with(Instant::now).elapsed();
    let days = (since.as_secs_f32() / RACE.as_secs_f32()).min(1.0) * 7.0;
    let running = days < 7.0;
    if running {
        ui.ctx().request_repaint_after(FRAME);
    }
    for (place, lane) in lanes.iter().take(MOST).enumerate() {
        let now = at(lane, days);
        let line = band(ui, 16.0);
        let p = ui.painter();
        let used = short(now as u64);
        let used = right(p, line.right_center(), &used, bold(c.unit - 1.0), c.ink);
        let name = if running {
            lane.tool.title().to_owned()
        } else {
            format!("{}. {}", place + 1, lane.tool.title())
        };
        let room = used.left() - line.left() - 8.0;
        fit(
            p,
            line.left_center(),
            room,
            &name,
            text(c.unit - 1.0),
            c.soft,
        );
        let line = band(ui, 24.0);
        let p = ui.painter();
        let low = Rect::from_min_max(line.left_bottom() - vec2(0.0, 3.0), line.max);
        p.rect_filled(low, 1, c.track);
        // The root keeps small tools in sight of a leader a hundred times ahead.
        let part = (now / most).sqrt() as f32;
        let hop = if running && (since.as_millis() / 120 + place as u128).is_multiple_of(2) {
            3.0
        } else {
            0.0
        };
        let x = line.left() + part * (line.width() - 26.0);
        let start = pos2(x, line.center().y - 1.0 - hop);
        hogs.draw(p, start, 24.0, lane.tool.title());
    }
    if running {
        let day = today.saturating_sub((6 - (days as i32).min(6)).days());
        words(ui, c, &day.strftime("%A").to_string());
    } else {
        ui.horizontal(|ui| {
            if ui.button("Race again").clicked() {
                *race = Some(Instant::now());
            }
            words(ui, c, "Tokens in the last 7 days");
        });
    }
}

fn cups(ui: &mut Ui, c: &Palette, large: &Large, mut list: Vec<Trophy>, seen: Option<&[String]>) {
    let won = list.iter().filter(|t| t.won()).count();
    heading(ui, c, &format!("Trophies, {won} of {}", list.len()));
    // Those won first, then those nearest to it.
    list.sort_by(|a, b| b.part.total_cmp(&a.part));
    for trophy in &list {
        let line = band(ui, 40.0);
        let p = ui.painter();
        let center = pos2(line.left() + 16.0, line.center().y);
        medal(p, large, center, 15.0, trophy, c);
        let x = line.left() + 41.0;
        let (upper, lower) = (line.center().y - 8.0, line.center().y + 9.0);
        let new = trophy.won() && seen.is_some_and(|s| !s.iter().any(|k| k == trophy.key));
        let end = pos2(line.right(), upper);
        let end = match (new, trophy.date) {
            (true, _) => right(p, end, "New!", bold(c.unit - 1.0), c.hot_ink).left(),
            (_, Some(date)) if trophy.won() => {
                let date = date.strftime("%-d %b %Y").to_string();
                right(p, end, &date, text(c.unit - 1.5), c.soft).left()
            }
            _ => line.right(),
        };
        let color = if trophy.won() { c.ink } else { c.soft };
        let at = pos2(x, upper);
        fit(p, at, end - x - 6.0, trophy.name, bold(c.unit), color);
        let room = line.right() - x;
        fit(
            p,
            pos2(x, lower),
            room,
            trophy.how,
            text(c.unit - 1.5),
            c.soft,
        );
        if !trophy.won() {
            let track = Rect::from_min_max(pos2(x, line.bottom() - 2.0), line.max);
            bar(p, track, trophy.part, 1, c.track, c.main);
        }
    }
}

/// A gold coin with the trophy's sign, or a grey one until it is won.
pub fn medal(p: &Painter, large: &Large, center: Pos2, radius: f32, trophy: &Trophy, c: &Palette) {
    let (edge, face, sign) = if trophy.won() {
        (rgb(PLUM), rgb(0xF7D34E), rgb(PLUM))
    } else {
        (c.track, Color32::TRANSPARENT, c.soft)
    };
    let line = Stroke::new(radius * 0.11, edge);
    p.circle(center, radius * 0.94, face, line);
    large.sign(p, center, radius * 1.15, trophy.key, sign);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trophies::tests::day;
    use jiff::civil::date;

    #[test]
    fn the_race_adds_up_day_by_day() {
        let today = date(2026, 12, 24);
        let story = Story {
            days: vec![
                day(date(2026, 12, 17), Tool::Cursor, 9999, 9),
                day(date(2026, 12, 18), Tool::Claude, 100, 9),
                day(date(2026, 12, 20), Tool::Codex, 500, 9),
                day(today, Tool::Claude, 300, 9),
            ],
            years: vec![],
        };
        let lanes = lanes(&story, today);
        assert_eq!((lanes[0].tool, lanes[0].sums[6]), (Tool::Codex, 500));
        assert_eq!(lanes[1].sums, [100, 100, 100, 100, 100, 100, 400]);
        assert_eq!(lanes.len(), 2);
        assert_eq!(at(&lanes[1], 0.5), 50.0);
        assert_eq!(at(&lanes[1], 6.5), 250.0);
        assert_eq!(at(&lanes[1], 7.0), 400.0);
    }
}
