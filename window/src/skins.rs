//! The five skins. Each draws the same `View` its own way.

use egui::{
    Align2, Color32, FontId, Pos2, Rect, ScrollArea, Shape, Stroke, StrokeKind, Ui, UiBuilder,
    pos2, vec2,
};

use crate::hogs::Hogs;
use crate::look::{
    Palette, Skin, band, bar, bold, clicked, cross, dashes, fit, left, link, rgb, right, text,
    wrapped,
};
use crate::view::{Group, Limit, Nav, Page, Row, View, group_digits, short, tokens};

const SIDE: f32 = 16.0;

pub fn draw(ui: &mut Ui, skin: Skin, c: &Palette, view: &View, nav: &mut Nav) {
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let sheet = sheet(ui, skin, c);
    // The colours of the scroll bar.
    ui.visuals_mut().extreme_bg_color = Color32::TRANSPARENT;
    ui.visuals_mut().widgets.inactive.bg_fill = c.track;
    match skin {
        Skin::Headline => headline(ui, c, view, nav),
        Skin::Receipt => receipt(ui, sheet, c, view, nav),
        Skin::Tiles => tiles(ui, c, view, nav),
        Skin::Board => board(ui, c, view, nav),
        Skin::Classic => classic(ui, c, view, nav),
    }
}

/// Fills the window, and returns the part to write on.
pub fn sheet(ui: &Ui, skin: Skin, c: &Palette) -> Rect {
    let all = ui.max_rect();
    ui.painter().rect_filled(all, 0, c.bg);
    if skin != Skin::Receipt {
        return all;
    }
    let paper = all.shrink2(vec2(8.0, 8.0));
    let paper = paper.with_max_y(paper.bottom() - 6.0);
    ui.painter().rect_filled(paper, 0, c.panel);
    const TEETH: usize = 27;
    let step = paper.width() / TEETH as f32;
    for i in 0..TEETH {
        let x = paper.left() + i as f32 * step;
        let y = paper.bottom() - 0.5;
        let tooth = vec![pos2(x, y), pos2(x + step, y), pos2(x + step / 2.0, y + 8.0)];
        ui.painter()
            .add(Shape::convex_polygon(tooth, c.panel, Stroke::NONE));
    }
    paper
}

/// The name and what to do with the window, and below it the three periods, More
/// and Settings.
pub fn top(ui: &mut Ui, c: &Palette, nav: &mut Nav) {
    let size = c.unit;
    let name = band(ui, 34.0).shrink2(vec2(SIDE, 0.0));
    let y = name.bottom() - 14.0;
    let logo = Rect::from_center_size(pos2(name.left() + 11.0, y), vec2(22.0, 22.0));
    let wide = 0.6 + 0.32 * nav.life.wide();
    (nav.hogs.living).head(ui.painter(), logo.center(), 24.0, nav.life.mood, wide);
    if clicked(ui, logo.expand(3.0), "The living hog", c.soft) {
        nav.page = toggle(nav.page, Page::Hog);
    }
    let at = pos2(logo.right() + 7.0, y);
    left(ui.painter(), at, "Tokhog", bold(size + 2.0), c.ink);
    nav.mini |= crate::more::shrink(ui, pos2(name.right() - 27.0, y), c.soft);
    nav.private |= crate::look::eye(ui, pos2(name.right() - 51.0, y), c.soft);
    nav.close |= cross(ui, pos2(name.right() - 5.0, y), c.soft);

    let line = band(ui, 32.0).shrink2(vec2(SIDE, 0.0));
    let y = line.center().y;
    let mut x = line.left();
    for (i, name) in ["Day", "Month", "All"].into_iter().enumerate() {
        let on = nav.period == i && nav.page == Page::Numbers;
        let (font, color) = choice(on, size, c);
        let (hit, rect) = link(ui, pos2(x, y), false, name, font, color);
        if on {
            underline(ui, rect, c.main);
        }
        if hit {
            nav.period = i;
            nav.page = Page::Numbers;
        }
        x = rect.right() + 14.0;
    }
    for (page, name) in [(Page::More, "More"), (Page::Hog, "Hog")] {
        let on = nav.page == page;
        let (font, color) = choice(on, size, c);
        let (hit, rect) = link(ui, pos2(x, y), false, name, font, color);
        if on {
            underline(ui, rect, c.main);
        }
        if hit {
            nav.page = toggle(nav.page, page);
        }
        x = rect.right() + 14.0;
    }
    let on = nav.page == Page::Settings;
    let (font, color) = choice(on, size, c);
    let (hit, rect) = link(
        ui,
        pos2(line.right(), y),
        true,
        if nav.new_version {
            "Update"
        } else {
            "Settings"
        },
        font,
        color,
    );
    if on {
        underline(ui, rect, c.main);
    }
    if hit {
        nav.page = toggle(nav.page, Page::Settings);
    }
}

/// A second click on the name of a page leads back to the numbers.
fn toggle(now: Page, page: Page) -> Page {
    if now == page { Page::Numbers } else { page }
}

fn choice(on: bool, size: f32, c: &Palette) -> (FontId, Color32) {
    if on {
        (bold(size), c.ink)
    } else {
        (text(size), c.soft)
    }
}

fn underline(ui: &Ui, rect: Rect, color: Color32) {
    let line = Rect::from_min_size(rect.left_bottom(), vec2(rect.width(), 2.0));
    ui.painter().rect_filled(line, 0, color);
}

/// The hog of a row about a tool, at the left of `line`. Returns where the name starts.
fn of_row(ui: &Ui, nav: &Nav, line: Rect, size: f32, row: &Row) -> Pos2 {
    match nav.group {
        Group::Tools => (nav.hogs).draw(ui.painter(), line.left_center(), size, &row.name),
        _ => line.left_center(),
    }
}

/// Tools, models or projects.
fn groups(ui: &mut Ui, c: &Palette, view: &View, nav: &mut Nav, size: f32) -> Rect {
    let line = band(ui, 28.0);
    let mut x = line.left();
    for &group in &view.groups {
        let name = match group {
            Group::Tools => "Tools",
            Group::Models => "Models",
            Group::Projects => "Projects",
        };
        let on = nav.group == group;
        let (font, _) = choice(on, size, c);
        let color = if on { c.ink } else { c.soft };
        let (hit, rect) = link(ui, pos2(x, line.center().y), false, name, font, color);
        if hit {
            nav.group = group;
        }
        x = rect.right() + 12.0;
    }
    line
}

/// The scrolling part, with a margin at the sides.
fn body(ui: &mut Ui, side: f32, add: impl FnOnce(&mut Ui)) {
    // The scroll bar takes its room from the right margin.
    let width = ui.available_width() - 2.0 * side;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let area = ui.available_rect_before_wrap();
        let area = Rect::from_min_size(area.min + vec2(side, 0.0), vec2(width, area.height()));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.set_width(width);
            add(ui);
        });
        ui.add_space(12.0);
    });
}

fn reading(ui: &mut Ui, c: &Palette, view: &View, size: f32) {
    if view.sample {
        let line = band(ui, 20.0);
        left(
            ui.painter(),
            line.left_center(),
            "Sample numbers",
            text(size),
            c.soft,
        );
    }
    if let Some((what, part)) = &view.reading {
        let line = band(ui, 22.0);
        fit(
            ui.painter(),
            line.left_center(),
            line.width(),
            what,
            text(size),
            c.ink,
        );
        if let Some(part) = part {
            let line = band(ui, 4.0);
            bar(ui.painter(), line, *part, 1, c.track, c.main);
        }
        ui.add_space(8.0);
    }
    if !view.problems.is_empty() {
        let line = band(ui, 22.0);
        left(
            ui.painter(),
            line.left_center(),
            "Some logs could not be read",
            text(size),
            c.hot_ink,
        );
        ui.interact(line, ui.scope_id().with("problems"), egui::Sense::hover())
            .on_hover_text(&view.problems);
    }
}

/// The way to the other rows.
fn more(ui: &mut Ui, c: &Palette, name: Option<String>, nav: &mut Nav, size: f32) {
    if let Some(name) = name {
        let line = band(ui, 26.0);
        nav.all ^= link(ui, line.left_center(), false, &name, bold(size), c.main_ink).0;
    }
}

/// The end of a model's name tells more than its start.
fn model(name: &str) -> &str {
    let name = crate::view::bare_model(name);
    name.strip_prefix("claude-").unwrap_or(name)
}

fn count(row: &Row) -> String {
    short(tokens(&row.usage)) + if row.unfinished { "+" } else { "" }
}

/// When the limits were last seen, if that is a while ago.
fn as_of(ui: &mut Ui, c: &Palette, view: &View, size: f32) {
    if let Some(words) = &view.as_of {
        let line = band(ui, 20.0);
        let p = ui.painter();
        fit(
            p,
            line.left_center(),
            line.width(),
            words,
            text(size),
            c.soft,
        );
    }
}

fn percent(part: f32) -> String {
    format!("{:.0}%", part * 100.0)
}

fn period_words(nav: &Nav) -> &'static str {
    ["today", "this month", "in all"][nav.period]
}

// ---- Headline: one sentence says what matters most.

/// Where words of this width start, clear of the mark, in a bar from `start` that is
/// filled to `end`. And whether they are in the filled part.
fn beside_mark(start: f32, end: f32, mark: f32, wide: f32) -> (f32, bool) {
    let clear = |x: f32| {
        if (x - 5.0..x + wide + 5.0).contains(&mark) {
            mark + 7.0
        } else {
            x
        }
    };
    let x = clear(start + 9.0);
    if x + wide + 4.0 <= end {
        (x, true)
    } else {
        (clear(end + 8.0), false)
    }
}

fn headline(ui: &mut Ui, c: &Palette, view: &View, nav: &mut Nav) {
    top(ui, c, nav);
    body(ui, SIDE, |ui| {
        ui.add_space(4.0);
        let total = view.cost(&view.total);
        let (large, small) = match &view.headline {
            Some(words) => words.clone(),
            None => (
                format!("{total} {}", period_words(nav)),
                format!("{} tokens", short(tokens(&view.total))),
            ),
        };
        wrapped(ui, &large, bold(36.0), c.ink);
        ui.add_space(2.0);
        wrapped(ui, &small, text(16.0), c.soft);
        ui.add_space(12.0);
        reading(ui, c, view, 16.0);
        for limit in &view.limits {
            let line = band(ui, 24.0);
            let name = format!("{}, {}", limit.tool, limit.window);
            let at = (nav.hogs).draw(ui.painter(), line.left_center(), 18.0, limit.tool);
            let end = right(
                ui.painter(),
                line.right_center(),
                &limit.resets,
                text(16.0),
                c.soft,
            );
            let room = end.left() - at.x - 8.0;
            fit(ui.painter(), at, room, &name, bold(17.0), c.ink);
            let lane = band(ui, 28.0);
            let (fill, on) = if limit.hot {
                (c.hot, c.on_hot)
            } else {
                (c.main, c.on_main)
            };
            bar(ui.painter(), lane, limit.used, 3, c.track, fill);
            let words = percent(limit.used);
            let end = lane.left() + lane.width() * limit.used;
            let mark = lane.left() + lane.width() * limit.time;
            let wide = ui.painter().layout_no_wrap(words.clone(), bold(18.0), on);
            let (x, inside) = beside_mark(lane.left(), end, mark, wide.size().x);
            let on = if inside { on } else { c.ink };
            let at = pos2(x, lane.center().y);
            left(ui.painter(), at, &words, bold(18.0), on);
            // It sticks out below only, clear of the name above.
            let mark = Rect::from_min_size(pos2(mark - 1.0, lane.top()), vec2(2.0, 33.0));
            ui.painter().rect_filled(mark, 0, c.ink);
            ui.add_space(12.0);
        }
        if !view.limits.is_empty() {
            let line = band(ui, 18.0);
            let mark = Rect::from_center_size(line.left_center(), vec2(2.0, 12.0));
            ui.painter().rect_filled(mark, 0, c.ink);
            let words = "where you'd be if you used it evenly";
            left(
                ui.painter(),
                line.left_center() + vec2(9.0, 0.0),
                words,
                text(15.0),
                c.soft,
            );
            ui.add_space(8.0);
        }
        as_of(ui, c, view, 15.0);
        if let Some(alert) = &view.alert {
            let on = rgb(0x2A1E02);
            let box_ = band(ui, 46.0);
            ui.painter().rect_filled(box_, 3, rgb(0xF2C14E));
            let at = box_.left_top() + vec2(10.0, 14.0);
            fit(
                ui.painter(),
                at,
                box_.width() - 20.0,
                &alert.title,
                bold(16.0),
                on,
            );
            let at = at + vec2(0.0, 18.0);
            fit(
                ui.painter(),
                at,
                box_.width() - 20.0,
                &alert.text,
                text(15.0),
                on,
            );
            ui.add_space(12.0);
        }
        if view.headline.is_some() {
            let line = band(ui, 34.0);
            let words = format!("{total} {}", period_words(nav));
            left(ui.painter(), line.left_center(), &words, bold(25.0), c.ink);
            let words = format!("{} tokens", short(tokens(&view.total)));
            right(
                ui.painter(),
                line.right_center(),
                &words,
                text(16.0),
                c.soft,
            );
        }
        if let Some((spent, most)) = view.budget {
            ui.add_space(6.0);
            let line = band(ui, 6.0);
            bar(ui.painter(), line, (spent / most) as f32, 2, c.track, c.ink);
            let line = band(ui, 22.0);
            let words = format!(
                "{} left of your budget",
                view.money((most - spent).max(0.0))
            );
            left(ui.painter(), line.left_center(), &words, text(16.0), c.soft);
        }
        if let Some(saved) = view.cache_saved {
            let line = band(ui, 20.0);
            let words = format!("Cache saved you {}", view.money(saved));
            left(ui.painter(), line.left_center(), &words, text(16.0), c.soft);
        }
        ui.add_space(6.0);
        groups(ui, c, view, nav, 17.0);
        let (rows, rest) = view.shown(8, nav);
        if rows.is_empty() {
            wrapped(ui, view.nothing(nav), text(16.0), c.soft);
        }
        let most = rows.first().map_or(1, |r| tokens(&r.usage)) as f32;
        for row in rows {
            let line = band(ui, 25.0);
            let cost = view.cost(&row.usage);
            let used = right(ui.painter(), line.right_center(), &cost, bold(17.0), c.ink);
            let at = pos2(line.right() - 92.0, line.center().y)
                .min(used.left_center() - vec2(12.0, 0.0));
            let used = right(ui.painter(), at, &count(row), text(16.0), c.soft);
            let at = of_row(ui, nav, line, 17.0, row);
            let width = used.left() - at.x - 8.0;
            fit(ui.painter(), at, width, &row.name, text(17.0), c.ink);
            let line = band(ui, 4.0);
            let part = tokens(&row.usage) as f32 / most;
            bar(ui.painter(), line, part, 1, c.track, c.main);
        }
        more(ui, c, rest, nav, 16.0);
        if let Some(words) = view.unpriced() {
            ui.add_space(6.0);
            wrapped(ui, &words, text(15.0), c.soft);
        }
    });
}

// ---- Receipt: columns that add up.

fn receipt(ui: &mut Ui, paper: Rect, c: &Palette, view: &View, nav: &mut Nav) {
    ui.scope_builder(UiBuilder::new().max_rect(paper), |ui| {
        ui.shrink_clip_rect(paper);
        top(ui, c, nav);
        body(ui, 16.0, |ui| {
            let line = band(ui, 26.0);
            let p = ui.painter();
            p.text(
                line.center(),
                Align2::CENTER_CENTER,
                &view.title,
                bold(14.0),
                c.ink,
            );
            dashes(ui, c.soft);
            reading(ui, c, view, 12.0);
            let line = groups(ui, c, view, nav, 12.0);
            let tokens_at = line.right() - 88.0;
            right(
                ui.painter(),
                line.right_center(),
                "cost",
                text(11.0),
                c.soft,
            );
            if view.groups.len() < 3 {
                right(
                    ui.painter(),
                    pos2(tokens_at, line.center().y),
                    "tokens",
                    text(11.0),
                    c.soft,
                );
            }
            let (rows, rest) = view.shown(8, nav);
            if rows.is_empty() {
                wrapped(ui, view.nothing(nav), text(12.0), c.soft);
            }
            for row in rows {
                let line = band(ui, 21.0);
                let y = line.center().y;
                let cost = view.cost(&row.usage).replace('$', "");
                let used = right(ui.painter(), line.right_center(), &cost, text(13.0), c.ink);
                let x = tokens_at.min(used.left() - 8.0);
                let used = right(ui.painter(), pos2(x, y), &count(row), text(13.0), c.ink);
                let at = of_row(ui, nav, line, 15.0, row);
                let width = used.left() - at.x - 8.0;
                fit(ui.painter(), at, width, &row.name, text(13.0), c.ink);
            }
            more(ui, c, rest, nav, 12.0);
            dashes(ui, c.soft);
            let line = band(ui, 46.0);
            left(
                ui.painter(),
                line.left_center() - vec2(0.0, 9.0),
                "Total",
                bold(15.0),
                c.ink,
            );
            let words = format!("{} tokens", short(tokens(&view.total)));
            left(
                ui.painter(),
                line.left_center() + vec2(0.0, 11.0),
                &words,
                text(12.0),
                c.soft,
            );
            let total = view.cost(&view.total);
            let size = if total.len() > 10 { 22.0 } else { 30.0 };
            right(ui.painter(), line.right_center(), &total, bold(size), c.ink);
            let mut item = |name: &str, dollars: f64| {
                let line = band(ui, 20.0);
                left(ui.painter(), line.left_center(), name, text(12.0), c.ink);
                let value = view.money(dollars).replace('$', "");
                right(ui.painter(), line.right_center(), &value, text(12.0), c.ink);
            };
            if let Some(saved) = view.cache_saved {
                item("You saved with cache", saved);
            }
            if let Some((spent, most)) = view.budget {
                item("Left of your budget", (most - spent).max(0.0));
            }
            if let Some(words) = view.unpriced() {
                wrapped(ui, &words, text(12.0), c.soft);
            }
            if !view.limits.is_empty() {
                dashes(ui, c.soft);
                let line = band(ui, 22.0);
                left(
                    ui.painter(),
                    line.left_center(),
                    "Plan limits",
                    bold(13.0),
                    c.ink,
                );
            }
            for limit in &view.limits {
                let hot = limit.hot;
                let fill = if hot { c.hot } else { c.main };
                let line = band(ui, 18.0);
                let font = if hot { bold(11.5) } else { text(11.5) };
                let color = if hot { c.hot_ink } else { c.soft };
                let used = right(ui.painter(), line.right_center(), &limit.end, font, color);
                let name = format!("{} {}", limit.tool, limit.window);
                let at = (nav.hogs).draw(ui.painter(), line.left_center(), 14.0, limit.tool);
                let width = used.left() - at.x - 6.0;
                fit(ui.painter(), at, width, &name, text(11.5), c.ink);
                let line = band(ui, 18.0);
                right(
                    ui.painter(),
                    line.right_center(),
                    &percent(limit.used),
                    bold(12.0),
                    fill,
                );
                for i in 0..20 {
                    let at = line.left_center() + vec2(5.0 + i as f32 * 12.0, 0.0);
                    if i as f32 + 0.5 < limit.used * 20.0 {
                        ui.painter().circle_filled(at, 4.2, fill);
                    } else {
                        let ring = Stroke::new(1.0, c.track);
                        ui.painter().circle_stroke(at, 3.8, ring);
                    }
                }
            }
            as_of(ui, c, view, 11.5);
            if let Some(alert) = &view.alert {
                ui.add_space(8.0);
                let box_ = band(ui, 42.0);
                let line = Stroke::new(1.5, c.hot);
                ui.painter().rect_stroke(box_, 2, line, StrokeKind::Inside);
                let width = box_.width() - 16.0;
                let at = box_.left_top() + vec2(8.0, 13.0);
                fit(ui.painter(), at, width, &alert.title, bold(11.5), c.hot_ink);
                let at = at + vec2(0.0, 16.0);
                fit(ui.painter(), at, width, &alert.text, text(11.5), c.hot_ink);
            }
            // At the foot of the paper, if that is still empty.
            let foot = paper.bottom() - ui.cursor().top();
            if foot > 86.0 {
                ui.add_space(foot - 84.0);
                let code = band(ui, 36.0);
                stripes(ui, code, tokens(&view.total), c.ink);
                let p = ui.painter();
                let at = code.center_bottom() + vec2(0.0, 14.0);
                let words = "THANK YOU FOR FEEDING THE HOG";
                p.text(at, Align2::CENTER_CENTER, words, text(11.0), c.soft);
            }
        });
    });
}

/// Lines like those of a shop's code, others for every number.
fn stripes(ui: &Ui, rect: Rect, number: u64, color: Color32) {
    let mut dice = number | 1;
    let mut x = rect.left();
    while x < rect.right() {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        let (wide, gap) = ((dice % 3 + 1) as f32, (dice / 3 % 3 + 1) as f32);
        let line = Rect::from_min_size(pos2(x, rect.top()), vec2(wide, rect.height()));
        ui.painter().rect_filled(line.intersect(rect), 0, color);
        x += wide + gap;
    }
}

// ---- Tiles: the more tokens, the larger the tile.

const TILES: [u32; 7] = [
    0xF59A4A, 0x6FC7B7, 0x9DB2FF, 0xF7D34E, 0xF3A3C6, 0xB9DE7C, 0xD5D2E2,
];
/// How large the tiles are. By rank and not by tokens: next to a tool that used
/// nearly all, the others would be too small for their names.
fn by_rank(n: usize) -> Vec<f32> {
    (1..=n).map(|rank| (rank as f32).powf(-0.8)).collect()
}

fn tiles(ui: &mut Ui, c: &Palette, view: &View, nav: &mut Nav) {
    top(ui, c, nav);
    let ink = rgb(0x16161D);
    body(ui, SIDE, |ui| {
        let line = band(ui, 40.0);
        let total = view.cost(&view.total);
        left(ui.painter(), line.left_center(), &total, bold(27.0), c.ink);
        let words = format!("{} tokens", short(tokens(&view.total)));
        let at = line.right_center() + vec2(0.0, 4.0);
        right(ui.painter(), at, &words, text(13.0), c.soft);
        ui.add_space(4.0);
        reading(ui, c, view, 13.0);
        if let Some(alert) = &view.alert {
            let box_ = band(ui, 46.0);
            ui.painter().rect_filled(box_, 6, c.main);
            let at = box_.left_top() + vec2(10.0, 14.0);
            fit(
                ui.painter(),
                at,
                box_.width() - 20.0,
                &alert.title,
                bold(13.0),
                c.on_main,
            );
            let at = at + vec2(0.0, 18.0);
            fit(
                ui.painter(),
                at,
                box_.width() - 20.0,
                &alert.text,
                text(12.0),
                c.on_main,
            );
        }
        groups(ui, c, view, nav, 14.0);
        if view.rows.is_empty() {
            wrapped(ui, view.nothing(nav), text(13.0), c.soft);
            return;
        }
        let (own, others) = view.rows.split_at(view.rows.len().min(TILES.len() - 1));
        let all = view.rows.iter().map(|r| tokens(&r.usage)).sum::<u64>() as f32;
        let share = |row: &Row| match tokens(&row.usage) as f32 / all.max(1.0) {
            part if part > 0.0 && part < 0.005 => "<1%".to_owned(),
            part => percent(part),
        };
        let parts = by_rank(own.len() + usize::from(!others.is_empty()));
        // The gaps between the tiles do not count at the edges.
        let area = band(ui, 360.0).expand(2.0);
        let mut left_over: Vec<&Limit> = view.limits.iter().collect();
        for (i, rect) in treemap(&parts, area).into_iter().enumerate() {
            let tile = rect.shrink(2.0);
            let color = rgb(TILES[if i < own.len() { i } else { TILES.len() - 1 }]);
            ui.painter().rect_filled(tile, 6, color);
            let inside = tile.shrink2(vec2(9.0, 6.0));
            let size = (tile.width() / 9.0)
                .min(tile.height() / 4.0)
                .clamp(11.0, 22.0);
            let Some(row) = own.get(i) else {
                let at = inside.left_top() + vec2(0.0, size * 0.65);
                let name = format!("{} more", others.len());
                fit(ui.painter(), at, inside.width(), &name, bold(size), ink);
                nav.all ^= clicked(ui, tile, "More tools", ink);
                continue;
            };
            if inside.width() < 110.0 {
                small_tile(ui, inside, nav, row, view, &share(row), ink);
                continue;
            }
            let name = (ui.painter()).layout_no_wrap(row.name.clone(), bold(size), ink);
            // Rather smaller than cut off.
            let size = (size * inside.width() / name.size().x).clamp(size.min(13.0), size);
            let mut at = inside.left_top() + vec2(0.0, size * 0.65);
            let name = (ui.painter()).layout_no_wrap(row.name.clone(), bold(size), ink);
            let mut start = at;
            if nav.group == Group::Tools && name.size().x + size * 1.6 < inside.width() {
                start = (nav.hogs).draw(ui.painter(), at, (size * 1.15).round(), &row.name);
            }
            let width = inside.right() - start.x;
            fit(ui.painter(), start, width, &row.name, bold(size), ink);
            // Half a price would mislead, so a small tile shows fewer decimals.
            let mut cost = view.cost(&row.usage);
            let font = text(size * 0.85);
            let galley = ui.painter().layout_no_wrap(cost.clone(), font, ink);
            if galley.size().x > inside.width() {
                cost = view.short_cost(&row.usage);
            }
            for words in [cost, count(row)] {
                at.y += size * 1.2;
                if at.y + size * 0.5 < inside.bottom() {
                    fit(
                        ui.painter(),
                        at,
                        inside.width(),
                        &words,
                        text(size * 0.85),
                        ink,
                    );
                }
            }
            // A tool's limits go into its tile where they fit.
            let of_tool = |l: &&Limit| nav.group == Group::Tools && l.tool == row.name;
            let limits: Vec<&Limit> = left_over.iter().copied().filter(of_tool).collect();
            let height = limits.len() as f32 * 34.0;
            if !limits.is_empty() && inside.width() > 125.0 && inside.bottom() - height > at.y + 8.0
            {
                for (i, limit) in limits.iter().enumerate() {
                    let y = inside.bottom() - height + i as f32 * 34.0;
                    let line =
                        Rect::from_min_size(pos2(inside.left(), y), vec2(inside.width(), 34.0));
                    limit_line(ui, line, limit, None, ink);
                }
                left_over.retain(|l| !of_tool(l));
            } else if inside.width() > 125.0 && inside.bottom() - at.y > 70.0 {
                let p = ui.painter();
                let at = inside.left_bottom() - vec2(0.0, 9.0);
                fit(p, at, inside.width(), "of the tokens", text(13.0), ink);
                let at = at - vec2(0.0, 24.0);
                left(p, at, &share(row), bold(30.0), ink);
            }
        }
        ui.add_space(6.0);
        for limit in left_over {
            let line = band(ui, 32.0);
            limit_line(ui, line, limit, Some(&nav.hogs), c.ink);
        }
        as_of(ui, c, view, 12.0);
        if let Some((spent, most)) = view.budget {
            let line = band(ui, 22.0);
            let words = format!(
                "{} left of your budget",
                view.money((most - spent).max(0.0))
            );
            left(ui.painter(), line.left_center(), &words, text(13.0), c.ink);
            let line = band(ui, 9.0);
            outlined(ui, line, (spent / most) as f32, c.ink);
        }
        if let Some(saved) = view.cache_saved {
            let line = band(ui, 24.0);
            let words = format!("Cache saved you {}", view.money(saved));
            left(ui.painter(), line.left_center(), &words, text(13.0), c.ink);
        }
        if let Some(words) = view.unpriced() {
            let line = band(ui, 24.0);
            left(ui.painter(), line.left_center(), &words, text(13.0), c.soft);
        }
        if nav.all {
            for row in others {
                let line = band(ui, 24.0);
                let words = format!("{}  {}", count(row), view.cost(&row.usage));
                let used = right(ui.painter(), line.right_center(), &words, text(13.0), c.ink);
                let width = used.left() - line.left() - 8.0;
                fit(
                    ui.painter(),
                    line.left_center(),
                    width,
                    &row.name,
                    bold(13.0),
                    c.ink,
                );
            }
        }
    });
}

/// A tool, model or project that used little: its name may take two lines.
fn small_tile(ui: &Ui, inside: Rect, nav: &Nav, row: &Row, view: &View, share: &str, ink: Color32) {
    let p = ui.painter();
    let mut y = inside.top();
    let room = |y: f32, more: f32| y + more <= inside.bottom() + 2.0;
    if nav.group == Group::Tools && room(y, 48.0) {
        let at = pos2(inside.left() - 1.0, y + 9.0);
        nav.hogs.draw(p, at, 18.0, &row.name);
        right(p, pos2(inside.right(), y + 9.0), share, bold(14.0), ink);
        y += 19.0;
    }
    let words = if nav.group == Group::Models {
        model(&row.name)
    } else {
        &row.name
    };
    // Small enough for its longest word, within reason.
    let fits = |size: f32| {
        let wide = |w: &str| p.layout_no_wrap(w.into(), bold(size), ink).size().x;
        words.split(' ').all(|w| wide(w) <= inside.width())
    };
    // The second largest is tall and has room for larger words.
    let sizes: &[f32] = if inside.height() > 130.0 {
        &[17.0, 15.0, 13.0, 12.0, 11.0, 10.0]
    } else {
        &[12.0, 11.0, 10.0]
    };
    let size = sizes.iter().copied().find(|&s| fits(s));
    let font = bold(size.unwrap_or(11.0));
    let mut job = egui::text::LayoutJob::simple(words.to_owned(), font, ink, inside.width());
    job.wrap.max_rows = if room(y, 42.0) { 2 } else { 1 };
    // Models and projects can be one long word.
    job.wrap.break_anywhere = size.is_none();
    let name = p.layout_job(job);
    let high = name.size().y;
    p.galley(pos2(inside.left(), y), name, ink);
    y += high;
    let mut cost = view.cost(&row.usage);
    let font = text(size.unwrap_or(11.0).max(12.0) - 0.5);
    let step = font.size + 3.5;
    let full = p.layout_no_wrap(cost.clone(), font.clone(), ink);
    if full.size().x > inside.width() {
        cost = view.short_cost(&row.usage);
    }
    for words in [cost, count(row)] {
        if room(y, step - 2.0) {
            let at = pos2(inside.left(), y + step / 2.0);
            fit(p, at, inside.width(), &words, font.clone(), ink);
            y += step;
        }
    }
}

fn limit_line(ui: &Ui, line: Rect, limit: &Limit, hogs: Option<&Hogs>, ink: Color32) {
    let p = ui.painter();
    let y = line.top() + 9.0;
    let size = if line.width() < 150.0 { 10.5 } else { 12.0 };
    let font = if limit.hot { bold(size) } else { text(size) };
    let used = right(p, pos2(line.right(), y), &limit.brief, font, ink);
    let start = pos2(line.left(), y);
    let (tool, at) = match hogs {
        Some(hogs) => (limit.tool, hogs.draw(p, start, 14.0, limit.tool)),
        None => ("", start),
    };
    let name = format!("{tool} {} {}", limit.window, percent(limit.used));
    let width = used.left() - at.x - 4.0;
    fit(p, at, width, name.trim_start(), bold(size), ink);
    let track = Rect::from_min_size(
        pos2(line.left(), line.top() + 18.0),
        vec2(line.width(), 9.0),
    );
    outlined(ui, track, limit.used, ink);
}

fn outlined(ui: &Ui, rect: Rect, part: f32, ink: Color32) {
    bar(ui.painter(), rect, part, 2, Color32::TRANSPARENT, ink);
    let line = Stroke::new(1.3, ink);
    ui.painter().rect_stroke(rect, 2, line, StrokeKind::Inside);
}

/// Splits `area` into one rectangle for each part, as square as they come.
/// `parts` go from large to small.
fn treemap(parts: &[f32], mut area: Rect) -> Vec<Rect> {
    let sum: f32 = parts.iter().sum();
    let scale = area.area() / sum;
    let sizes: Vec<f32> = parts.iter().map(|p| p * scale).collect();
    let mut out = vec![];
    let mut rest = &sizes[..];
    while !rest.is_empty() {
        let side = area.width().min(area.height());
        // The least square one among the first `n`, laid along the short side.
        let worst = |n: usize| {
            let deep = rest[..n].iter().sum::<f32>() / side;
            (rest[..n].iter())
                .map(|size| (size / deep / deep).max(deep * deep / size))
                .fold(0.0, f32::max)
        };
        let mut n = 1;
        while n < rest.len() && worst(n + 1) <= worst(n) {
            n += 1;
        }
        let deep = rest[..n].iter().sum::<f32>() / side;
        let wide = area.width() >= area.height();
        let mut at = area.min;
        for size in &rest[..n] {
            let long = size / deep;
            let (rect, step) = if wide {
                (vec2(deep, long), vec2(0.0, long))
            } else {
                (vec2(long, deep), vec2(long, 0.0))
            };
            out.push(Rect::from_min_size(at, rect));
            at += step;
        }
        if wide {
            area.min.x += deep;
        } else {
            area.min.y += deep;
        }
        rest = &rest[n..];
    }
    out
}

// ---- Board: split flaps, as in a station.

const FLAP: f32 = 10.3;
/// The first flap of a line, which has a hog on it.
const HOG: f32 = 19.0;

fn board(ui: &mut Ui, c: &Palette, view: &View, nav: &mut Nav) {
    top(ui, c, nav);
    body(ui, SIDE, |ui| {
        let line = band(ui, 40.0);
        left(
            ui.painter(),
            line.left_center(),
            &view.title,
            bold(20.0),
            c.main,
        );
        reading(ui, c, view, 12.0);
        flaps(
            ui,
            c,
            None,
            &[
                ("TOTAL", 7, false, c.main),
                (&short(tokens(&view.total)), 7, true, c.main),
                (&view.cost(&view.total), 14, true, c.main),
            ],
        );
        ui.add_space(8.0);
        if let Some(alert) = &view.alert {
            let box_ = band(ui, 40.0);
            ui.painter().rect_filled(box_, 2, c.hot);
            let at = box_.left_top() + vec2(8.0, 12.0);
            fit(
                ui.painter(),
                at,
                box_.width() - 16.0,
                &alert.title,
                bold(12.0),
                c.on_hot,
            );
            let at = at + vec2(0.0, 16.0);
            fit(
                ui.painter(),
                at,
                box_.width() - 16.0,
                &alert.text,
                text(12.0),
                c.on_hot,
            );
            ui.add_space(8.0);
        }
        if !view.limits.is_empty() {
            let line = band(ui, 22.0);
            left(
                ui.painter(),
                line.left_center(),
                "Plan limits",
                bold(12.0),
                c.ink,
            );
            right(
                ui.painter(),
                line.right_center(),
                "resets in",
                text(12.0),
                c.soft,
            );
            left(
                ui.painter(),
                pos2(line.left() + HOG + 11.0 * FLAP, line.center().y),
                "used",
                text(12.0),
                c.soft,
            );
        }
        for limit in &view.limits {
            let (name, window) = short_window(&limit.window);
            let tool = match name {
                "" => limit.tool.split(' ').next().unwrap_or_default(),
                name => name,
            };
            let end = short_end(&limit.brief);
            let color = if limit.hot { c.hot_ink } else { c.ink };
            flaps(
                ui,
                c,
                Some((&nav.hogs, limit.tool)),
                &[
                    (tool, 8, false, c.ink),
                    (&window, 3, false, c.ink),
                    (&percent(limit.used), 5, false, color),
                    (&end, 12, true, color),
                ],
            );
        }
        as_of(ui, c, view, 11.5);
        if !view.limits.is_empty() {
            ui.add_space(8.0);
        }
        groups(ui, c, view, nav, 12.0);
        let (rows, rest) = view.shown(9, nav);
        if rows.is_empty() {
            wrapped(ui, view.nothing(nav), text(12.0), c.soft);
        }
        for row in rows {
            let cost = view.cost(&row.usage);
            // The name gives way to a long price.
            let price = (cost.chars().count() + 1).clamp(9, 13);
            let tool = nav.group == Group::Tools;
            let name = match nav.group {
                Group::Models => model(&row.name),
                _ => &row.name,
            };
            flaps(
                ui,
                c,
                tool.then_some((&nav.hogs, row.name.as_str())),
                &[
                    (name, 22 - price, false, c.ink),
                    (&brief_count(row), 6, true, c.main),
                    (&cost, price, true, c.ink),
                ],
            );
        }
        more(ui, c, rest, nav, 12.0);
        let mut words: Vec<String> = vec![];
        if let Some((spent, most)) = view.budget {
            words.push(format!(
                "{} left of your budget",
                view.money((most - spent).max(0.0))
            ));
        }
        words.extend(
            view.cache_saved
                .map(|s| format!("Cache saved you {}", view.money(s))),
        );
        words.extend(view.unpriced());
        ui.add_space(6.0);
        for words in words {
            let line = band(ui, 19.0);
            left(ui.painter(), line.left_center(), &words, text(12.0), c.soft);
        }
    });
}

/// The model that a limit is for, if it is not for all, and its time on three flaps:
/// "Opus" and "WK" for "Opus week".
fn short_window(words: &str) -> (&str, String) {
    let (rest, last) = words.rsplit_once(' ').unwrap_or(("", words));
    let (name, window) = match last {
        "week" => (rest, "WK".to_owned()),
        "month" => (rest, "MO".to_owned()),
        // "5 hours" or "3 days".
        _ => {
            let (name, number) = rest.rsplit_once(' ').unwrap_or(("", rest));
            (name, number.to_owned() + &last[..last.len().min(1)])
        }
    };
    // The end of a long name tells more than its start.
    let name = if name.len() > 7 {
        name.rsplit('-').next().unwrap_or(name)
    } else {
        name
    };
    (name, window)
}

/// When a limit ends, on twelve flaps. Of a time far away only the day fits.
fn short_end(brief: &str) -> String {
    let short = |words: &str| {
        let words = words.to_uppercase().replace("OUT ", "OUT~");
        words.replace(' ', "").replace('~', " ")
    };
    match brief.rsplit_once(' ') {
        Some((day, _)) if short(brief).chars().count() > 12 => short(day),
        _ => short(brief),
    }
}

/// Without decimals from 100 on, to leave more flaps to the name.
fn brief_count(row: &Row) -> String {
    let words = count(row);
    match words.split_once('.') {
        Some((whole, rest)) if whole.len() > 2 => whole.to_owned() + &rest[1..],
        _ => words,
    }
}

/// One line of the board: words with their number of flaps, set to the right
/// where the third value says so. Together at most 28 flaps.
fn flaps(
    ui: &mut Ui,
    c: &Palette,
    hog: Option<(&Hogs, &str)>,
    columns: &[(&str, usize, bool, Color32)],
) {
    let line = band(ui, 25.0);
    let p = ui.painter();
    // Seen, but not in the way of the letters.
    let fold = Stroke::new(1.0, c.panel.lerp_to_gamma(c.bg, 0.5));
    let first = Rect::from_min_size(line.left_top() + vec2(0.0, 1.0), vec2(HOG - 1.0, 22.0));
    p.rect_filled(first, 1, c.panel);
    if let Some((hogs, tool)) = hog {
        hogs.draw(p, first.left_center() + vec2(1.0, 0.0), 16.0, tool);
    }
    let mut x = line.left() + HOG;
    for &(words, wide, to_right, color) in columns {
        let mut letters: Vec<char> = words.to_uppercase().chars().take(wide).collect();
        let gap = wide - letters.len();
        let at = if to_right { 0 } else { letters.len() };
        letters.splice(at..at, std::iter::repeat_n(' ', gap));
        for letter in letters {
            let flap = Rect::from_min_size(pos2(x, line.top() + 1.0), vec2(FLAP - 1.0, 22.0));
            p.rect_filled(flap, 1, c.panel);
            // Where the flap folds.
            p.hline(flap.x_range(), flap.center().y, fold);
            if letter != ' ' {
                p.text(
                    flap.center(),
                    Align2::CENTER_CENTER,
                    letter,
                    bold(14.0),
                    color,
                );
            }
            x += FLAP;
        }
    }
}

// ---- Classic: everything in its place, on cards.

/// Room for `height` of rows on a card as wide as the page.
fn card(ui: &mut Ui, c: &Palette, height: f32) -> Rect {
    let rect = band(ui, height + 20.0);
    ui.painter().rect_filled(rect, 10, c.panel);
    ui.add_space(10.0);
    rect.shrink2(vec2(12.0, 10.0))
}

fn classic(ui: &mut Ui, c: &Palette, view: &View, nav: &mut Nav) {
    top(ui, c, nav);
    body(ui, SIDE, |ui| {
        let line = band(ui, 44.0);
        let total = group_digits(&tokens(&view.total).to_string());
        let size = if total.len() > 13 { 28.0 } else { 34.0 };
        left(ui.painter(), line.left_center(), &total, bold(size), c.ink);
        let line = band(ui, 20.0);
        let words = format!("tokens, about {} at list prices", view.cost(&view.total));
        let (p, at) = (ui.painter(), line.left_center());
        fit(p, at, line.width(), &words, text(14.0), c.soft);
        ui.add_space(12.0);
        reading(ui, c, view, 14.0);
        if let Some(alert) = &view.alert {
            let line = card(ui, c, 38.0);
            let edge = line.expand2(vec2(12.0, 10.0));
            let line_ = Stroke::new(1.5, c.hot);
            let p = ui.painter();
            p.rect_stroke(edge, 10, line_, StrokeKind::Inside);
            let at = line.left_top() + vec2(0.0, 9.0);
            fit(p, at, line.width(), &alert.title, bold(14.5), c.hot_ink);
            let at = at + vec2(0.0, 20.0);
            fit(p, at, line.width(), &alert.text, text(13.5), c.ink);
        }
        if !view.limits.is_empty() {
            const HIGH: f32 = 46.0;
            let all = card(ui, c, view.limits.len() as f32 * HIGH - 8.0);
            let p = ui.painter();
            for (i, limit) in view.limits.iter().enumerate() {
                let line = Rect::from_min_size(
                    all.min + vec2(0.0, i as f32 * HIGH),
                    vec2(all.width(), HIGH - 8.0),
                );
                let (fill, color) = if limit.hot {
                    (c.hot, c.hot_ink)
                } else {
                    (c.main, c.ink)
                };
                let (upper, lower) = (line.top() + 9.0, line.top() + 28.0);
                let end = pos2(line.right(), upper);
                let used = right(p, end, &percent(limit.used), bold(14.5), color);
                let start = pos2(line.left(), upper);
                let at = (nav.hogs).draw(p, start, 18.0, limit.tool);
                let name = format!("{}, {}", limit.tool, limit.window);
                let width = used.left() - at.x - 8.0;
                fit(p, at, width, &name, text(14.5), c.ink);
                let color = if limit.hot { c.hot_ink } else { c.soft };
                let end = pos2(line.right(), lower);
                let when = right(p, end, &limit.end, text(12.5), color);
                let track = Rect::from_min_max(
                    pos2(line.left(), lower - 3.0),
                    pos2(when.left() - 10.0, lower + 3.0),
                );
                bar(p, track, limit.used, 3, c.track, fill);
            }
        }
        as_of(ui, c, view, 13.0);
        groups(ui, c, view, nav, c.unit);
        ui.add_space(4.0);
        let (rows, rest) = view.shown(9, nav);
        if rows.is_empty() {
            wrapped(ui, view.nothing(nav), text(14.0), c.soft);
        } else {
            const HIGH: f32 = 33.0;
            let all = card(ui, c, rows.len() as f32 * HIGH - 5.0);
            let most = tokens(&rows[0].usage) as f32;
            for (i, row) in rows.iter().enumerate() {
                let line = Rect::from_min_size(
                    all.min + vec2(0.0, i as f32 * HIGH),
                    vec2(all.width(), 20.0),
                );
                let p = ui.painter();
                let cost = view.cost(&row.usage);
                let used = right(p, line.right_center(), &cost, bold(14.0), c.ink);
                let x = (line.right() - 80.0).min(used.left() - 10.0);
                let used = right(p, pos2(x, line.center().y), &count(row), text(13.5), c.soft);
                let at = of_row(ui, nav, line, 18.0, row);
                let width = used.left() - at.x - 8.0;
                fit(p, at, width, &row.name, text(14.5), c.ink);
                let track = Rect::from_min_size(
                    line.left_bottom() + vec2(0.0, 3.0),
                    vec2(line.width(), 4.0),
                );
                let part = tokens(&row.usage) as f32 / most;
                bar(p, track, part, 2, c.track, c.main);
            }
        }
        more(ui, c, rest, nav, 14.0);
        let left_over = (view.budget).map(|(spent, most)| (most - spent).max(0.0));
        let facts: Vec<(&str, f64)> = [
            ("Left of your budget", left_over),
            ("Saved by the cache", view.cache_saved),
        ]
        .into_iter()
        .filter_map(|(name, dollars)| Some((name, dollars?)))
        .collect();
        if !facts.is_empty() {
            const GAP: f32 = 10.0;
            let line = band(ui, 58.0);
            let many = facts.len() as f32;
            let wide = (line.width() - GAP * (many - 1.0)) / many;
            let p = ui.painter();
            for (i, (name, dollars)) in facts.into_iter().enumerate() {
                let at = line.min + vec2(i as f32 * (wide + GAP), 0.0);
                let fact = Rect::from_min_size(at, vec2(wide, line.height()));
                p.rect_filled(fact, 10, c.panel);
                let at = fact.min + vec2(12.0, 18.0);
                let room = wide - 20.0;
                fit(p, at, room, name, text(12.5), c.soft);
                let at = at + vec2(0.0, 21.0);
                fit(p, at, room, &view.money(dollars), bold(16.0), c.ink);
            }
            ui.add_space(10.0);
        }
        if let Some(words) = view.unpriced() {
            wrapped(ui, &words, text(13.0), c.soft);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tile_has_room_for_a_name() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(312.0, 364.0));
        for n in 1..=TILES.len() {
            let tiles = treemap(&by_rank(n), area);
            assert!(tiles.windows(2).all(|t| t[0].area() > t[1].area()));
            let small = |t: &Rect| t.width() < 80.0 || t.height() < 75.0;
            assert!(!tiles.iter().any(small), "{n}: {tiles:?}");
        }
    }

    #[test]
    fn tiles_fill_the_area_in_proportion() {
        let area = Rect::from_min_size(pos2(5.0, 7.0), vec2(320.0, 400.0));
        for parts in [
            &[1.0][..],
            &[0.97, 0.03],
            &[0.48, 0.28, 0.15, 0.06, 0.02, 0.01],
        ] {
            let tiles = treemap(parts, area);
            assert_eq!(tiles.len(), parts.len());
            for (tile, part) in tiles.iter().zip(parts) {
                assert!((tile.area() / area.area() - part).abs() < 0.001);
                assert!(area.expand(0.1).contains_rect(*tile));
            }
        }
    }

    #[test]
    fn words_keep_clear_of_the_mark() {
        for used in 0..=70 {
            for time in 0..=100 {
                let (end, mark) = (308.0 * used as f32 / 100.0, 308.0 * time as f32 / 100.0);
                let (x, inside) = beside_mark(0.0, end, mark, 32.0);
                assert!(mark < x - 1.0 || mark > x + 33.0, "{used} {time}");
                assert!(if inside { x + 32.0 < end } else { x > end });
                assert!(x + 32.0 < 308.0);
            }
        }
    }
}
