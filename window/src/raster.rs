//! Draws what egui wants shown without the graphics card, whose driver alone would take
//! more memory than all of the rest.

use std::collections::HashMap;
use std::sync::Arc;

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, Vertex};
use egui::{Color32, ColorImage, Rect, TextureId, TexturesDelta, Vec2, vec2};

/// A picture, and smaller copies of it if it is drawn smaller than it is. Each is half as
/// large as the one before.
struct Texture(Vec<Arc<ColorImage>>);

impl Texture {
    fn new(image: Arc<ColorImage>, smaller: bool) -> Self {
        let mut levels = vec![image];
        while let Some(last) = levels.last().filter(|_| smaller) {
            let [wide, high] = last.resolution();
            if wide < 2 || high < 2 {
                break;
            }
            levels.push(Arc::new(half(last)));
        }
        Self(levels)
    }

    /// The colour at `at`, in points of the full picture. `level` says how much smaller
    /// it is drawn, 1 for half the size, 2 for a quarter.
    fn at(&self, at: Vec2, level: f32) -> [f32; 4] {
        let most = (self.0.len() - 1) as f32;
        let level = level.clamp(0.0, most);
        let (whole, part) = (level.floor(), level.fract());
        let look = |level: f32| {
            let small = 0.5_f32.powi(level as i32);
            between(&self.0[level as usize], at * small)
        };
        let first = look(whole);
        if part == 0.0 {
            return first;
        }
        let second = look(whole + 1.0);
        std::array::from_fn(|i| first[i] + (second[i] - first[i]) * part)
    }
}

fn half(image: &ColorImage) -> ColorImage {
    let [wide, high] = image.resolution();
    let size = [wide / 2, high / 2];
    let from = image.pixels();
    let pixels = (0..size[0] * size[1]).map(|i| {
        let (x, y) = (i % size[0] * 2, i / size[0] * 2);
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| from[(y + dy) * wide + x + dx]);
        let mean = |c: usize| {
            let sum: u32 = four.iter().map(|p| u32::from(p.to_array()[c])).sum();
            ((sum + 2) / 4) as u8
        };
        Color32::from_rgba_premultiplied(mean(0), mean(1), mean(2), mean(3))
    });
    ColorImage::new(size, pixels.collect())
}

/// Mixes the four points around `at`.
fn between(image: &ColorImage, at: Vec2) -> [f32; 4] {
    let [wide, high] = image.resolution();
    let at = at - vec2(0.5, 0.5);
    let (x, y) = (at.x.floor(), at.y.floor());
    let (dx, dy) = (at.x - x, at.y - y);
    let point = |x: f32, y: f32| {
        let x = (x.max(0.0) as usize).min(wide - 1);
        let y = (y.max(0.0) as usize).min(high - 1);
        image.pixels()[y * wide + x].to_array().map(f32::from)
    };
    // Letters lie exactly on the points of the screen.
    if dx < 0.004 && dy < 0.004 {
        return point(x, y);
    }
    let (a, b) = (point(x, y), point(x + 1.0, y));
    let (c, d) = (point(x, y + 1.0), point(x + 1.0, y + 1.0));
    std::array::from_fn(|i| {
        let upper = a[i] + (b[i] - a[i]) * dx;
        let lower = c[i] + (d[i] - c[i]) * dx;
        upper + (lower - upper) * dy
    })
}

/// A part of the screen, in pixels. The end is not in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub from: [i32; 2],
    pub to: [i32; 2],
}

impl Area {
    pub fn whole([wide, high]: [usize; 2]) -> Self {
        Self {
            from: [0, 0],
            to: [wide as i32, high as i32],
        }
    }

    /// All pixels that `rect` touches.
    pub fn around(rect: Rect, scale: f32) -> Self {
        let (min, max) = (rect.min * scale, rect.max * scale);
        Self {
            from: [min.x.floor() as i32, min.y.floor() as i32],
            to: [max.x.ceil() as i32, max.y.ceil() as i32],
        }
    }

    /// As the graphics card would cut things off.
    fn clip(rect: Rect, scale: f32) -> Self {
        let round = |p: egui::Pos2| [(p.x * scale).round() as i32, (p.y * scale).round() as i32];
        Self {
            from: round(rect.min),
            to: round(rect.max),
        }
    }

    pub fn meets(self, other: Self) -> Self {
        Self {
            from: std::array::from_fn(|i| self.from[i].max(other.from[i])),
            to: std::array::from_fn(|i| self.to[i].min(other.to[i])),
        }
    }

    pub fn is_empty(self) -> bool {
        self.from[0] >= self.to[0] || self.from[1] >= self.to[1]
    }
}

/// The pixels to draw on, row by row from the top: blue, green and red from the lowest
/// byte.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub size: [usize; 2],
}

/// Knows the pictures that are drawn.
#[derive(Default)]
pub struct Raster(HashMap<TextureId, Texture>);

impl Raster {
    /// Call before drawing. Returns whether pictures changed that may be on the screen.
    pub fn take(&mut self, new: &mut TexturesDelta) -> bool {
        let mut replaced = false;
        for (id, deltas) in new.set.drain() {
            for delta in deltas {
                replaced |= self.set(id, delta);
            }
        }
        replaced
    }

    /// Call after drawing.
    pub fn free(&mut self, new: &mut TexturesDelta) {
        for id in new.free.drain() {
            self.0.remove(&id);
        }
    }

    fn set(&mut self, id: TextureId, delta: ImageDelta) -> bool {
        let ImageData::Color(image) = delta.image;
        let smaller = delta.options.mipmap_mode.is_some();
        let Some([left, top]) = delta.pos else {
            return self.0.insert(id, Texture::new(image, smaller)).is_some();
        };
        // Only the picture of the letters grows like this, where there was nothing.
        let Some(texture) = self.0.get_mut(&id) else {
            return true;
        };
        let whole = Arc::make_mut(&mut texture.0[0]);
        let ([wide, _], [part, _]) = (whole.resolution(), image.resolution());
        for (i, row) in image.pixels().chunks_exact(part).enumerate() {
            let start = (top + i) * wide + left;
            whole.pixels_mut()[start..start + part].copy_from_slice(row);
        }
        false
    }

    /// Draws all that is inside `area`.
    pub fn draw(&self, on: &mut Canvas, area: Area, scale: f32, list: &[ClippedPrimitive]) {
        let area = area.meets(Area::whole(on.size));
        for part in list {
            let area = area.meets(Area::clip(part.clip_rect, scale));
            if area.is_empty() {
                continue;
            }
            if let Primitive::Mesh(mesh) = &part.primitive
                && let Some(texture) = self.0.get(&mesh.texture_id)
            {
                draw_mesh(on, area, scale, mesh, texture);
            }
        }
    }
}

fn draw_mesh(on: &mut Canvas, area: Area, scale: f32, mesh: &Mesh, texture: &Texture) {
    let [wide, high] = texture.0[0].resolution();
    let size = vec2(wide as f32, high as f32);
    for corners in mesh.indices.chunks_exact(3) {
        let corners: [Vertex; 3] = std::array::from_fn(|i| mesh.vertices[corners[i] as usize]);
        let points = corners.map(|v| v.pos.to_vec2() * scale);
        draw_triangle(on, area, points, corners, size, texture);
    }
}

/// How something changes from pixel to pixel: its value in the corner of the screen and
/// the steps to the right and down.
#[derive(Clone, Copy)]
struct Slope([f32; 3]);

impl Slope {
    fn at(self, x: f32, y: f32) -> f32 {
        self.0[0] + self.0[1] * x + self.0[2] * y
    }
}

fn draw_triangle(
    on: &mut Canvas,
    area: Area,
    p: [Vec2; 3],
    v: [Vertex; 3],
    size: Vec2,
    texture: &Texture,
) {
    let (a, b) = (p[1] - p[0], p[2] - p[0]);
    let twice = a.x * b.y - a.y * b.x;
    if twice == 0.0 || !twice.is_finite() {
        return;
    }
    let mut order = p;
    order.sort_by(|a, b| a.y.total_cmp(&b.y));
    let [top, middle, bottom] = order;
    // A pixel belongs to the triangle that its middle is in.
    let first = |edge: f32| (edge - 0.5).ceil() as i32;
    let rows = first(top.y).max(area.from[1])..first(bottom.y).min(area.to[1]);
    if rows.is_empty() {
        return;
    }
    let slope = |values: [f32; 3]| {
        let (da, db) = (values[1] - values[0], values[2] - values[0]);
        let x = (da * b.y - db * a.y) / twice;
        let y = (db * a.x - da * b.x) / twice;
        Slope([values[0] - x * p[0].x - y * p[0].y, x, y])
    };
    // Where the side from `a` to `b` crosses a row. Neighbours share a side and find the
    // same place, so there are neither gaps nor pixels drawn twice.
    let cross = |a: Vec2, b: Vec2, y: f32| a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y));
    let mut each_row = |draw: &mut dyn FnMut(&mut [u32], i32, i32)| {
        for row in rows.clone() {
            let y = row as f32 + 0.5;
            let long = cross(top, bottom, y);
            let short = if y < middle.y {
                cross(top, middle, y)
            } else {
                cross(middle, bottom, y)
            };
            let from = first(long.min(short)).max(area.from[0]);
            let to = first(long.max(short)).min(area.to[0]);
            if from < to {
                let start = row as usize * on.size[0];
                let pixels = &mut on.pixels[start + from as usize..start + to as usize];
                draw(pixels, from, row);
            }
        }
    };

    let one_color = v[0].color == v[1].color && v[0].color == v[2].color;
    let one_point = v[0].uv == v[1].uv && v[0].uv == v[2].uv;
    let color = v[0].color.to_array().map(f32::from);
    if one_color && one_point {
        let point = texture.at(v[0].uv.to_vec2() * size, 0.0);
        let new = whole(std::array::from_fn(|i| color[i] * point[i] / 255.0));
        match new {
            [0, 0, 0, 0] => {}
            [r, g, b, 255] => {
                let new = u32::from_le_bytes([b, g, r, 0]);
                each_row(&mut |pixels, _, _| pixels.fill(new));
            }
            _ => each_row(&mut |pixels, _, _| {
                pixels.iter_mut().for_each(|below| cover(below, new));
            }),
        }
        return;
    }
    let colors: [Slope; 4] =
        std::array::from_fn(|i| slope(v.map(|v| f32::from(v.color.to_array()[i]))));
    if one_point {
        let point = texture.at(v[0].uv.to_vec2() * size, 0.0).map(|c| c / 255.0);
        each_row(&mut |pixels, x, y| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            for (i, below) in pixels.iter_mut().enumerate() {
                let x = x + i as f32;
                cover(
                    below,
                    whole(std::array::from_fn(|i| colors[i].at(x, y) * point[i])),
                );
            }
        });
        return;
    }
    let across = slope(v.map(|v| v.uv.x * size.x));
    let down = slope(v.map(|v| v.uv.y * size.y));
    // Points of the picture for each pixel.
    let right = vec2(across.0[1], down.0[1]).length_sq();
    let below = vec2(across.0[2], down.0[2]).length_sq();
    let level = right.max(below).log2() / 2.0;
    each_row(&mut |pixels, x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        for (i, below) in pixels.iter_mut().enumerate() {
            let x = x + i as f32;
            let point = texture.at(vec2(across.at(x, y), down.at(x, y)), level);
            // Most of a letter's place is empty.
            if point == [0.0; 4] {
                continue;
            }
            let color = if one_color {
                color
            } else {
                std::array::from_fn(|i| colors[i].at(x, y))
            };
            cover(
                below,
                whole(std::array::from_fn(|i| color[i] * point[i] / 255.0)),
            );
        }
    });
}

fn whole(color: [f32; 4]) -> [u8; 4] {
    // Stays between 0 and 255 by itself.
    color.map(|c| (c + 0.5) as u8)
}

/// Puts a colour, already multiplied by how solid it is, over what is there.
fn cover(below: &mut u32, [r, g, b, a]: [u8; 4]) {
    let left = 255 - u32::from(a);
    let old = below.to_le_bytes();
    let mix = |new: u8, old: u8| {
        let sum = u32::from(new) + (u32::from(old) * left + 127) / 255;
        sum.min(255) as u8
    };
    *below = u32::from_le_bytes([mix(b, old[0]), mix(g, old[1]), mix(r, old[2]), 0]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    const RED: Color32 = Color32::RED;

    fn picture(size: [usize; 2], shapes: Vec<egui::Shape>) -> Vec<u32> {
        let ctx = egui::Context::default();
        let mut raster = Raster::default();
        let mut pixels = vec![0; size[0] * size[1]];
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(size[0] as f32, size[1] as f32),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            ui.painter().extend(shapes.clone());
        });
        raster.take(&mut output.textures_delta);
        let list = ctx.tessellate(output.shapes, 1.0);
        let mut on = Canvas {
            pixels: &mut pixels,
            size,
        };
        raster.draw(&mut on, Area::whole(size), 1.0, &list);
        raster.free(&mut output.textures_delta);
        pixels
    }

    #[test]
    fn a_half_solid_shape_covers_each_pixel_once() {
        // Many triangles that share sides would show a line where two overlap.
        let half = Color32::from_rgba_premultiplied(128, 0, 0, 128);
        let circle = egui::Shape::circle_filled(pos2(30.3, 29.7), 25.0, half);
        let pixels = picture([60, 60], vec![circle]);
        for y in 0..60 {
            for x in 0..60 {
                let far = (pos2(x as f32 + 0.5, y as f32 + 0.5) - pos2(30.3, 29.7)).length();
                let pixel = pixels[y * 60 + x];
                if far < 23.0 {
                    assert_eq!(pixel, 0x0080_0000, "{x} {y}");
                } else if far > 27.0 {
                    assert_eq!(pixel, 0, "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn a_rectangle_ends_where_it_should() {
        let rect = Rect::from_min_max(pos2(2.0, 3.0), pos2(7.0, 5.0));
        let pixels = picture([10, 8], vec![egui::Shape::rect_filled(rect, 0, RED)]);
        let red = pixels.iter().filter(|&&p| p == 0x00FF_0000).count();
        assert_eq!(red, 10);
        assert_eq!(pixels[3 * 10 + 2], 0x00FF_0000);
        assert_eq!((pixels[2 * 10 + 2], pixels[4 * 10 + 7]), (0, 0));
    }

    #[test]
    fn only_the_area_is_drawn() {
        let area = Area {
            from: [-5, 2],
            to: [4, 900],
        };
        let area = area.meets(Area::whole([10, 10]));
        assert_eq!((area.from, area.to), ([0, 2], [4, 10]));
        assert!(!area.is_empty());
        let other = Area {
            from: [6, 0],
            to: [9, 9],
        };
        assert!(area.meets(other).is_empty());
    }
}
