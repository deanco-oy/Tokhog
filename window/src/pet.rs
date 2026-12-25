//! The hog that lives above the taskbar: what it does and how it looks. The window it
//! lives in is in `pet_window.rs`.

use std::collections::HashMap;
use std::time::Duration;

use egui::{ColorImage, Vec2, vec2};

use crate::hogs::{self, Mood};
use crate::outfit::{PARTY_HAT, Place, THINGS, Worn};

/// In points, like all sizes here.
const HEIGHT: f32 = 60.0;
/// The hog's window. There is room above for a hat or a hop, and at the sides for the
/// signs of sleep.
pub const SIZE: Vec2 = Vec2::new(136.0, 88.0);
const STANDS: Duration = Duration::from_millis(900);
const BLINKS: Duration = Duration::from_millis(120);
const SLEEPS: Duration = Duration::from_millis(1500);
/// How far it gets with each picture of walking, so that its feet do not slide.
const STEP: f32 = HEIGHT * 0.031;

// Places in the row of pictures. First come the bodies.
const STAND: u8 = 0;
const WALK: u8 = 1;
const HOP: u8 = 7;
const SLEEP: u8 = 11;
const HEADS: u8 = 13;
const Z: usize = 19;

/// How the head sits on each body: how far it moves down, as a part of the body's
/// height, and how far all leans to the right, in degrees. From the `frames.json` that
/// came with the pictures.
const SITS: [(f32, f32); HEADS as usize] = [
    (0.0, 0.0),
    // Walking.
    (0.0, 0.0),
    (-6.0 / 480.0, 2.6),
    (-6.0 / 480.0, 2.6),
    (0.0, 0.0),
    (-6.0 / 480.0, -2.6),
    (-6.0 / 480.0, -2.6),
    // Hopping.
    (33.0 / 480.0, 0.0),
    (-20.0 / 480.0, 0.0),
    (-8.0 / 480.0, 0.0),
    (40.0 / 480.0, 0.0),
    // Sleeping.
    (24.0 / 480.0, 0.0),
    (17.0 / 480.0, 0.0),
];

/// One hop: the body, how high it is and for how many milliseconds.
const HOPS: [(u8, i8, u64); 7] = [
    (HOP, 0, 110),
    (HOP + 1, 6, 70),
    (HOP + 2, 11, 80),
    (HOP + 2, 13, 90),
    (HOP + 2, 10, 70),
    (HOP + 1, 4, 60),
    (HOP + 3, 0, 120),
];

/// In the order of the pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Face {
    #[default]
    Awake,
    Blinking,
    LookingUp,
    Asleep,
    Worried,
    Party,
}

/// What the pet has to know about the hog.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub mood: Mood,
    pub wide: f32,
    pub worn: Worn,
}

/// One of the few pictures that the pet is shown with. In whole numbers, so that each
/// is drawn only once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Frame {
    body: u8,
    face: Face,
    to_left: bool,
    /// Points above the ground.
    up: i8,
    /// Hundredths of the width, for breathing.
    more: i8,
    zs: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Doing {
    Stand,
    Walk,
    Hop,
}

/// Where the pet is and what it does.
pub struct Life {
    /// From the left end of the screen to its window.
    pub x: f32,
    to_left: bool,
    doing: Doing,
    /// Seconds it goes on with that, and since when.
    lasts: f32,
    since: f32,
    /// Pictures shown since then.
    step: usize,
    beat: u32,
    dice: u32,
}

impl Life {
    pub fn new(x: f32, seed: u32) -> Self {
        Self {
            x,
            to_left: true,
            doing: Doing::Stand,
            lasts: 1.0,
            since: 0.0,
            step: 0,
            beat: 0,
            dice: seed | 1,
        }
    }

    /// From 0 to below `n`. It need not be hard to guess.
    fn roll(&mut self, n: u32) -> u32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice % n
    }

    /// Goes on for `seconds`, between 0 and `room`. Gives the picture to show, and how
    /// long it stays.
    pub fn go(&mut self, mood: Mood, seconds: f32, room: f32) -> (Frame, Duration) {
        self.since += seconds;
        self.x = self.x.clamp(0.0, room.max(0.0));
        if mood == Mood::Asleep {
            self.beat = self.beat.wrapping_add(1);
            // Wakes up standing.
            (self.doing, self.lasts, self.since) = (Doing::Stand, 0.0, 0.0);
            let frame = Frame {
                body: SLEEP + (self.beat % 2) as u8,
                face: Face::Asleep,
                zs: (self.beat % 4) as u8,
                ..Frame::default()
            };
            return (frame, SLEEPS);
        }
        let lands = self.doing != Doing::Hop || self.step.is_multiple_of(HOPS.len());
        if self.since >= self.lasts && lands {
            self.next(mood, room);
        }
        let step = self.step;
        self.step += 1;
        let face = match mood {
            Mood::Worried => Face::Worried,
            Mood::Party => Face::Party,
            _ => Face::Awake,
        };
        match self.doing {
            Doing::Stand => {
                let mut frame = Frame {
                    body: STAND,
                    face,
                    more: (self.beat % 2 * 2) as i8,
                    ..Frame::default()
                };
                match self.roll(5) {
                    0 if face == Face::Awake => {
                        frame.face = Face::Blinking;
                        return (frame, BLINKS);
                    }
                    1 if face == Face::Awake => frame.face = Face::LookingUp,
                    _ => {}
                }
                self.beat = self.beat.wrapping_add(1);
                (frame, STANDS)
            }
            Doing::Hop => {
                let (body, up, lasts) = HOPS[step % HOPS.len()];
                let frame = Frame {
                    body,
                    face,
                    up,
                    ..Frame::default()
                };
                (frame, Duration::from_millis(lasts))
            }
            Doing::Walk => {
                let speed = if mood == Mood::Worried { 64.0 } else { 34.0 };
                self.x += if self.to_left { -STEP } else { STEP };
                if self.x <= 0.0 || self.x >= room {
                    self.x = self.x.clamp(0.0, room.max(0.0));
                    self.to_left = !self.to_left;
                }
                let frame = Frame {
                    body: WALK + (step % 6) as u8,
                    face,
                    to_left: self.to_left,
                    ..Frame::default()
                };
                (frame, Duration::from_secs_f32(STEP / speed))
            }
        }
    }

    fn next(&mut self, mood: Mood, room: f32) {
        (self.since, self.step) = (0.0, 0);
        let more = self.roll(100) as f32 / 100.0;
        (self.doing, self.lasts) = match (self.doing, mood) {
            (Doing::Stand, Mood::Party) => (Doing::Hop, 1.5),
            (Doing::Stand, _) if room > 0.0 => {
                self.to_left = self.roll(2) == 0;
                (Doing::Walk, 3.0 + 6.0 * more)
            }
            (_, Mood::Worried) => (Doing::Stand, 2.0 + 3.0 * more),
            _ => (Doing::Stand, 5.0 + 12.0 * more),
        };
    }
}

/// One picture of those that make up the pet.
struct Part {
    /// A place in the row of pictures, or in `THINGS`.
    from: Result<usize, usize>,
    /// Its middle, seen from between the feet, and its size.
    at: Vec2,
    size: Vec2,
    /// To the right, in degrees, about its middle.
    lean: f32,
    mirrored: bool,
}

/// From the back to the front.
fn parts(frame: Frame, look: &Look) -> Vec<Part> {
    let wide = look.wide * (1.0 + f32::from(frame.more) / 100.0);
    let body = HEIGHT * 0.92;
    let (down, lean) = SITS[usize::from(frame.body)];
    let (down, lean) = (down * body, if frame.to_left { -lean } else { lean });
    let (sin, cos) = lean.to_radians().sin_cos();
    let part = |from, at: Vec2, size, lean| Part {
        from,
        // The body in the picture leans by itself. The rest has to go along.
        at: if lean == 0.0 {
            at
        } else {
            vec2(at.x * cos - at.y * sin, at.y * cos + at.x * sin)
        },
        size,
        lean,
        mirrored: false,
    };
    let worn = |place| {
        let here = move |i: &&usize| THINGS[**i].place == place;
        look.worn.iter().filter(here).map(|&i| Err(i))
    };
    let middle = vec2(0.0, -body * 0.44);
    let whole = vec2(body * wide, body);
    let mut list = vec![];
    list.extend(worn(Place::Behind).map(|i| part(i, middle, whole, lean)));
    list.push(Part {
        mirrored: frame.to_left,
        ..part(Ok(usize::from(frame.body)), middle, whole, 0.0)
    });
    // The neck moves with the head.
    let chin = middle + vec2(0.0, down);
    list.extend(worn(Place::Chin).map(|i| part(i, chin, whole, lean)));
    // Cheeks grow too, but less than the belly.
    let head = vec2(0.6 + wide * 0.4, 1.0) * (HEIGHT * 0.74);
    let at = vec2(0.0, down - HEIGHT * 0.60);
    // Never mirrored: the bars on the snout have to rise.
    let face = usize::from(HEADS) + frame.face as usize;
    list.push(part(Ok(face), at, head, lean));
    // The face first, because a hat may cover some of it.
    let on_head = worn(Place::Face).chain(worn(Place::Hat));
    list.extend(on_head.map(|i| part(i, at, head, lean)));
    if frame.face == Face::Party && worn(Place::Hat).next().is_none() {
        list.push(part(Err(PARTY_HAT), at, head, lean));
    }
    list.extend(worn(Place::Round).map(|i| part(i, middle, whole, lean)));
    for i in 0..frame.zs {
        let i = f32::from(i);
        let size = HEIGHT * (0.10 + 0.04 * i);
        let at = vec2(HEIGHT * (0.40 + 0.10 * i), -HEIGHT * (0.86 + 0.13 * i));
        list.push(part(Ok(Z), at, vec2(size, size), 0.0));
    }
    list
}

/// Draws the pet, and keeps what it has drawn.
pub struct Album {
    look: Look,
    scale: f32,
    done: HashMap<Frame, Vec<u32>>,
    /// Only while pictures are still being added.
    from: Option<Pictures>,
}

type Pictures = (ColorImage, Vec<(usize, ColorImage)>);

impl Album {
    pub fn new(look: Look, scale: f32) -> Self {
        Self {
            look,
            scale,
            done: HashMap::new(),
            from: None,
        }
    }

    /// The size of the pictures.
    pub fn pixels(&self) -> [usize; 2] {
        [SIZE.x, SIZE.y].map(|n| (n * self.scale).round() as usize)
    }

    /// Row by row from the top: blue, green, red and how solid, from the lowest byte.
    pub fn picture(&mut self, frame: Frame) -> &[u32] {
        if !self.done.contains_key(&frame) {
            let from = (self.from.take()).unwrap_or_else(|| hogs::plain(&self.look.worn));
            let picture = self.draw(frame, &from);
            self.done.insert(frame, picture);
            self.from = Some(from);
        }
        &self.done[&frame]
    }

    /// Frees the large pictures, which are read again when they are needed.
    pub fn rest(&mut self) {
        self.from = None;
    }

    fn draw(&self, frame: Frame, (hog, things): &Pictures) -> Vec<u32> {
        /// Points looked at along each side of a pixel.
        const FINE: usize = 4;
        let [wide, high] = self.pixels();
        let feet = vec2(SIZE.x / 2.0, SIZE.y - 3.0 - f32::from(frame.up));
        // What is drawn so far, already multiplied by how solid it is.
        let mut all = vec![[0.0_f32; 4]; wide * high];
        for part in parts(frame, &self.look) {
            let (image, column) = match part.from {
                Ok(i) => (hog, i),
                Err(i) => match things.iter().find(|(k, _)| *k == i) {
                    Some((_, image)) => (image, 0),
                    None => continue,
                },
            };
            let (at, size) = (feet + part.at, part.size);
            let (sin, cos) = part.lean.to_radians().sin_cos();
            // Pixels farther from its middle than its corners need no look.
            let middle = at * self.scale;
            let far = size.length() / 2.0 * self.scale + 1.0;
            // Every picture is as wide as it is high.
            let [row, cell] = image.resolution();
            for (i, below) in all.iter_mut().enumerate() {
                let pixel = vec2((i % wide) as f32, (i / wide) as f32);
                if (pixel - middle).length_sq() > far * far {
                    continue;
                }
                let mut sum = [0.0_f32; 4];
                for fine in 0..FINE * FINE {
                    let inside = vec2((fine % FINE) as f32, (fine / FINE) as f32) + vec2(0.5, 0.5);
                    let p = (pixel + inside / FINE as f32) / self.scale - at;
                    let p = vec2(p.x * cos + p.y * sin, p.y * cos - p.x * sin);
                    let mut uv = p / size + vec2(0.5, 0.5);
                    if part.mirrored {
                        uv.x = 1.0 - uv.x;
                    }
                    if !(0.0..1.0).contains(&uv.x) || !(0.0..1.0).contains(&uv.y) {
                        continue;
                    }
                    let (x, y) = ((uv.x * cell as f32) as usize, (uv.y * cell as f32) as usize);
                    let color = image.pixels()[y * row + column * cell + x].to_array();
                    for (sum, c) in sum.iter_mut().zip(color) {
                        *sum += f32::from(c);
                    }
                }
                let new = sum.map(|c| c / (FINE * FINE) as f32);
                for (below, new_one) in below.iter_mut().zip(new) {
                    *below = new_one + *below * (1.0 - new[3] / 255.0);
                }
            }
        }
        let whole = |c: f32| c.round().clamp(0.0, 255.0) as u8;
        (all.into_iter())
            .map(|[r, g, b, a]| u32::from_le_bytes([b, g, r, a].map(whole)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_the_screen_and_rests() {
        for mood in [Mood::Awake, Mood::Worried, Mood::Party] {
            let mut life = Life::new(900.0, 7);
            let (mut time, mut pictures, mut frames) = (0.0, 0, HashMap::new());
            let mut wait = Duration::ZERO;
            while time < 3600.0 {
                let frame;
                (frame, wait) = life.go(mood, wait.as_secs_f32(), 1000.0);
                assert!((0.0..=1000.0).contains(&life.x));
                time += wait.as_secs_f32();
                pictures += 1;
                *frames.entry(frame).or_insert(0) += 1;
            }
            // It also stands, and all comes from only a few pictures.
            assert!((pictures as f32) < time * 22.0, "{mood:?} {pictures}");
            assert!(frames.len() <= 24, "{mood:?} {}", frames.len());
        }
        let mut life = Life::new(5000.0, 7);
        let (_, wait) = life.go(Mood::Asleep, 1.0, 1000.0);
        assert_eq!((life.x, wait), (1000.0, SLEEPS));
        // A screen without room.
        life.go(Mood::Awake, 1.0, -50.0);
        assert_eq!(life.x, 0.0);
    }

    #[test]
    fn it_is_drawn_whole() {
        let look = Look {
            mood: Mood::Party,
            wide: 1.75,
            worn: vec![13],
        };
        let mut album = Album::new(look, 1.0);
        let [wide, high] = album.pixels();
        let frame = Frame {
            body: HOP + 2,
            face: Face::Party,
            up: 13,
            ..Frame::default()
        };
        let picture = album.picture(frame).to_vec();
        assert_eq!(picture.len(), wide * high);
        let solid = |i: usize| picture[i] >> 24;
        // Nothing is cut off at the edges, and the middle is solid.
        assert!((0..wide).all(|x| solid(x) == 0));
        assert!((0..high).all(|y| solid(y * wide) == 0 && solid(y * wide + wide - 1) == 0));
        assert_eq!(solid(high / 2 * wide + wide / 2), 255);
    }

    /// Writes the pictures to look at: `PET=folder cargo test -- pet_sheet --ignored`.
    #[test]
    #[ignore = "only to look at"]
    fn pet_sheet() {
        let folder = std::env::var("PET").expect("PET to name a folder");
        let looks = [
            (Mood::Awake, 1.2, vec![]),
            (Mood::Awake, 1.2, vec![3]),
            (Mood::Asleep, 1.3, vec![5]),
            (Mood::Worried, 1.6, vec![2, 11, 14]),
            (Mood::Awake, 1.0, vec![13, 15, 16]),
            (Mood::Party, 1.0, vec![13]),
        ];
        for (n, (mood, wide, worn)) in looks.into_iter().enumerate() {
            let mut album = Album::new(Look { mood, wide, worn }, 2.0);
            let mut life = Life::new(500.0, 11);
            let mut wait = Duration::ZERO;
            let mut seen = vec![];
            for _ in 0..900 {
                let frame;
                (frame, wait) = life.go(mood, wait.as_secs_f32(), 1000.0);
                if !seen.contains(&frame) {
                    seen.push(frame);
                }
            }
            for (i, frame) in seen.iter().take(14).enumerate() {
                let size = album.pixels();
                let pixels = album.picture(*frame).iter().map(|p| {
                    let [b, g, r, a] = p.to_le_bytes();
                    let on = |c: u8| c.saturating_add(((255 - u32::from(a)) * 200 / 255) as u8);
                    egui::Color32::from_rgb(on(r), on(g), on(b))
                });
                let image = ColorImage::new(size, pixels.collect());
                let path = format!("{folder}/{n}-{i}.png");
                crate::picture::write(path.as_ref(), &image).unwrap();
            }
        }
    }
}
