//! A small picture for a project's README, such as "built with 2.0B tokens".

use egui::{Align2, Color32, Painter, Pos2, Rect, pos2, vec2};

use crate::hogs::Living;
use crate::look::{bold, rgb, text};

const HIGH: f32 = 20.0;
/// Where the words begin, after the logo.
const FROM: f32 = 26.0;
const LABEL: &str = "built with";
const PLUM: u32 = 0x4A0A33;
const PINK: u32 = 0xFF8A8F;

pub struct Badge {
    /// Such as "2.0B tokens".
    value: String,
}

impl Badge {
    pub fn new(tokens: u64) -> Self {
        Self {
            value: format!("{} tokens", crate::view::short(tokens)),
        }
    }

    /// Where the second half begins, and where it ends.
    fn widths(&self) -> (f32, f32) {
        let middle = FROM + width(LABEL) + 6.0;
        (middle, middle + width(&self.value) + 14.0)
    }

    /// The file. It asks nothing from anywhere, so it also shows where pictures may
    /// not load others.
    pub fn svg(&self) -> String {
        let (middle, end) = self.widths();
        let value = &self.value;
        let (label_x, value_x) = (FROM + width(LABEL) / 2.0, (middle + end) / 2.0);
        let (label_wide, value_wide) = (width(LABEL), width(value));
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{end:.0}" height="20" viewBox="0 0 {end:.0} 20" role="img" aria-label="{LABEL} {value}">
<title>{LABEL} {value}, counted by Tokhog</title>
<clipPath id="r"><rect width="{end:.0}" height="20" rx="4"/></clipPath>
<g clip-path="url(#r)"><path fill="#4A0A33" d="M0 0h{middle:.1}v20H0z"/><path fill="#FF8A8F" d="M{middle:.1} 0H{end:.0}v20H{middle:.1}z"/></g>
<path fill="#FF5E6B" d="M6 6.500 5.500 4.200Q7 2.600 9.500 4.400L14.500 4.400Q17 2.600 18.500 4.200L18 6.500Q20 8.600 20 11C20 14.600 16.500 17 12 17S4 14.600 4 11Q4 8.600 6 6.500z"/>
<ellipse cx="12" cy="11.200" rx="5.600" ry="4.300" fill="#4A0A33"/>
<path fill="#FF8A8F" d="M9.200 13.800v-2.200a1 1 0 0 1 2 0v2.200zM12.800 13.800V9.400a1 1 0 0 1 2 0v4.400z"/>
<g font-family="Verdana,DejaVu Sans,Geneva,sans-serif" font-size="11" text-anchor="middle"><text x="{label_x:.1}" y="14" fill="#FFF4E6" textLength="{label_wide:.1}">{LABEL}</text><text x="{value_x:.1}" y="14" fill="#4A0A33" font-weight="bold" textLength="{value_wide:.1}">{value}</text></g>
</svg>
"##
        )
    }

    /// The line that shows the file in a README beside it.
    pub fn markdown(&self) -> String {
        format!("![{LABEL} {}](tokhog-badge.svg)", self.value)
    }

    /// The same as the file, nearly, half as large again.
    pub fn draw(&self, p: &Painter, at: Pos2, living: &Living) {
        const SCALE: f32 = 1.5;
        let (middle, end) = self.widths();
        let whole = Rect::from_min_size(at, vec2(end, HIGH) * SCALE);
        let (mut one, mut two) = (whole, whole);
        one.max.x = at.x + middle * SCALE;
        two.min.x = one.max.x;
        p.rect_filled(whole, 6, rgb(PLUM));
        let round = egui::CornerRadius {
            nw: 0,
            sw: 0,
            ne: 6,
            se: 6,
        };
        p.rect_filled(two, round, rgb(PINK));
        living.logo(p, pos2(at.x + 12.0 * SCALE, whole.center().y), 20.0);
        let write = |x: f32, words: &str, font, color: Color32| {
            let at = pos2(at.x + x * SCALE, whole.center().y);
            p.text(at, Align2::CENTER_CENTER, words, font, color);
        };
        write(FROM + width(LABEL) / 2.0, LABEL, text(15.0), rgb(0xFFF4E6));
        write((middle + end) / 2.0, &self.value, bold(15.0), rgb(PLUM));
    }
}

/// About how wide words are in the font of the file. The file tells its reader this
/// width, so they fit in any font.
fn width(words: &str) -> f32 {
    let wide = |c| match c {
        'i' | 'l' | 'j' | '.' | ' ' => 3.8,
        't' | 'f' | 'r' => 4.8,
        'w' | 'm' | 'M' => 9.6,
        _ => 7.3,
    };
    words.chars().map(wide).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_badge_tells_only_the_tokens() {
        let badge = Badge::new(2_000_000_000);
        let svg = badge.svg();
        assert!(svg.contains(">2.0B tokens</text>"));
        // Nothing to load or run.
        for word in ["href", "url(h", "script", "@import"] {
            assert!(!svg.contains(word), "{word}");
        }
        assert_eq!(
            badge.markdown(),
            "![built with 2.0B tokens](tokhog-badge.svg)"
        );
    }
}
