//! The "More" page, the picture of the week and the mini window. They look alike
//! in every skin, apart from its colours and fonts.

use egui::{self, Color32, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use jiff::Timestamp;
use tokhog_core::{Limit, Project, Session};

use crate::badge::Badge;
use crate::hogs::{Hogs, Living, Mood};
use crate::look::{Palette, band, bar, bold, clicked, fit, left, right, text};
use crate::settings::Settings;
use crate::view::{
    HIDDEN, Nav, bare_model, is_private, model, money, most_used, short, tokens, unpriced,
};
use crate::worker::{Extras, News, Week};

pub const MINI: [f32; 2] = [310.0, 74.0];

/// What the person did on the page.
#[derive(Default)]
pub struct Done {
    pub settings_changed: bool,
    pub model_changed: bool,
    pub week: bool,
    /// Save this badge, or else copy the line that shows it.
    pub badge: Option<(Badge, bool)>,
}

pub fn page(
    ui: &mut Ui,
    c: &Palette,
    hogs: &Hogs,
    news: &News,
    settings: &mut Settings,
    search: &mut String,
    badge_of: &mut Option<Project>,
) -> Done {
    let mut done = Done::default();
    running(ui, c, hogs, &news.sessions, settings.decimals);
    room(ui, c, hogs, &news.limits);
    worth(ui, c, news, settings, &mut done);
    what_if(ui, c, news.extras.as_ref(), settings, search, &mut done);
    heading(ui, c, "Your week");
    words(
        ui,
        c,
        "A small picture to keep or share, without project names.",
    );
    done.week = ui.button("Show my week").clicked();
    done.badge = badge(ui, c, hogs, news, badge_of);
    ui.add_space(10.0);
    done
}

pub fn heading(ui: &mut Ui, c: &Palette, name: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(name).font(bold(c.unit + 1.5)).color(c.ink));
    ui.add_space(2.0);
}

pub fn words(ui: &mut Ui, c: &Palette, s: &str) {
    ui.label(RichText::new(s).font(text(c.unit - 1.0)).color(c.soft));
}

/// The hog of a tool, a name, and a number at the right end.
fn line(ui: &mut Ui, c: &Palette, hogs: &Hogs, tool: &str, name: &str, value: &str) {
    let rect = band(ui, 22.0);
    let p = ui.painter();
    let used = right(p, rect.right_center(), value, bold(c.unit), c.ink);
    let at = hogs.draw(p, rect.left_center(), 16.0, tool);
    let width = used.left() - at.x - 8.0;
    fit(p, at, width, name, text(c.unit), c.ink);
}

fn running(ui: &mut Ui, c: &Palette, hogs: &Hogs, sessions: &[Session], decimals: usize) {
    const MOST: usize = 4;
    heading(ui, c, "Running now");
    if sessions.is_empty() {
        return words(ui, c, "Nothing was used in the last 10 minutes.");
    }
    let now = Timestamp::now().as_millisecond();
    for s in sessions.iter().take(MOST) {
        let name = match s.project.name.as_str() {
            "" => s.tool.title().to_owned(),
            _ if is_private() => s.tool.title().to_owned(),
            project => format!("{}, {project}", s.tool.title()),
        };
        let price = |usd: Option<f64>| usd.map(|usd| money(usd, decimals.min(2)));
        let recent = price(s.last_ten_minutes.cost_usd);
        line(
            ui,
            c,
            hogs,
            s.tool.title(),
            &name,
            &recent.unwrap_or_else(|| short(tokens(&s.last_ten_minutes))),
        );
        let total = price(s.total.cost_usd).unwrap_or_else(|| short(tokens(&s.total)));
        let ago = match (now - s.last) / 60_000 {
            ..=0 => "just now".to_owned(),
            n => format!("{n} min ago"),
        };
        words(
            ui,
            c,
            &format!("{}, {ago}, {total} in all", model(&s.model)),
        );
    }
    let rest = sessions.len().saturating_sub(MOST);
    if rest > 0 {
        words(ui, c, &format!("And {rest} more."));
    }
    words(ui, c, "Amounts are for the last 10 minutes.");
}

/// For each tool, the part left of its tightest limit, the most first.
fn rooms(limits: &[Limit]) -> Vec<(&'static str, f32)> {
    let mut list: Vec<(&'static str, f32)> = vec![];
    for l in limits {
        let left = (1.0 - l.used_percent as f32 / 100.0).clamp(0.0, 1.0);
        match list.iter_mut().find(|(tool, _)| *tool == l.tool.title()) {
            Some((_, least)) => *least = least.min(left),
            None => list.push((l.tool.title(), left)),
        }
    }
    list.sort_by(|a, b| b.1.total_cmp(&a.1));
    list
}

fn room(ui: &mut Ui, c: &Palette, hogs: &Hogs, limits: &[Limit]) {
    heading(ui, c, "Most room left");
    let list = rooms(limits);
    if list.is_empty() {
        return words(
            ui,
            c,
            "Turn on a plan limit in Settings to compare your tools.",
        );
    }
    for (tool, left) in list {
        let estimated = limits
            .iter()
            .any(|l| l.tool.title() == tool && l.is_estimate());
        let about = if estimated { "about " } else { "" };
        line(
            ui,
            c,
            hogs,
            tool,
            tool,
            &format!("{about}{:.0}% left", (left * 100.0).floor()),
        );
        let rect = band(ui, 5.0);
        let color = if left < 0.1 { c.hot } else { c.main };
        bar(ui.painter(), rect, left, 1, c.track, color);
    }
}

fn times(worth: f64, paid: f64) -> String {
    let times = worth / paid;
    if times >= 1.95 {
        format!("{times:.0} times what you pay")
    } else if times >= 1.05 {
        format!("{times:.1} times what you pay")
    } else if times >= 0.95 {
        "about what you pay".into()
    } else {
        format!("{:.0}% of what you pay", times * 100.0)
    }
}

fn worth(ui: &mut Ui, c: &Palette, news: &News, settings: &mut Settings, done: &mut Done) {
    heading(ui, c, "Were my plans worth it?");
    ui.horizontal(|ui| {
        ui.label("All my plans cost");
        if is_private() {
            ui.label(format!("{HIDDEN} a month"));
            return;
        }
        let mut dollars = settings.pays.unwrap_or(0.0);
        let field = egui::DragValue::new(&mut dollars)
            .range(0.0..=1e5)
            .speed(0.5)
            .fixed_decimals(2)
            .prefix("$");
        if ui.add(field).changed() {
            settings.pays = (dollars > 0.0).then_some(dollars);
            done.settings_changed = true;
        }
        ui.label("a month");
    });
    let month = &news.snapshot.month.total;
    let Some(used) = month.cost_usd else {
        let much = short(tokens(month));
        return words(
            ui,
            c,
            &format!("The {much} tokens you used this month have no known price."),
        );
    };
    let used_words = money(used, settings.decimals.min(2));
    words(
        ui,
        c,
        &match settings.pays {
            Some(paid) => format!(
                "This month so far you used {used_words} at API prices. That is {}.",
                times(used, paid)
            ),
            None => format!("This month so far you used {used_words} at API prices."),
        },
    );
    if let Some(note) = unpriced(month.unpriced_tokens) {
        words(ui, c, &format!("{note} and are left out."));
    }
}

fn what_if(
    ui: &mut Ui,
    c: &Palette,
    extras: Option<&Extras>,
    settings: &mut Settings,
    search: &mut String,
    done: &mut Done,
) {
    heading(ui, c, "What if I had used another model?");
    let Some(extras) = extras else {
        return words(ui, c, "Adding up...");
    };
    let before = settings.what_if.clone();
    egui::ComboBox::from_id_salt("what if")
        .width(ui.available_width() - 8.0)
        .selected_text(before.as_deref().unwrap_or("Choose a model"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(search).hint_text("Find a model"));
            let find = search.trim().to_lowercase();
            for model in extras.models.iter().filter(|m| m.contains(&find)).take(60) {
                let on = settings.what_if.as_deref() == Some(*model);
                if ui.selectable_label(on, *model).clicked() {
                    settings.what_if = Some((*model).to_owned());
                    ui.close();
                }
            }
        });
    if settings.what_if != before {
        done.model_changed = true;
        done.settings_changed = true;
        return;
    }
    let Some((model, sum)) = &extras.what_if else {
        return;
    };
    let digits = settings.decimals.min(2);
    words(
        ui,
        c,
        &format!(
            "This month on {model}: {} instead of {}, for the same number of tokens. \
             Another model may need more or fewer.",
            money(sum.other_usd, digits),
            money(sum.actual_usd, digits)
        ),
    );
    if sum.left_out_tokens > 0 {
        let left_out = short(sum.left_out_tokens);
        words(
            ui,
            c,
            &format!("{left_out} tokens without a known price are left out."),
        );
    }
}

/// A badge for the README of one project, or of all together.
fn badge(
    ui: &mut Ui,
    c: &Palette,
    hogs: &Hogs,
    news: &News,
    of: &mut Option<Project>,
) -> Option<(Badge, bool)> {
    const MOST: usize = 40;
    heading(ui, c, "Badge for your README");
    let all = &news.snapshot.all;
    let mut list: Vec<_> = (all.by_project.iter())
        .filter(|(p, u)| !p.name.is_empty() && tokens(u) > 0)
        .collect();
    list.sort_by_key(|(_, u)| std::cmp::Reverse(tokens(u)));
    let name = |i: usize| match list[i].0.name.as_str() {
        _ if is_private() => format!("Project {}", i + 1),
        name => name.to_owned(),
    };
    let chosen = of
        .as_ref()
        .and_then(|p| list.iter().position(|(q, _)| q == p));
    egui::ComboBox::from_id_salt("badge")
        .width(ui.available_width() - 8.0)
        .selected_text(chosen.map_or("All my projects".to_owned(), name))
        .show_ui(ui, |ui| {
            ui.selectable_value(of, None, "All my projects");
            for (i, (project, _)) in list.iter().enumerate().take(MOST) {
                ui.selectable_value(of, Some(project.clone()), name(i));
            }
        });
    let used = chosen.map_or(&all.total, |i| &list[i].1);
    let badge = Badge::new(tokens(used));
    let rect = band(ui, 32.0);
    badge.draw(ui.painter(), rect.min + vec2(0.0, 1.0), &hogs.living);
    ui.horizontal(|ui| {
        let save = ui.button("Save badge").clicked();
        let copy = ui.button("Copy README line").clicked();
        (save || copy).then_some((badge, save))
    })
    .inner
}

/// The size of the picture of the week.
pub const WEEK: Vec2 = Vec2::new(312.0, 344.0);

/// The large words, the small ones below, and what the sum leaves out.
pub fn week_words(week: &Week) -> (String, String, Option<String>) {
    let much = format!("{} tokens", short(week.tokens));
    if week.tokens > 0 && week.unpriced_tokens >= week.tokens {
        return (much, "have no known price".into(), None);
    }
    (
        money(week.cost, 2),
        format!("{much}, at API prices"),
        unpriced(week.unpriced_tokens),
    )
}

/// The picture of the week, as wide as there is room.
pub fn week(ui: &mut Ui, c: &Palette, week: &Week, living: &Living) {
    let rect = band(ui, WEEK.y);
    let p = ui.painter();
    p.rect_filled(rect, 0, c.panel);
    let inside = rect.shrink(18.0);
    let (x, mut y) = (inside.left(), inside.top() + 8.0);
    left(p, pos2(x, y), "My week with AI", bold(19.0), c.ink);
    y += 24.0;
    left(p, pos2(x, y), &week.dates, text(14.0), c.soft);
    let corner = pos2(inside.right() - 20.0, inside.top() + 18.0);
    living.head(p, corner, 42.0, Mood::Awake, 1.0);
    y += 42.0;
    let (large, small, note) = week_words(week);
    fit(p, pos2(x, y), inside.width(), &large, bold(38.0), c.ink);
    y += 32.0;
    left(p, pos2(x, y), &small, text(14.0), c.soft);
    if let Some(note) = note {
        y += 16.0;
        left(p, pos2(x, y), &note, text(12.0), c.soft);
        y -= 6.0;
    }

    let most = week.days.iter().map(|d| d.1).fold(0.0, f64::max);
    let (top, bottom) = (y + 20.0, y + 100.0);
    let step = inside.width() / week.days.len().max(1) as f32;
    for (i, (name, cost)) in week.days.iter().enumerate() {
        let part = if most > 0.0 {
            (cost / most) as f32
        } else {
            0.0
        };
        let left_side = x + step * i as f32;
        let height = ((bottom - top) * part).max(2.0);
        let column = Rect::from_min_max(
            pos2(left_side, bottom - height),
            pos2(left_side + step - 6.0, bottom),
        );
        let color = if part >= 1.0 { c.hot } else { c.main };
        p.rect_filled(column, 2, color);
        let at = pos2(column.center().x, bottom + 11.0);
        p.text(at, egui::Align2::CENTER_CENTER, name, text(12.5), c.soft);
    }
    y = bottom + 38.0;
    // Without the seller's name in front.
    let model = bare_model(&week.model).to_owned();
    for (what, name) in [("Most used tool", &week.tool), ("Most used model", &model)] {
        let label = left(p, pos2(x, y), what, text(14.0), c.soft);
        let room = inside.right() - label.right() - 12.0;
        let galley = p.layout_no_wrap(name.clone(), bold(14.0), c.ink);
        if galley.size().x <= room {
            right(p, pos2(inside.right(), y), name, bold(14.0), c.ink);
        } else {
            fit(
                p,
                pos2(label.right() + 12.0, y),
                room,
                name,
                bold(14.0),
                c.ink,
            );
        }
        y += 22.0;
    }
    left(p, pos2(x, y + 8.0), "Counted by Tokhog", text(12.5), c.soft);
}

/// Today's cost and the tightest limit. `true` when it was clicked.
/// `back` is what the skin writes on.
pub fn mini(
    ui: &mut Ui,
    (c, back): (&Palette, Color32),
    news: Option<&News>,
    nav: &Nav,
    decimals: usize,
) -> bool {
    let all = ui.max_rect();
    let p = ui.painter();
    p.rect_filled(all, 0, back);
    let inside = all.shrink2(vec2(12.0, 8.0));
    let y = inside.top() + 14.0;
    let today = news.map(|n| &n.snapshot.today.total);
    let cost = today.map_or("...".into(), |t| match t.cost_usd {
        Some(usd) => money(usd, decimals.min(2)),
        None => format!("{} tokens", short(tokens(t))),
    });
    let corner = Rect::from_center_size(pos2(inside.left() + 11.0, y), vec2(22.0, 22.0));
    let wide = 0.6 + 0.32 * nav.life.wide();
    (nav.hogs.living).head(p, corner.center(), 24.0, nav.life.mood, wide);
    let spent = left(p, pos2(corner.right() + 7.0, y), &cost, bold(23.0), c.ink);
    let at = pos2(spent.right() + 7.0, y + 2.0);
    left(p, at, "today", text(14.0), c.soft);
    if let Some((limit, estimated)) = news.and_then(|n| most_used(&n.limits)) {
        let y = y + 25.0;
        let about = if estimated { "about " } else { "" };
        let used = format!("{about}{:.0}%", limit.used * 100.0);
        let used = right(p, pos2(inside.right(), y), &used, bold(13.5), c.ink);
        let name = format!("{}, {}", limit.tool, limit.window);
        let at = (nav.hogs).draw(p, pos2(inside.left(), y), 16.0, limit.tool);
        let room = used.left() - at.x - 8.0;
        fit(p, at, room, &name, text(13.0), c.soft);
        let low = pos2(inside.left(), inside.bottom() - 5.0);
        let rail = Rect::from_min_max(low, inside.max);
        let color = if limit.hot { c.hot } else { c.main };
        bar(p, rail, limit.used, 1, c.track, color);
    }
    let moved = ui.interact(
        all,
        ui.scope_id().with("move mini"),
        Sense::click_and_drag(),
    );
    if moved.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    moved.on_hover_text("Click for the whole window").clicked()
}

/// A short bar beside the cross, which makes the window small.
pub fn shrink(ui: &Ui, center: egui::Pos2, color: Color32) -> bool {
    let bar = Rect::from_center_size(center + vec2(0.0, 4.0), vec2(9.0, 1.8));
    ui.painter().rect_filled(bar, 0, color);
    let rect = Rect::from_center_size(center, vec2(22.0, 24.0));
    clicked(ui, rect, "Mini window", color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_what_was_used_with_what_was_paid() {
        assert_eq!(times(412.0, 40.0), "10 times what you pay");
        assert_eq!(times(60.0, 40.0), "1.5 times what you pay");
        assert_eq!(times(40.0, 40.0), "about what you pay");
        assert_eq!(times(10.0, 40.0), "25% of what you pay");
    }
}
