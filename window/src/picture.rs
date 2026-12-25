//! Pictures to share. They are drawn apart from the window, so that they come out
//! large and sharp on any screen.

use std::ops::Range;
use std::path::{Path, PathBuf};

use egui::{
    Color32, ColorImage, Context, FontDefinitions, Pos2, RawInput, Rect, Ui, Vec2, ViewportId,
};

use crate::raster::{Area, Canvas, Raster};
use crate::view::is_private;

/// Points of the picture for each point on the page.
const SCALE: f32 = 3.0;

/// Draws pages of their own, `size` large, and hands each over as a picture. `prepare`
/// loads what `draw` needs. `take` returns whether to go on.
pub fn render<T>(
    fonts: FontDefinitions,
    size: Vec2,
    prepare: impl FnOnce(&Context) -> T,
    pages: Range<usize>,
    draw: impl Fn(&mut Ui, &T, usize),
    mut take: impl FnMut(usize, ColorImage) -> bool,
) {
    let ctx = Context::default();
    ctx.set_fonts(fonts);
    let mut input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        // No graphics card sets a limit here.
        max_texture_side: Some(8192),
        ..RawInput::default()
    };
    let screen = input.viewports.entry(ViewportId::ROOT).or_default();
    screen.native_pixels_per_point = Some(SCALE);
    // Fonts and scale count from the first pass on, so that one only measures.
    let mut textures = ctx.run_ui(input.clone(), |_| {}).textures_delta;
    let things = prepare(&ctx);
    let mut raster = Raster::default();
    let size = [(size.x * SCALE) as usize, (size.y * SCALE) as usize];
    let mut pixels = vec![0; size[0] * size[1]];
    for page in pages {
        let output = ctx.run_ui(input.clone(), |ui| draw(ui, &things, page));
        textures.append(output.textures_delta);
        raster.take(&mut textures);
        let shapes = ctx.tessellate(output.shapes, SCALE);
        pixels.fill(0);
        let mut canvas = Canvas {
            pixels: &mut pixels,
            size,
        };
        raster.draw(&mut canvas, Area::whole(size), SCALE, &shapes);
        raster.free(&mut textures);
        let colors = pixels.iter().map(|p| {
            let [b, g, r, _] = p.to_le_bytes();
            Color32::from_rgb(r, g, b)
        });
        if !take(page, ColorImage::new(size, colors.collect())) {
            break;
        }
    }
}

/// Asks where to, and tells how it went.
pub fn save(name: &str, image: &ColorImage) -> String {
    match ask_where(name, "png") {
        Some(path) => told(write(&path, image).map_err(|e| e.to_string()), &path),
        None => String::new(),
    }
}

/// Asks for a name to save under. `None` if the person changed their mind.
pub fn ask_where(name: &str, ending: &str) -> Option<PathBuf> {
    #[cfg(any(windows, target_os = "macos"))]
    return rfd::FileDialog::new()
        .add_filter("Picture", &[ending])
        .set_file_name(name)
        .save_file();
    #[cfg(target_os = "linux")]
    Some(PathBuf::from(name).with_extension(ending))
}

/// Asks for a folder. `None` if the person changed their mind.
pub fn folder() -> Option<PathBuf> {
    #[cfg(any(windows, target_os = "macos"))]
    return rfd::FileDialog::new().pick_folder();
    #[cfg(target_os = "linux")]
    Some(PathBuf::from("."))
}

pub fn told(result: Result<(), String>, path: &Path) -> String {
    match result {
        // The path can name the person or a project.
        Ok(()) if is_private() => "Saved.".into(),
        Err(_) if is_private() => "Not saved.".into(),
        Ok(()) => format!("Saved as {}.", path.display()),
        Err(e) => format!("Not saved: {e}."),
    }
}

pub fn write(path: &Path, image: &ColorImage) -> Result<(), png::EncodingError> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let [wide, high] = image.resolution();
    let mut png = png::Encoder::new(file, wide as u32, high as u32);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    let pixels: Vec<u8> = (image.pixels().iter())
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    png.write_header()?.write_image_data(&pixels)
}
