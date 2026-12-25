//! Colours, fonts and the small parts that skins share.

use std::sync::Arc;

use egui::{
    self, Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Painter,
    Pos2, Rect, Role, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, WidgetInfo, pos2, vec2,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Skin {
    Headline,
    Receipt,
    Tiles,
    Board,
    Classic,
}

impl Skin {
    pub const ALL: [Skin; 5] = [
        Skin::Headline,
        Skin::Receipt,
        Skin::Tiles,
        Skin::Board,
        Skin::Classic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Skin::Headline => "Headline",
            Skin::Receipt => "Receipt",
            Skin::Tiles => "Tiles",
            Skin::Board => "Board",
            Skin::Classic => "Classic",
        }
    }

    pub fn palette(self, dark: bool) -> Palette {
        // Background, panel, ink, soft, track, main, on main, hot, on hot.
        let [bg, panel, ink, soft, track, main, on_main, hot, on_hot] = match (self, dark) {
            (Skin::Headline, true) => [
                0x0C3641, 0x082A33, 0xF4EEDD, 0x9DBCC0, 0x17505C, 0x3E9C8C, 0x04211F, 0xE9663F,
                0x26100A,
            ],
            (Skin::Headline, false) => [
                0xDDEBE8, 0xF3F8F6, 0x0C3641, 0x486A70, 0xBDD5D1, 0x5DB8A7, 0x04211F, 0xF0764F,
                0x26100A,
            ],
            (Skin::Receipt, true) => [
                0x0F1214, 0x24292C, 0xE9ECE8, 0x9BA6AA, 0x59656A, 0x8FA6FF, 0x0F1214, 0xFF8A70,
                0x0F1214,
            ],
            (Skin::Receipt, false) => [
                0x8FA3A8, 0xFAFBF9, 0x1B2124, 0x5C676C, 0xA9B4B8, 0x2B46C8, 0xFFFFFF, 0xC2321F,
                0xFFFFFF,
            ],
            (Skin::Tiles, true) => [
                0x16161D, 0x24242E, 0xF4F4F8, 0xA9A9B8, 0x3A3A48, 0xF4F4F8, 0x16161D, 0xF4F4F8,
                0x16161D,
            ],
            (Skin::Tiles, false) => [
                0xFFFFFF, 0xF0F0F4, 0x16161D, 0x55555F, 0xDCDCE4, 0x16161D, 0xFFFFFF, 0x16161D,
                0xFFFFFF,
            ],
            (Skin::Board, true) => [
                0x121314, 0x26282B, 0xF7F4EA, 0xA3A7AB, 0x3B3E42, 0xFFC93C, 0x121314, 0xFF7A5C,
                0x121314,
            ],
            (Skin::Board, false) => [
                0xFFCF1F, 0xFFF8DC, 0x17181A, 0x4F4300, 0xDDAE00, 0x17181A, 0xFFF8DC, 0xB3200A,
                0xFFF8DC,
            ],
            (Skin::Classic, true) => [
                0x17191D, 0x23262C, 0xF5F6F8, 0xA3A9B4, 0x363B44, 0x6BA4EA, 0x10141A, 0xF07F66,
                0x17191D,
            ],
            (Skin::Classic, false) => [
                0xEEF0F4, 0xFFFFFF, 0x1A1D23, 0x5A616D, 0xDFE3EA, 0x2A66B8, 0xFFFFFF, 0xBF3A24,
                0xFFFFFF,
            ],
        }
        .map(rgb);
        // Paper on a desk is the one skin whose text is not on `bg`.
        let under = if self == Skin::Receipt {
            [panel, panel]
        } else {
            [bg, panel]
        };
        Palette {
            unit: self.unit(),
            main_ink: readable(main, under, ink),
            hot_ink: readable(hot, under, ink),
            bg,
            panel,
            ink,
            soft,
            track,
            main,
            on_main,
            hot,
            on_hot,
        }
    }

    /// The size of its usual text. The letters of some fonts are narrow or wide.
    fn unit(self) -> f32 {
        match self {
            Skin::Headline => 17.0,
            Skin::Tiles => 14.0,
            Skin::Classic => 14.5,
            Skin::Receipt | Skin::Board => 13.0,
        }
    }

    /// Only the fonts of the skin in use take memory in the drawing engine.
    pub fn fonts(self) -> FontDefinitions {
        let mut fonts = FontDefinitions::default();
        let own: [&'static [u8]; 2] = match self {
            Skin::Headline => [
                include_bytes!("../fonts/BarlowCondensed-Medium.ttf"),
                include_bytes!("../fonts/BarlowCondensed-SemiBold.ttf"),
            ],
            Skin::Receipt | Skin::Board => [
                include_bytes!("../fonts/IBMPlexMono-Regular.ttf"),
                include_bytes!("../fonts/IBMPlexMono-SemiBold.ttf"),
            ],
            Skin::Tiles => [
                include_bytes!("../fonts/Krub-Medium.ttf"),
                include_bytes!("../fonts/Krub-Bold.ttf"),
            ],
            Skin::Classic => [
                include_bytes!("../fonts/IBMPlexSans-Regular.ttf"),
                include_bytes!("../fonts/IBMPlexSans-SemiBold.ttf"),
            ],
        };
        let usual = fonts.families[&FontFamily::Proportional].clone();
        for (i, name) in [TEXT, BOLD].into_iter().enumerate() {
            // The usual fonts step in for letters that the skin's own lacks.
            let mut family = usual.clone();
            let data = Arc::new(FontData::from_static(own[i]));
            fonts.font_data.insert(name.into(), data);
            family.insert(0, name.into());
            fonts.families.insert(FontFamily::Name(name.into()), family);
        }
        fonts
    }
}

const TEXT: &str = "text";
const BOLD: &str = "bold";

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub ink: Color32,
    pub soft: Color32,
    pub track: Color32,
    pub main: Color32,
    pub on_main: Color32,
    pub hot: Color32,
    pub on_hot: Color32,
    /// Like `main` and `hot`, but dark or light enough for words.
    pub main_ink: Color32,
    pub hot_ink: Color32,
    /// The size of usual text.
    pub unit: f32,
}

/// How well one colour stands out on another, from 1 to 21, as the web's rules for
/// readable text count it.
fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let [r, g, b, _] = egui::Rgba::from(c).to_array();
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// `color`, moved towards `ink` until it can be read on both backgrounds.
fn readable(color: Color32, under: [Color32; 2], ink: Color32) -> Color32 {
    (0..=10)
        .map(|i| color.lerp_to_gamma(ink, i as f32 / 10.0))
        .find(|&c| under.iter().all(|&u| contrast(c, u) >= 4.5))
        .unwrap_or(ink)
}

pub fn rgb(n: u32) -> Color32 {
    Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

pub fn text(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(TEXT.into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

/// Takes the next `height` points of the window's width.
pub fn picture(p: &Painter, texture: &TextureHandle, rect: Rect) {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    p.image(texture.id(), rect, whole, Color32::WHITE);
}

pub fn band(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

pub fn left(p: &Painter, at: Pos2, s: &str, font: FontId, color: Color32) -> Rect {
    p.text(at, Align2::LEFT_CENTER, s, font, color)
}

pub fn right(p: &Painter, at: Pos2, s: &str, font: FontId, color: Color32) -> Rect {
    p.text(at, Align2::RIGHT_CENTER, s, font, color)
}

/// Like `left`, but ends with dots where there is no room.
pub fn fit(p: &Painter, at: Pos2, width: f32, s: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(s.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let galley = p.layout_job(job);
    p.galley(at - vec2(0.0, galley.size().y / 2.0), galley, color);
}

/// Text in several lines; returns its height.
pub fn wrapped(ui: &mut Ui, s: &str, font: FontId, color: Color32) {
    ui.add(egui::Label::new(egui::RichText::new(s).font(font).color(color)).selectable(false));
}

/// Words that can be clicked, starting at `at` or, with `end`, ending there.
pub fn link(ui: &Ui, at: Pos2, end: bool, s: &str, font: FontId, color: Color32) -> (bool, Rect) {
    let align = if end {
        Align2::RIGHT_CENTER
    } else {
        Align2::LEFT_CENTER
    };
    let galley = ui.painter().layout_no_wrap(s.to_owned(), font, color);
    let rect = align.anchor_size(at, galley.size());
    ui.painter().galley(rect.min, galley, color);
    (clicked(ui, rect.expand2(vec2(5.0, 4.0)), s, color), rect)
}

/// Makes `rect` a button called `name`.
pub fn clicked(ui: &Ui, rect: Rect, name: &str, color: Color32) -> bool {
    let response = ui
        .interact(rect, ui.scope_id().with(name), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if response.has_focus() {
        let line = Stroke::new(1.5, color);
        ui.painter().rect_stroke(rect, 3, line, StrokeKind::Inside);
    }
    response.clicked()
}

/// A cross drawn by hand, since not every font has one.
pub fn cross(ui: &Ui, center: Pos2, color: Color32) -> bool {
    let line = Stroke::new(1.6, color);
    for (a, b) in [((-4.0, -4.0), (4.0, 4.0)), ((-4.0, 4.0), (4.0, -4.0))] {
        ui.painter()
            .line_segment([center + a.into(), center + b.into()], line);
    }
    let rect = Rect::from_center_size(center, vec2(24.0, 24.0));
    clicked(ui, rect, "Close", color)
}

/// An eye that hides money and names, with a line through it while they are hidden.
pub fn eye(ui: &Ui, center: Pos2, color: Color32) -> bool {
    let line = Stroke::new(1.5, color);
    let hidden = crate::view::is_private();
    let lid = |way: f32| {
        let point = |i: i32| {
            let x = i as f32 / 4.0;
            center + vec2(x * 7.5, way * 4.6 * (1.0 - x * x))
        };
        Shape::line((-4..=4).map(point).collect(), line)
    };
    let p = ui.painter();
    p.extend([lid(-1.0), lid(1.0)]);
    p.circle_filled(center, 2.0, color);
    if hidden {
        p.line_segment([center + vec2(-6.0, 6.0), center + vec2(6.0, -6.0)], line);
    }
    let rect = Rect::from_center_size(center, vec2(24.0, 24.0));
    let words = if hidden {
        "Show money and project names"
    } else {
        "Hide money and project names"
    };
    ui.interact(rect, ui.scope_id().with("eye"), Sense::hover())
        .on_hover_text(words);
    clicked(ui, rect, words, color)
}

/// `part` of `rect` filled, the rest as a track.
pub fn bar(p: &Painter, rect: Rect, part: f32, radius: u8, track: Color32, fill: Color32) {
    p.rect_filled(rect, radius, track);
    let mut filled = rect;
    filled.set_width(rect.width() * part.clamp(0.0, 1.0));
    p.rect_filled(filled, radius, fill);
}

/// A dashed line across the window.
pub fn dashes(ui: &mut Ui, color: Color32) {
    let rect = band(ui, 14.0);
    let line = Stroke::new(1.0, color);
    let ends = [rect.left_center(), rect.right_center()];
    ui.painter()
        .extend(Shape::dashed_line(&ends, line, 4.0, 3.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_words_can_be_read() {
        for skin in Skin::ALL {
            for dark in [false, true] {
                let c = skin.palette(dark);
                let under = if skin == Skin::Receipt { c.panel } else { c.bg };
                for (what, color) in [
                    ("ink", c.ink),
                    ("soft", c.soft),
                    ("main", c.main_ink),
                    ("hot", c.hot_ink),
                ] {
                    let much = contrast(color, under);
                    assert!(much >= 4.5, "{skin:?} {dark} {what} {much}");
                }
                for (on, under) in [(c.on_main, c.main), (c.on_hot, c.hot), (c.ink, c.track)] {
                    let much = contrast(on, under);
                    assert!(much >= 4.5, "{skin:?} {dark} {much}");
                }
            }
        }
    }
}
