//! The pictures: a small hog for each tool, and the living hog in its moods. The
//! large ones, for pictures to share, are only loaded while they are needed.

use egui::{
    Color32, ColorImage, Context, Painter, Pos2, Rect, TextureFilter, TextureHandle,
    TextureOptions, Vec2, pos2, vec2,
};

use crate::outfit::{PARTY_HAT, Place, THINGS, Worn};

/// All tools in one, made by `icons/hogs.py`.
const SHEET: &[u8] = include_bytes!("../icons/hogs.png");
const COLUMNS: usize = 6;
const ROWS: usize = 4;
/// Points of the picture for each hog, and how many of those are margin at one side.
const CELL: f32 = 48.0;
const EDGE: f32 = 4.0;

macro_rules! tools {
    ($(($title:literal, $name:literal),)*) => {
        /// Titles of the tools with their large pictures, in the order of the sheet.
        /// The last one stands for any other tool.
        const TOOLS: &[(&str, &[u8])] =
            &[$(($title, include_bytes!(concat!("../icons/tools/", $name, ".png"))),)*];
    };
}
tools![
    ("Claude Code", "claude-code"),
    ("Codex", "codex"),
    ("OpenCode", "opencode"),
    ("Gemini CLI", "gemini-cli"),
    ("Copilot CLI", "copilot"),
    ("Grok Build CLI", "grok-build"),
    ("Kimi", "kimi"),
    ("OpenClaw", "openclaw"),
    ("Hermes Agent", "hermes-agent"),
    ("Antigravity", "antigravity"),
    ("Command Code", "command-code"),
    ("MiMo Code", "mimo"),
    ("Muse Code", "muse-code"),
    ("ZCode", "zcode"),
    ("DeepSeek Harness", "deepseek-harness"),
    ("LM Studio", "lm-studio"),
    ("MiniMax Code", "minimax-code"),
    ("Mistral Vibe", "mistral-vibe"),
    ("Qwen Code", "qwen-code"),
    ("Cline", "cline"),
    ("Cursor", "cursor"),
    ("", "other"),
];

/// The living hog, made by `icons/living.py`.
const LIVING: &[u8] = include_bytes!("../icons/living.png");
const LIVING_PAGE: &[u8] = include_bytes!("../icons/living-page.png");
#[cfg_attr(not(windows), allow(dead_code))]
const PET: &[u8] = include_bytes!("../icons/pet.png");
const LIVING_LARGE: &[u8] = include_bytes!("../icons/living-large.png");
const PARTS: f32 = 7.0;
/// The small pictures of what it can wear.
const OUTFIT: &[u8] = include_bytes!("../icons/outfit.png");
/// The signs on the trophies, by their keys, made by the same.
const SIGNS_SHEET: &[u8] = include_bytes!("../icons/signs.png");
const SIGNS: [&str; 16] = [
    "million",
    "billion",
    "hundred-billion",
    "big-lunch",
    "night-owl",
    "early-bird",
    "round-the-clock",
    "on-a-roll",
    "unstoppable",
    "weekend-warrior",
    "touch-grass",
    "cache-king",
    "penny-saver",
    "full-pen",
    "whole-farm",
    "taster",
];

/// How the living hog feels. The order is that of its picture, where the body, a foot
/// and the sign of sleep come last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mood {
    #[default]
    Awake,
    Asleep,
    Worried,
    Party,
}

pub struct Hogs {
    tools: TextureHandle,
    pub living: Living,
}

impl Hogs {
    pub fn load(ctx: &Context) -> Self {
        Self {
            tools: texture(ctx, "hogs", SHEET),
            living: Living::new(
                ctx,
                LIVING,
                Things::Small(texture(ctx, "outfit", OUTFIT), ends()),
            ),
        }
    }

    /// Draws the hog of `tool` with the middle of its left side at `at`. Returns where
    /// words beside it start.
    pub fn draw(&self, p: &Painter, at: Pos2, size: f32, tool: &str) -> Pos2 {
        let rect = Rect::from_min_size(at - vec2(0.0, size / 2.0), vec2(size, size));
        p.image(self.tools.id(), rect, part(tool), Color32::WHITE);
        at + vec2(size + (size * 0.3).round(), 0.0)
    }
}

const BODY: usize = 4;
const FOOT: usize = 5;
const Z: usize = 6;

/// How the hog stands.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub mood: Mood,
    /// The body's width against its height.
    pub wide: f32,
    /// How far the head turns to a side and each foot is lifted, as parts of the height.
    pub look: f32,
    pub feet: [f32; 2],
    /// How many signs of sleep rise from it.
    pub zs: u8,
}

impl Pose {
    pub fn new(mood: Mood, wide: f32) -> Self {
        Self {
            mood,
            wide,
            look: 0.0,
            feet: [0.0; 2],
            zs: 0,
        }
    }
}

/// One picture of those that make up the hog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// A place in the picture of the living hog.
    Hog(usize),
    /// A place in `THINGS`.
    Thing(usize),
}

/// Where each picture goes, from the back to the front: its middle, seen from between
/// the feet, and its size.
pub fn parts(height: f32, pose: &Pose, worn: &[usize]) -> Vec<(Part, Vec2, Vec2)> {
    let body = height * 0.92;
    // The picture ends a little below the trotters.
    let middle = vec2(0.0, -body * 0.44);
    let whole = vec2(body * pose.wide, body);
    let mut list = vec![];
    let wear = |list: &mut Vec<_>, place, middle, size| {
        let here = worn.iter().filter(|&&i| THINGS[i].place == place);
        list.extend(here.map(|&i| (Part::Thing(i), middle, size)));
    };
    wear(&mut list, Place::Behind, middle, whole);
    for (side, up) in [-1.0, 1.0].into_iter().zip(pose.feet) {
        let at = middle + vec2(side * whole.x * 0.159, -up * height);
        list.push((Part::Hog(FOOT), at, vec2(body, body)));
    }
    list.push((Part::Hog(BODY), middle, whole));
    wear(&mut list, Place::Chin, middle, whole);
    let nod = if pose.mood == Mood::Asleep { 0.03 } else { 0.0 };
    let at = vec2(pose.look * height, -height * (0.60 - nod));
    // Cheeks grow too, but less than the belly.
    let head = vec2(height * 0.74 * (0.6 + pose.wide * 0.4), height * 0.74);
    list.extend(head_parts(at, head, pose.mood, worn));
    wear(&mut list, Place::Round, middle, whole);
    for i in 0..pose.zs {
        let i = f32::from(i);
        let size = height * (0.10 + 0.04 * i);
        let at = vec2(height * (0.40 + 0.10 * i), -height * (0.86 + 0.13 * i));
        list.push((Part::Hog(Z), at, vec2(size, size)));
    }
    list
}

fn head_parts(at: Vec2, size: Vec2, mood: Mood, worn: &[usize]) -> Vec<(Part, Vec2, Vec2)> {
    let mut list = vec![(Part::Hog(mood as usize), at, size)];
    // The face first, because a hat may cover some of it.
    for place in [Place::Face, Place::Hat] {
        let here = worn.iter().filter(|&&i| THINGS[i].place == place);
        list.extend(here.map(|&i| (Part::Thing(i), at, size)));
    }
    let hat = worn.iter().any(|&i| THINGS[i].place == Place::Hat);
    if mood == Mood::Party && !hat {
        list.push((Part::Thing(PARTY_HAT), at, size));
    }
    list
}

/// The pictures of what can be worn: all of them small, or only some large.
enum Things {
    /// With where each thing begins and ends, from 0 to 1.
    Small(TextureHandle, Vec<Rect>),
    Large(Vec<(usize, TextureHandle)>),
}

pub struct Living {
    hog: TextureHandle,
    things: Things,
    worn: Worn,
}

impl Living {
    fn new(ctx: &Context, hog: &[u8], things: Things) -> Self {
        Self {
            hog: texture(ctx, "living", hog),
            things,
            worn: vec![],
        }
    }

    pub fn wear(&mut self, ctx: &Context, worn: &Worn) {
        self.worn.clone_from(worn);
        if let Things::Large(list) = &mut self.things {
            list.retain(|(i, _)| *i == PARTY_HAT || worn.contains(i));
            for &i in worn.iter().chain([&PARTY_HAT]) {
                if !list.iter().any(|(k, _)| *k == i) {
                    list.push((i, texture(ctx, THINGS[i].key, THINGS[i].picture)));
                }
            }
        }
    }

    /// Only the head, about as high as `size` without its hat.
    pub fn head(&self, p: &Painter, center: Pos2, size: f32, mood: Mood, wide: f32) {
        self.head_with(p, center, size, mood, wide, &self.worn);
    }

    /// The head as the sign of the program, which wears nothing.
    pub fn logo(&self, p: &Painter, center: Pos2, size: f32) {
        self.head_with(p, center, size, Mood::Awake, 1.0, &[]);
    }

    fn head_with(
        &self,
        p: &Painter,
        center: Pos2,
        size: f32,
        mood: Mood,
        wide: f32,
        worn: &[usize],
    ) {
        // Around the head there is room for the hat.
        let whole = size * 1.32;
        let at = vec2(0.0, -size * 0.03);
        for part in head_parts(at, vec2(whole * wide, whole), mood, worn) {
            self.part(p, center, part);
        }
    }

    /// All of it, standing on `feet`.
    pub fn whole(&self, p: &Painter, feet: Pos2, height: f32, pose: &Pose) {
        for part in parts(height, pose, &self.worn) {
            self.part(p, feet, part);
        }
    }

    /// One thing alone, in the middle of `rect`.
    pub fn thing(&self, p: &Painter, rect: Rect, i: usize, color: Color32) {
        /// Points for each pixel of the picture. More would show them.
        const MOST: f32 = 1.1;
        let Things::Small(all, ends) = &self.things else {
            return;
        };
        let uv = ends[i];
        let pixels = uv.size() * all.resolution_vec2();
        let fits = (rect.size() / pixels).min_elem().min(MOST);
        let rect = Rect::from_center_size(rect.center(), pixels * fits);
        p.image(all.id(), rect, uv, color);
    }

    fn part(&self, p: &Painter, from: Pos2, (part, at, size): (Part, Vec2, Vec2)) {
        if let Some((texture, uv)) = self.picture(part) {
            let rect = Rect::from_center_size(from + at, size);
            p.image(texture.id(), rect, uv, Color32::WHITE);
        }
    }

    fn picture(&self, part: Part) -> Option<(&TextureHandle, Rect)> {
        match (part, &self.things) {
            (Part::Hog(i), _) => Some((&self.hog, column(i, PARTS))),
            (Part::Thing(i), Things::Small(all, _)) => Some((all, column(i, THINGS.len() as f32))),
            (Part::Thing(i), Things::Large(list)) => {
                let found = list.iter().find(|(k, _)| *k == i);
                found.map(|(_, texture)| (texture, column(0, 1.0)))
            }
        }
    }
}

/// What the small pictures of the things have around them is left out.
fn ends() -> Vec<Rect> {
    let image = read(OUTFIT).expect("the pictures in the program to be whole");
    let [row, cell] = image.resolution();
    let mut ends = vec![Rect::NOTHING; THINGS.len()];
    for (i, _) in (image.pixels().iter().enumerate()).filter(|(_, p)| p.a() > 0) {
        let at = pos2((i % row) as f32, (i / row) as f32);
        let end = &mut ends[i % row / cell];
        *end = end.union(Rect::from_min_size(at, vec2(1.0, 1.0)));
    }
    let whole = vec2(row as f32, cell as f32);
    let part = |at: Pos2| (at.to_vec2() / whole).to_pos2();
    let parts = |r: Rect| Rect::from_min_max(part(r.min), part(r.max));
    ends.into_iter().map(parts).collect()
}

/// One of `columns` pictures in a row, from 0 to 1.
fn column(i: usize, columns: f32) -> Rect {
    let from = i as f32 / columns;
    Rect::from_min_max(pos2(from, 0.0), pos2(from + 1.0 / columns, 1.0))
}

/// The desktop pet's pictures: the whole row, made by `icons/pet.py`, and what it wears.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn plain(worn: &Worn) -> (ColorImage, Vec<(usize, ColorImage)>) {
    let read = |file| read(file).expect("the pictures in the program to be whole");
    let things = worn.iter().chain([&PARTY_HAT]);
    let things = things.map(|&i| (i, read(THINGS[i].picture)));
    (read(PET), things.collect())
}

/// The living hog and the trophies' signs, large.
pub struct Large {
    pub living: Living,
    signs: TextureHandle,
}

impl Large {
    /// Large enough for a page of the window.
    pub fn for_page(ctx: &Context, worn: &Worn) -> Self {
        Self::load(ctx, LIVING_PAGE, worn)
    }

    pub fn for_pictures(ctx: &Context, worn: &Worn) -> Self {
        Self::load(ctx, LIVING_LARGE, worn)
    }

    fn load(ctx: &Context, living: &[u8], worn: &Worn) -> Self {
        let mut living = Living::new(ctx, living, Things::Large(vec![]));
        living.wear(ctx, worn);
        Self {
            living,
            signs: texture(ctx, "signs", SIGNS_SHEET),
        }
    }

    pub fn sign(&self, p: &Painter, center: Pos2, size: f32, key: &str, color: Color32) {
        let Some(i) = SIGNS.iter().position(|k| *k == key) else {
            return;
        };
        let uv = column(i, SIGNS.len() as f32);
        let rect = Rect::from_center_size(center, vec2(size, size));
        p.image(self.signs.id(), rect, uv, color);
    }
}

/// The large picture of a tool's hog.
pub fn large(ctx: &Context, tool: &str) -> TextureHandle {
    texture(ctx, tool, TOOLS[number(tool)].1)
}

fn texture(ctx: &Context, name: &str, file: &[u8]) -> TextureHandle {
    let image = read(file).expect("the pictures in the program to be whole");
    // Drawn smaller than they are.
    let options = TextureOptions {
        mipmap_mode: Some(TextureFilter::Linear),
        ..TextureOptions::LINEAR
    };
    ctx.load_texture(name, image, options)
}

fn number(tool: &str) -> usize {
    let found = TOOLS.iter().position(|(title, _)| *title == tool);
    found.unwrap_or(TOOLS.len() - 1)
}

/// Where in the picture a hog is, from 0 to 1.
fn part(tool: &str) -> Rect {
    let i = number(tool);
    let corner = vec2((i % COLUMNS) as f32, (i / COLUMNS) as f32) * CELL + vec2(EDGE, EDGE);
    let whole = vec2(COLUMNS as f32, ROWS as f32) * CELL;
    let size = CELL - 2.0 * EDGE;
    Rect::from_min_max(
        (corner / whole).to_pos2(),
        ((corner + vec2(size, size)) / whole).to_pos2(),
    )
}

fn read(file: &[u8]) -> Result<ColorImage, png::DecodingError> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    // Most keep their colours in a table.
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut png = decoder.read_info()?;
    let mut pixels = vec![0; png.output_buffer_size().unwrap_or_default()];
    let info = png.next_frame(&mut pixels)?;
    let size = [info.width as usize, info.height as usize];
    Ok(ColorImage::from_rgba_unmultiplied(size, &pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_hog() {
        use tokhog_core::Tool;
        // Pi has the one for any other tool until its own is drawn.
        for tool in Tool::ALL.into_iter().filter(|t| *t != Tool::Pi) {
            assert_ne!(number(tool.title()), TOOLS.len() - 1, "{}", tool.title());
        }
        assert_eq!(number("Something new"), TOOLS.len() - 1);
        let size = [COLUMNS * CELL as usize, ROWS * CELL as usize];
        assert_eq!(read(SHEET).unwrap().resolution(), size);
        assert!(part("").max.x <= 1.0 && part("").max.y <= 1.0);
        for (_, file) in TOOLS {
            assert_eq!(read(file).unwrap().resolution(), [280, 280]);
        }
        for file in [LIVING, LIVING_PAGE, LIVING_LARGE] {
            let [wide, high] = read(file).unwrap().resolution();
            assert_eq!(wide, high * PARTS as usize);
        }
        let [wide, high] = read(OUTFIT).unwrap().resolution();
        assert_eq!(wide, high * THINGS.len());
        let [wide, high] = read(SIGNS_SHEET).unwrap().resolution();
        assert_eq!(wide, high * SIGNS.len());
        for trophy in crate::trophies::all(&tokhog_core::Story::default()) {
            assert!(SIGNS.contains(&trophy.key), "{}", trophy.key);
        }
    }
}
