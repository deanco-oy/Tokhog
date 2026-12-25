//! The window itself: takes what the system tells, asks the program what to show and
//! puts that on the screen. It draws only when something asks for it, and then only the
//! part that changed.

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::epaint::ClippedShape;
use egui::{Context, FullOutput, TexturesDelta, Ui, ViewportBuilder, ViewportId, ViewportInfo};
use egui_winit::winit;
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::raster::{Area, Canvas, Raster};

/// As often as most screens can show something new.
const FRAME: Duration = Duration::from_millis(16);
/// A hidden window only has to notice when it is to come back.
const HIDDEN: Duration = Duration::from_millis(100);
/// More than any screen or picture here needs.
const LARGEST_TEXTURE: usize = 8192;

pub trait App {
    /// Runs before `ui`, and also alone while the window is hidden.
    fn logic(&mut self, ctx: &Context);
    fn ui(&mut self, ui: &mut Ui);
}

/// Opens the window and stays until it is closed.
pub fn run<A: App>(
    viewport: ViewportBuilder,
    make: impl FnOnce(&Context) -> A,
) -> Result<(), String> {
    let events = EventLoop::with_user_event().build();
    let events: EventLoop<Wake> = events.map_err(|e| e.to_string())?;
    let mut shell = Shell {
        viewport,
        make: Some(make),
        wakes: events.create_proxy(),
        open: None,
        error: None,
    };
    events.run_app(&mut shell).map_err(|e| e.to_string())?;
    shell.error.map_or(Ok(()), Err)
}

/// Something asked for a new picture, from any thread.
#[derive(Debug)]
struct Wake {
    when: Instant,
    /// How many pictures there were then. An old request may be fulfilled already.
    pass: u64,
}

struct Shell<A, F> {
    viewport: ViewportBuilder,
    make: Option<F>,
    wakes: EventLoopProxy<Wake>,
    open: Option<Open<A>>,
    error: Option<String>,
}

struct Open<A> {
    app: A,
    ctx: Context,
    state: egui_winit::State,
    info: ViewportInfo,
    screen: Screen,
    window: Rc<Window>,
    /// Hidden until there is something to see.
    shown: bool,
    next: Option<Instant>,
    last: Instant,
}

impl<A: App, F: FnOnce(&Context) -> A> Shell<A, F> {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<Open<A>, String> {
        let ctx = Context::default();
        // Some things are measured first and shown in a second go.
        ctx.options_mut(|o| o.max_passes = 2.try_into().expect("two is not zero"));
        let wakes = self.wakes.clone();
        ctx.set_request_repaint_callback(move |info| {
            // Fails only when the window is gone.
            let _ = wakes.send_event(Wake {
                when: Instant::now() + info.delay,
                pass: info.current_cumulative_pass_nr,
            });
        });
        let viewport = self.viewport.clone().with_visible(false);
        let window = egui_winit::create_window(&ctx, events, &viewport);
        let window = Rc::new(window.map_err(|e| e.to_string())?);
        #[cfg(windows)]
        taskbar_icon(&window, &viewport);
        let state = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(LARGEST_TEXTURE),
        );
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &ctx, &window, true);
        let make = self.make.take().ok_or("the window was opened twice")?;
        Ok(Open {
            app: make(&ctx),
            state,
            info,
            screen: Screen::new(&window)?,
            window,
            ctx,
            shown: false,
            next: None,
            last: Instant::now(),
        })
    }

    fn close(&mut self, events: &ActiveEventLoop) {
        self.open = None;
        events.exit();
    }

    fn paint(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        match open.paint() {
            Ok(()) if open.info.close_requested() => self.close(events),
            Ok(()) => {}
            Err(e) => {
                self.error = Some(e);
                self.close(events);
            }
        }
    }
}

impl<A: App, F: FnOnce(&Context) -> A> ApplicationHandler<Wake> for Shell<A, F> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.open.is_some() {
            return;
        }
        match self.open(events) {
            Ok(open) => self.open = Some(open),
            Err(e) => {
                self.error = Some(e);
                return self.close(events);
            }
        }
        // A hidden window is never asked to draw itself.
        self.paint(events);
    }

    fn user_event(&mut self, _: &ActiveEventLoop, wake: Wake) {
        if let Some(open) = &mut self.open {
            let now = open.ctx.cumulative_pass_nr_for(ViewportId::ROOT);
            if now == wake.pass || now == wake.pass + 1 {
                open.wake(wake.when);
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(open) = &mut self.open else { return };
        match event {
            WindowEvent::RedrawRequested => return self.paint(events),
            WindowEvent::CloseRequested => return self.close(events),
            WindowEvent::Occluded(hidden) => open.info.occluded = Some(hidden),
            _ => {}
        }
        if open.state.on_window_event(&open.window, &event).repaint {
            open.wake(Instant::now());
        }
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {}

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let Some(open) = &mut self.open else { return };
        if open.next.is_some_and(|t| t <= Instant::now()) {
            open.next = None;
            if open.is_hidden() {
                self.paint(events);
            } else {
                open.window.request_redraw();
            }
        }
        let next = self.open.as_ref().and_then(|o| o.next);
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.open = None;
    }
}

impl<A: App> Open<A> {
    /// Asks for a new picture, but not sooner than the screen can show it.
    fn wake(&mut self, when: Instant) {
        let pause = if self.is_hidden() { HIDDEN } else { FRAME };
        let when = when.max(self.last + pause);
        self.next = Some(self.next.map_or(when, |next| next.min(when)));
    }

    fn is_hidden(&self) -> bool {
        let window = &self.window;
        self.shown && (window.is_visible() == Some(false) || window.is_minimized() == Some(true))
    }

    fn paint(&mut self) -> Result<(), String> {
        self.last = Instant::now();
        egui_winit::update_viewport_info(&mut self.info, &self.ctx, &self.window, false);
        if self.is_hidden() {
            // What was typed or clicked last stays for the next picture.
            let mut input = self.state.egui_input().clone();
            input.viewports.insert(ViewportId::ROOT, self.info.clone());
            let app = &mut self.app;
            let mut output = self.ctx.run_logic(&input, |ctx| app.logic(ctx));
            self.info.events.clear();
            (self.state).handle_platform_output(&self.window, output.platform_output);
            let commands = output.viewport_commands.remove(&ViewportId::ROOT);
            self.follow(commands.unwrap_or_default());
            return Ok(());
        }
        let mut input = self.state.take_egui_input(&self.window);
        input.viewports.insert(ViewportId::ROOT, self.info.clone());
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| {
            app.logic(ui.ctx());
            app.ui(ui);
        });
        self.info.events.clear();
        let FullOutput {
            platform_output,
            textures_delta,
            shapes,
            pixels_per_point,
            mut viewport_output,
        } = output;
        (self.state).handle_platform_output(&self.window, platform_output);
        (self.screen).show(&self.ctx, shapes, textures_delta, pixels_per_point)?;
        let commands = viewport_output.remove(&ViewportId::ROOT);
        self.follow(commands.map(|o| o.commands).unwrap_or_default());
        if !self.shown {
            self.shown = true;
            self.window.set_visible(true);
            // Some systems forget what was drawn before.
            self.window.request_redraw();
        }
        Ok(())
    }

    fn follow(&mut self, commands: Vec<egui::ViewportCommand>) {
        // Such as a picture of the window, which this program never asks for.
        let mut ignored = vec![];
        let (ctx, info) = (&self.ctx, &mut self.info);
        egui_winit::process_viewport_commands(ctx, info, commands, &self.window, &mut ignored);
    }
}

/// What is on the screen, to draw only what changes.
struct Screen {
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    raster: Raster,
    before: Vec<ClippedShape>,
    size: [usize; 2],
    scale: f32,
}

impl Screen {
    fn new(window: &Rc<Window>) -> Result<Self, String> {
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone());
        Ok(Self {
            surface: surface.map_err(|e| e.to_string())?,
            raster: Raster::default(),
            before: vec![],
            size: [0; 2],
            scale: 0.0,
        })
    }

    fn show(
        &mut self,
        ctx: &Context,
        shapes: Vec<ClippedShape>,
        mut textures: TexturesDelta,
        scale: f32,
    ) -> Result<(), String> {
        let replaced = self.raster.take(&mut textures);
        let size = self.surface.window().inner_size();
        let sides = (NonZeroU32::new(size.width), NonZeroU32::new(size.height));
        let (Some(wide), Some(high)) = sides else {
            self.raster.free(&mut textures);
            return Ok(());
        };
        let size = [size.width as usize, size.height as usize];
        let same = size == self.size && scale == self.scale && !replaced;
        (self.size, self.scale) = (size, scale);
        (self.surface.resize(wide, high)).map_err(|e| e.to_string())?;
        let mut pixels = self.surface.buffer_mut().map_err(|e| e.to_string())?;
        // One means that it still holds the last picture.
        let area = if same && pixels.age() == 1 {
            changed(&self.before, &shapes, scale)
        } else {
            Some(Area::whole(size))
        };
        if let Some(area) = area.map(|a| a.meets(Area::whole(size)))
            && !area.is_empty()
        {
            let inside = |s: &&ClippedShape| !place(s, scale).meets(area).is_empty();
            let list = shapes.iter().filter(inside).cloned().collect();
            let list = ctx.tessellate(list, scale);
            let mut canvas = Canvas {
                pixels: &mut pixels,
                size,
            };
            self.raster.draw(&mut canvas, area, scale, &list);
        }
        self.before = shapes;
        self.raster.free(&mut textures);
        pixels.present().map_err(|e| e.to_string())
    }
}

/// The pixels a shape can touch, with one more on each side for soft edges.
fn place(shape: &ClippedShape, scale: f32) -> Area {
    let rect = shape.shape.visual_bounding_rect().expand(1.0 / scale);
    if !rect.is_positive() {
        return Area {
            from: [0; 2],
            to: [0; 2],
        };
    }
    Area::around(rect.intersect(shape.clip_rect), scale)
}

/// The smallest area that holds all differences between two pictures.
fn changed(old: &[ClippedShape], new: &[ClippedShape], scale: f32) -> Option<Area> {
    let mut all: Option<Area> = None;
    let mut add = |shape: &ClippedShape| {
        let area = place(shape, scale);
        if !area.is_empty() {
            all = Some(all.map_or(area, |all| Area {
                from: std::array::from_fn(|i| all.from[i].min(area.from[i])),
                to: std::array::from_fn(|i| all.to[i].max(area.to[i])),
            }));
        }
    };
    let ends = (old.iter().rev().zip(new.iter().rev()))
        .take_while(|(old, new)| old == new)
        .count();
    let ends = ends.min(old.len().min(new.len()));
    let (old, new) = (&old[..old.len() - ends], &new[..new.len() - ends]);
    let both = old.len().min(new.len());
    for (old, new) in old.iter().zip(new).filter(|(old, new)| old != new) {
        add(old);
        add(new);
    }
    old[both..].iter().chain(&new[both..]).for_each(add);
    all
}

/// The large icon, which `egui_winit` leaves out.
#[cfg(windows)]
fn taskbar_icon(window: &Window, viewport: &ViewportBuilder) {
    use winit::platform::windows::WindowExtWindows as _;
    if let Some(icon) = &viewport.icon {
        let icon = winit::window::Icon::from_rgba(icon.rgba.clone(), icon.width, icon.height);
        window.set_taskbar_icon(icon.ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Rect, Shape, pos2, vec2};

    #[test]
    fn finds_what_changed() {
        let square = |x: f32| ClippedShape {
            clip_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0)),
            transform_after_tessellation: egui::emath::TSTransform::IDENTITY,
            shape: Shape::rect_filled(
                Rect::from_min_size(pos2(x, 10.0), vec2(5.0, 5.0)),
                0,
                Color32::RED,
            ),
        };
        let old = [square(10.0), square(30.0), square(50.0)];
        assert_eq!(changed(&old, &old, 1.0), None);
        // One moved.
        let new = [square(10.0), square(32.0), square(50.0)];
        let area = changed(&old, &new, 1.0).unwrap();
        assert!(area.from[0] >= 28 && area.from[0] <= 29);
        assert!(area.to[0] >= 38 && area.to[0] <= 39);
        // One more in the middle leaves both ends alone.
        let new = [square(10.0), square(20.0), square(30.0), square(50.0)];
        let area = changed(&old, &new, 1.0).unwrap();
        assert!(area.from[0] >= 18 && area.to[0] <= 27, "{area:?}");
    }
}
