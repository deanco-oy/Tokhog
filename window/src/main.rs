//! A small window with the tokens your AI coding tools used.
//!
//! `--log FILE` writes when each frame was drawn, for measuring. `--sample`
//! shows made-up numbers that fill every part of a skin.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod asker;
mod badge;
mod hogs;
mod icon;
mod life;
mod look;
mod more;
#[cfg(any(windows, target_os = "macos"))]
mod notify;
mod only;
mod outfit;
mod pen;
#[cfg_attr(not(windows), allow(dead_code))]
mod pet;
#[cfg(windows)]
mod pet_window;
mod picture;
mod raster;
mod resets;
mod settings;
mod shell;
mod skins;
#[cfg(any(windows, target_os = "macos"))]
mod tray;
mod trophies;
mod update;
mod view;
mod worker;
mod wrapped;

#[cfg(test)]
mod tests;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use asker::Asker;
use egui::{self, Color32, RichText, Sense, ViewportCommand, vec2};
use jiff::Timestamp;
use life::Life;
use look::{Palette, Skin};
use only::Only;
use resets::Resets;
use settings::{CAN_ASK, MAX_DECIMALS, Settings, THEMES};
use tokhog_core::{CommandCodePlan, Env, Project, Tool};
use update::{Pending, State, Updates};
use view::{Group, Nav, Page, View};
use worker::{News, Worker};
use wrapped::Wrapped;

/// What the tray, or a second start, asks the window to do.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub enum Action {
    Show,
    Toggle,
    /// Turns the pet on or off.
    Pet,
    Quit,
}

fn main() -> Result<(), String> {
    let started = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let option = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let log = option("--log");
    let start = Start {
        at: started,
        log,
        sample: args.iter().any(|a| a == "--sample"),
    };
    let mut env = Env::current();
    env.move_old_data();
    env.load_folders();
    let Some(only) = only::start(&env.data_dir().join("window")) else {
        return Ok(());
    };
    let settings = Settings::load(&settings_file(&env));
    let pending: Arc<Mutex<Option<Pending>>> = Arc::default();
    let updating = pending.clone();

    let viewport = egui::ViewportBuilder::default()
        .with_title("Tokhog")
        .with_inner_size(if settings.mini { more::MINI } else { WHOLE })
        .with_icon(egui::IconData {
            rgba: icon::LOGO.to_vec(),
            width: icon::LOGO_SIZE,
            height: icon::LOGO_SIZE,
        })
        .with_resizable(false)
        .with_decorations(false)
        .with_window_level(level(settings.on_top));
    let result = shell::run(viewport, move |ctx| {
        App::new(ctx, start, env, settings, only, updating)
    });
    // This one made room for a new version. Stay until that works.
    let pending = pending.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(pending) = pending {
        pending.finish();
    }
    // There is no console to read the reason in.
    #[cfg(any(windows, target_os = "macos"))]
    if let Err(e) = &result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Tokhog")
            .set_description(format!("The window could not be opened: {e}"))
            .show();
    }
    result
}

fn settings_file(env: &Env) -> PathBuf {
    env.data_dir().join("window.txt")
}

fn level(on_top: bool) -> egui::WindowLevel {
    if on_top {
        egui::WindowLevel::AlwaysOnTop
    } else {
        egui::WindowLevel::Normal
    }
}

const OWNERS: &str = "Tool names belong to their owners. Tokhog is an independent project, \
    not affiliated with or endorsed by them.";
const NO_SAMPLE: &str = "There are no made-up numbers for this.";
const WHOLE: [f32; 2] = [340.0, 660.0];

/// When the program started, and the options it was given.
struct Start {
    at: Instant,
    log: Option<String>,
    sample: bool,
}

struct App {
    env: Env,
    settings: Settings,
    worker: Worker,
    /// `None` for a moment at the start.
    news: Option<News>,
    asker: Asker,
    /// What went wrong when a tool was asked for its limits.
    refused: Vec<(Tool, tokhog_ask::Error)>,
    /// The OpenCode key while it is typed.
    key: String,
    /// The warnings shown now, to notice new ones.
    warned: Vec<String>,
    /// How the last import or save went.
    note: String,
    actions: mpsc::Receiver<Action>,
    updates: Updates,
    /// The page about versions, inside Settings.
    changelog: bool,
    /// Whether the "More" page was open, and with which model.
    page: Option<Option<String>>,
    /// The picture of the week, inside that page.
    week: bool,
    model_search: String,
    /// The tools with a folder to look in, and the tool to add one for. Only while
    /// Settings are open.
    found: Option<Arc<OnceLock<Vec<Tool>>>>,
    folder_for: Tool,
    pen: pen::State,
    /// The project whose tokens the badge tells, or all of them.
    badge_of: Option<Project>,
    resets: Resets,
    #[cfg(windows)]
    pet: Option<pet_window::Pet>,
    /// The large pictures, only while the page about the hog is open.
    large: Option<hogs::Large>,
    /// The pictures of the year, and which one is shown.
    wrapped: Option<(Wrapped, wrapped::Tools, usize)>,
    /// Last among those that save, so that the next copy waits for them.
    _only: Only,
    nav: Nav,
    visible: bool,
    search: String,
    start: Start,
    frames: u64,
    #[cfg(any(windows, target_os = "macos"))]
    tray: Option<(tray_icon::TrayIcon, tray_icon::menu::CheckMenuItem)>,
    #[cfg(any(windows, target_os = "macos"))]
    in_tray: (tray::Shown, bool),
}

impl App {
    fn new(
        ctx: &egui::Context,
        start: Start,
        env: Env,
        settings: Settings,
        mut only: Only,
        pending: Arc<Mutex<Option<Pending>>>,
    ) -> Self {
        // The usual scroll bar floats over the numbers at the right edge.
        ctx.all_styles_mut(|style| {
            style.spacing.scroll = egui::style::ScrollStyle {
                bar_width: 6.0,
                ..egui::style::ScrollStyle::solid()
            };
        });
        ctx.set_fonts(settings.skin.fonts());
        ctx.set_theme(settings.theme);
        let wake = ctx.clone();
        // Pictures made with it must not show, or keep, anything of the person's.
        let worker = if start.sample {
            Worker::idle()
        } else {
            Worker::start(
                env.clone(),
                env.data_dir().join("window"),
                settings.chosen(),
                settings.command_code,
                settings.refresh.map(Duration::from_secs),
                move || wake.request_repaint(),
            )
        };
        let wake = ctx.clone();
        let ask = if start.sample {
            vec![]
        } else {
            settings.ask.clone()
        };
        let asker = Asker::start(env.clone(), ask, worker.teller(), move || {
            wake.request_repaint();
        });
        let wake = ctx.clone();
        let dir = env.data_dir().join("window");
        let updates = Updates::new(dir, pending, move || wake.request_repaint());
        let (act, actions) = mpsc::channel();
        let (wake, send) = (ctx.clone(), act.clone());
        only.listen(move |request| {
            let _ = send.send(match request {
                only::Request::Show => Action::Show,
                only::Request::Quit => Action::Quit,
            });
            wake.request_repaint();
        });
        view::set_private(settings.private);
        #[cfg(any(windows, target_os = "macos"))]
        // A Mac allows it only on the main thread, where tests do not run.
        let tray = (!cfg!(test))
            .then(|| tray::create(ctx, act, settings.pet))
            .flatten();
        let mut living = hogs::Hogs::load(ctx);
        living.living.wear(ctx, &outfit::worn(&settings.wears));
        Self {
            env,
            settings,
            worker,
            news: None,
            asker,
            refused: vec![],
            key: String::new(),
            warned: vec![],
            note: String::new(),
            actions,
            updates,
            changelog: false,
            page: None,
            week: false,
            model_search: String::new(),
            found: None,
            folder_for: Tool::Claude,
            pen: pen::State::default(),
            badge_of: None,
            resets: Resets::default(),
            #[cfg(windows)]
            pet: None,
            large: None,
            wrapped: None,
            _only: only,
            nav: Nav {
                period: 0,
                group: Group::Tools,
                all: false,
                page: Page::Numbers,
                mini: false,
                new_version: false,
                close: false,
                life: Life::default(),
                private: false,
                hogs: living,
            },
            visible: true,
            search: String::new(),
            start,
            frames: 0,
            #[cfg(any(windows, target_os = "macos"))]
            tray,
            #[cfg(any(windows, target_os = "macos"))]
            in_tray: (None, tray::dark_taskbar()),
        }
    }

    /// Tells the icon by the clock, and shows a hidden window if there is a new
    /// warning and the person wants that.
    fn warn(&mut self, ctx: &egui::Context, news: &News) {
        #[cfg(any(windows, target_os = "macos"))]
        {
            let most = (view::for_tray(&news.limits), tray::dark_taskbar());
            if most != self.in_tray {
                if let Some((tray, _)) = &self.tray {
                    tray::show(tray, &most.0);
                }
                self.in_tray = most;
            }
        }
        let warnings = view::warnings(news, &self.settings);
        let new = warnings.iter().any(|w| !self.warned.contains(w));
        if new && self.settings.pop_up && !self.visible {
            self.set_visible(ctx, true);
        }
        self.warned = warnings;
        let now = Timestamp::now().as_millisecond();
        for reset in self.resets.follow(&news.limits, now) {
            self.write_log(&format!("{} {}", reset.title, reset.text));
            #[cfg(any(windows, target_os = "macos"))]
            if self.settings.tell_resets {
                let tray = self.tray.as_ref().map(|(tray, _)| tray);
                notify::show(tray, &reset.title, &reset.text);
            }
        }
    }

    /// Starts, stops or changes the pet above the taskbar.
    fn follow_pet(&mut self) {
        #[cfg(windows)]
        {
            if !self.settings.pet {
                self.pet = None;
                return;
            }
            let look = pet::Look {
                mood: self.nav.life.mood,
                // In steps, because each needs new pictures.
                wide: (self.nav.life.wide() * 20.0).round() / 20.0,
                worn: outfit::worn(&self.settings.wears),
            };
            match &self.pet {
                Some(pet) => pet.set(look),
                None => self.pet = pet_window::Pet::start(look),
            }
        }
    }

    fn set_pet(&mut self, on: bool) {
        self.settings.pet = on;
        self.save_settings();
        self.follow_pet();
        #[cfg(any(windows, target_os = "macos"))]
        if let Some((_, item)) = &self.tray {
            item.set_checked(on);
        }
    }

    fn change_outfit(&mut self, ctx: &egui::Context, key: &str) {
        outfit::toggle(&mut self.settings.wears, key);
        let worn = outfit::worn(&self.settings.wears);
        self.nav.hogs.living.wear(ctx, &worn);
        if let Some(large) = &mut self.large {
            large.living.wear(ctx, &worn);
        }
        self.save_settings();
        self.follow_pet();
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&settings_file(&self.env)) {
            self.note = format!("Could not save your choices: {e}");
        }
    }

    fn import(&mut self, file: &Path) {
        self.note = match tokhog_cursor::import(file, &self.env.data_dir().join("cursor")) {
            Ok(_) => {
                self.worker.look_now();
                "Cursor usage imported.".into()
            }
            Err(e) => format!("Not imported: {e}."),
        };
    }

    fn write_log(&self, line: &str) {
        let Some(path) = &self.start.log else { return };
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }

    fn set_visible(&mut self, ctx: &egui::Context, visible: bool) {
        self.visible = visible;
        self.worker.set_hidden(!visible);
        ctx.send_viewport_cmd(ViewportCommand::Visible(visible));
        if visible {
            // Otherwise a minimized one stays in the taskbar.
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }

    /// Where Close leaves a way back, it only hides the window.
    fn close(&mut self, ctx: &egui::Context) {
        if cfg!(target_os = "linux") {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            self.set_visible(ctx, false);
        }
    }

    /// Small pictures of the skins to choose from.
    fn skins(&mut self, ui: &mut egui::Ui, c: &Palette) {
        let before = (self.settings.skin, self.settings.theme);
        let dark = ui.visuals().dark_mode;
        const GAP: f32 = 7.0;
        let many = Skin::ALL.len() as f32;
        let wide = (ui.available_width() - 2.0 - GAP * (many - 1.0)) / many;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.add_space(1.0);
            for skin in Skin::ALL {
                let on = self.settings.skin == skin;
                ui.vertical(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(wide, 44.0), Sense::hover());
                    let p = skin.palette(dark);
                    let paint = ui.painter();
                    paint.rect_filled(rect, 5, p.bg);
                    let inside = rect.shrink(7.0);
                    let row = |y: f32, part: f32, color: Color32| {
                        let size = vec2(inside.width() * part, 6.0);
                        let at = inside.min + vec2(0.0, y);
                        paint.rect_filled(egui::Rect::from_min_size(at, size), 1, color);
                    };
                    row(0.0, 0.7, p.ink);
                    row(
                        12.0,
                        1.0,
                        if skin == Skin::Tiles {
                            look::rgb(0xF59A4A)
                        } else {
                            p.main
                        },
                    );
                    row(
                        24.0,
                        0.5,
                        if skin == Skin::Tiles {
                            look::rgb(0x6FC7B7)
                        } else {
                            p.hot
                        },
                    );
                    let line = if on { (2.5, c.main) } else { (1.0, c.soft) };
                    paint.rect_stroke(rect, 5, line, egui::StrokeKind::Outside);
                    if look::clicked(ui, rect, skin.name(), c.ink) {
                        self.settings.skin = skin;
                    }
                    ui.add_space(3.0);
                    let name = RichText::new(skin.name()).font(look::text(c.unit - 2.0));
                    ui.label(name.color(if on { c.ink } else { c.soft }));
                });
            }
        });
        ui.horizontal(|ui| {
            for (theme, name) in THEMES {
                ui.selectable_value(&mut self.settings.theme, theme, name);
            }
        });
        if before.0 != self.settings.skin {
            ui.ctx().set_fonts(self.settings.skin.fonts());
        }
        if before.1 != self.settings.theme {
            ui.ctx().set_theme(self.settings.theme);
        }
        if before != (self.settings.skin, self.settings.theme) {
            self.save_settings();
        }
    }

    fn limits(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Plan limits").heading());
        ui.label(
            RichText::new(
                "How much of your 5-hour and weekly limits is used. Checking uses no \
                 tokens and sends no chats.",
            )
            .small()
            .weak(),
        );
        for tool in CAN_ASK {
            let mut on = self.settings.ask.contains(&tool);
            let (name, how) = match tool {
                Tool::OpenCode => (
                    "Check my OpenCode Go limits",
                    "Asks OpenCode online, with a key from your account.",
                ),
                Tool::Codex => (
                    "Check my Codex limits more often",
                    "Codex already notes them when you use it. This also asks OpenAI.",
                ),
                _ => (
                    "Check my Claude limits",
                    "Asks Anthropic online, through Claude Code on this computer.",
                ),
            };
            let changed = ui.checkbox(&mut on, name).changed();
            ui.label(RichText::new(how).small().weak());
            if changed {
                self.settings.ask.retain(|t| *t != tool);
                self.refused.retain(|(t, _)| *t != tool);
                if on {
                    self.settings.ask.push(tool);
                }
                self.asker.set_tools(self.settings.ask.clone());
                if !on {
                    self.worker.forget_limits(tool);
                }
                self.save_settings();
            }
            if !on {
                continue;
            }
            let refused = self.refused.iter().find(|(t, _)| *t == tool);
            if let Some((_, e)) = refused {
                ui.label(
                    RichText::new(format!("Could not check: {e}."))
                        .small()
                        .weak(),
                );
            }
            let signed_out = matches!(refused, Some((_, tokhog_ask::Error::SignedOut)));
            if tool == Tool::Claude && signed_out {
                ui.label(
                    RichText::new(
                        "Being signed in to the Claude desktop app is not enough for this.",
                    )
                    .small()
                    .weak(),
                );
                ui.horizontal(|ui| {
                    if ui.button("Sign in to Claude").clicked()
                        && let Err(e) = tokhog_ask::claude_sign_in(&self.env)
                    {
                        self.note = format!("Could not start the sign-in: {e}.");
                    }
                    if ui.button("Try again").clicked() {
                        self.asker.set_tools(self.settings.ask.clone());
                    }
                });
            }
            if tool == Tool::OpenCode {
                self.opencode_key(ui);
            }
        }
        self.command_code(ui);
        ui.add_space(10.0);
    }

    fn command_code(&mut self, ui: &mut egui::Ui) {
        let plan = &mut self.settings.command_code;
        let before = *plan;
        ui.horizontal(|ui| {
            ui.label("My Command Code plan");
            egui::ComboBox::from_id_salt("plan")
                .selected_text(plan.map_or("None", |p| p.title()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(plan, None, "None");
                    for one in CommandCodePlan::ALL {
                        ui.selectable_value(plan, Some(one), one.title());
                    }
                });
        });
        let plan = *plan;
        ui.label(
            RichText::new(
                "Estimates your limits from what you used on this computer. Sends nothing online.",
            )
            .small()
            .weak(),
        );
        let counted = self.settings.chosen();
        let missing = [Tool::CommandCode, Tool::OpenCode]
            .into_iter()
            .find(|t| !counted.contains(t));
        if let (Some(_), Some(tool)) = (plan, missing) {
            let words = format!("Turn on {} below, or some use is missing.", tool.title());
            ui.label(RichText::new(words).small().weak());
        }
        if plan != before {
            self.worker.set_command_code(plan);
            self.save_settings();
        }
    }

    fn opencode_key(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.key)
                    .password(true)
                    .hint_text("OpenCode key")
                    .desired_width(150.0),
            );
            let mut done = None;
            if ui.button("Save").clicked() && !self.key.trim().is_empty() {
                done = Some(tokhog_ask::store_key(&self.key));
                self.key.clear();
            }
            if ui.button("Delete").clicked() {
                done = Some(tokhog_ask::forget_key());
                self.asker.set_tools(self.settings.ask.clone());
                self.worker.forget_limits(Tool::OpenCode);
            }
            match done {
                Some(Ok(())) => self.asker.set_tools(self.settings.ask.clone()),
                Some(Err(e)) => self.note = format!("The key was not changed: {e}."),
                None => {}
            }
        });
        ui.label(
            RichText::new("Kept in your system's password store.")
                .small()
                .weak(),
        );
    }

    fn budgets(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Budgets and warnings").heading());
        let mut changed = false;
        for (budget, name) in self.settings.budgets.iter_mut().zip(["a day", "a month"]) {
            ui.horizontal(|ui| {
                if view::is_private() {
                    ui.label(format!("{} {name}", view::HIDDEN));
                    return;
                }
                let mut dollars = budget.unwrap_or(0.0);
                let field = egui::DragValue::new(&mut dollars)
                    .range(0.0..=1e6)
                    .speed(0.5)
                    .fixed_decimals(2)
                    .prefix("$");
                if ui.add(field).changed() {
                    *budget = (dollars > 0.0).then_some(dollars);
                    changed = true;
                }
                ui.label(name);
                if budget.is_none() {
                    ui.label(RichText::new("off").small().weak());
                }
            });
        }
        changed |= ui
            .checkbox(
                &mut self.settings.pop_up,
                "Open this window when there is a new warning",
            )
            .changed();
        if cfg!(any(windows, target_os = "macos")) {
            changed |= ui
                .checkbox(
                    &mut self.settings.tell_resets,
                    "Tell me when a full limit has reset",
                )
                .changed();
        }
        if self.settings.budgets != [None; 2] {
            let words = "Use of models without a known price does not count here.";
            ui.label(RichText::new(words).small().weak());
        }
        if changed {
            self.save_settings();
        }
        ui.add_space(10.0);
    }

    fn numbers(&mut self, ui: &mut egui::Ui) {
        const REFRESH: [(Option<u64>, &str); 5] = [
            (None, "Automatic"),
            (Some(5), "Every 5 seconds"),
            (Some(30), "Every 30 seconds"),
            (Some(60), "Every minute"),
            (Some(300), "Every 5 minutes"),
        ];
        let before = (self.settings.decimals, self.settings.refresh);
        ui.horizontal(|ui| {
            ui.label("Decimals in prices");
            ui.spacing_mut().slider_width = 84.0;
            ui.add(egui::Slider::new(
                &mut self.settings.decimals,
                0..=MAX_DECIMALS,
            ));
        });
        let refresh = &mut self.settings.refresh;
        let name = REFRESH
            .iter()
            .find(|(seconds, _)| seconds == refresh)
            .map_or("Custom", |(_, name)| name);
        ui.horizontal(|ui| {
            ui.label("Update");
            egui::ComboBox::from_id_salt("refresh")
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (seconds, name) in REFRESH {
                        ui.selectable_value(refresh, seconds, name);
                    }
                });
        });
        if before.1 != self.settings.refresh {
            self.worker
                .set_refresh(self.settings.refresh.map(Duration::from_secs));
        }
        if before != (self.settings.decimals, self.settings.refresh) {
            self.save_settings();
        }
    }

    fn set_mini(&mut self, ctx: &egui::Context, mini: bool) {
        self.settings.mini = mini;
        self.save_settings();
        let size = if mini { more::MINI } else { WHOLE };
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size.into()));
    }

    fn more(&mut self, ui: &mut egui::Ui, c: &Palette) {
        dress(ui, c);
        let Some(news) = &self.news else {
            if self.start.sample {
                ui.label(NO_SAMPLE);
            }
            return;
        };
        if self.week {
            if ui.button("Back").clicked() {
                self.week = false;
            }
            ui.add_space(4.0);
            let Some(extras) = &news.extras else { return };
            more::week(ui, c, &extras.week, &self.nav.hogs.living);
            ui.add_space(6.0);
            let (copy, save) = copy_or_save(ui);
            if copy || save {
                let (skin, week, c) = (self.settings.skin, &extras.week, *c);
                let mut image = None;
                {
                    let draw = |ui: &mut egui::Ui, large: &hogs::Large, _| {
                        more::week(ui, &c, week, &large.living);
                    };
                    let worn = outfit::worn(&self.settings.wears);
                    let load = |ctx: &egui::Context| hogs::Large::for_pictures(ctx, &worn);
                    picture::render(skin.fonts(), more::WEEK, load, 0..1, draw, |_, i| {
                        image = Some(i);
                        true
                    });
                }
                self.note = share(ui.ctx(), "my-week.png", image, save);
            }
            ui.label(&self.note);
            return;
        }
        let done = scroll(ui, "more", |ui| {
            let done = more::page(
                ui,
                c,
                &self.nav.hogs,
                news,
                &mut self.settings,
                &mut self.model_search,
                &mut self.badge_of,
            );
            ui.label(&self.note);
            done
        });
        self.week = done.week;
        match done.badge {
            Some((badge, true)) => {
                if let Some(path) = picture::ask_where("tokhog-badge.svg", "svg") {
                    let result = std::fs::write(&path, badge.svg());
                    self.note = picture::told(result.map_err(|e| e.to_string()), &path);
                }
            }
            Some((badge, false)) => {
                ui.ctx().copy_text(badge.markdown());
                self.note = "Copied. Paste it in a README beside the saved badge.".into();
            }
            None => {}
        }
        if done.settings_changed {
            self.save_settings();
        }
        if done.model_changed {
            // `logic` notices the change and asks for the new sum.
            ui.ctx().request_repaint();
        }
    }

    /// Keeps the story of the days fresh while the page about the hog is open, and
    /// remembers the trophies seen when it closes.
    fn follow_hog_page(&mut self, ctx: &egui::Context) {
        let open = self.nav.page == Page::Hog && !self.settings.mini;
        if open == self.large.is_some() {
            return;
        }
        self.large = open.then(|| hogs::Large::for_page(ctx, &outfit::worn(&self.settings.wears)));
        self.worker.set_story(open);
        self.note.clear();
        if !open {
            self.pen = pen::State::default();
            self.wrapped = None;
            let story = self.news.as_ref().and_then(|n| n.story.clone());
            if let Some(story) = story {
                // Once won, always won: old logs may be gone by now.
                let kept = self.settings.trophies.get_or_insert_default();
                for trophy in trophies::all(&story).into_iter().filter(|t| t.won()) {
                    if !kept.iter().any(|k| k == trophy.key) {
                        kept.push(trophy.key.to_owned());
                    }
                }
                self.save_settings();
            }
        }
    }

    fn hog(&mut self, ui: &mut egui::Ui, c: &Palette) {
        dress(ui, c);
        if self.wrapped.is_some() {
            return self.wrapped(ui);
        }
        let Some(large) = &self.large else { return };
        if self.start.sample {
            ui.label(NO_SAMPLE);
            return;
        }
        let story = self.news.as_ref().and_then(|n| n.story.clone());
        let done = scroll(ui, "hog", |ui| {
            pen::page(
                ui,
                c,
                (&self.nav.hogs, large),
                &self.nav.life,
                story.as_deref(),
                &self.settings,
                &mut self.pen,
            )
        });
        if done.pet {
            self.set_pet(!self.settings.pet);
        }
        if let Some(key) = done.thing {
            self.change_outfit(ui.ctx(), key);
        }
        if done.wrapped
            && let Some(wrapped) = story.and_then(|s| Wrapped::new(&s))
        {
            let art = wrapped::Tools::load(ui.ctx(), &wrapped);
            self.wrapped = Some((wrapped, art, 0));
        }
    }

    fn wrapped(&mut self, ui: &mut egui::Ui) {
        let (Some((wrapped, tools, shown)), Some(large)) = (&mut self.wrapped, &self.large) else {
            return;
        };
        let mut back = false;
        ui.horizontal(|ui| {
            back = ui.button("Back").clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let last = wrapped::CARDS - 1;
                if ui
                    .add_enabled(*shown < last, egui::Button::new("Next"))
                    .clicked()
                {
                    *shown += 1;
                }
                ui.label(format!("{} of {}", *shown + 1, wrapped::CARDS));
                if ui
                    .add_enabled(*shown > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    *shown -= 1;
                }
            });
        });
        ui.add_space(4.0);
        let rect = look::band(ui, wrapped::high(ui.available_width()));
        wrapped::card(ui, rect, wrapped, (large, tools), *shown);
        ui.add_space(6.0);
        let fonts = self.settings.skin.fonts();
        let worn = outfit::worn(&self.settings.wears);
        let make = |numbers, take: &mut dyn FnMut(usize, egui::ColorImage) -> bool| {
            wrapped::pictures(fonts, wrapped, &worn, numbers, take)
        };
        let (copy, save) = copy_or_save(ui);
        let all = ui.button(format!("Save all {} pictures", wrapped::CARDS));
        if copy || save {
            let mut image = None;
            make(*shown..*shown + 1, &mut |_, i| {
                image = Some(i);
                true
            });
            self.note = share(ui.ctx(), &wrapped.file(*shown), image, save);
        } else if all.clicked()
            && let Some(folder) = picture::folder()
        {
            let mut wrong = None;
            make(0..wrapped::CARDS, &mut |number, image| {
                let written = picture::write(&folder.join(wrapped.file(number)), &image);
                wrong = written.err().map(|e| e.to_string());
                wrong.is_none()
            });
            self.note = match wrong {
                None if view::is_private() => "Saved.".into(),
                None => format!("Saved in {}.", folder.display()),
                Some(e) => format!("Not saved: {e}."),
            };
        }
        ui.label(&self.note);
        if back {
            self.wrapped = None;
            self.note.clear();
        }
    }

    fn set_updates(&mut self, on: bool) {
        self.settings.updates = Some(on);
        self.save_settings();
    }

    /// Shown once, before anything goes online.
    fn ask_about_updates(&mut self, ui: &mut egui::Ui, c: &Palette) {
        dress(ui, c);
        ui.add_space(20.0);
        ui.label(RichText::new("Look for updates?").heading());
        ui.add_space(6.0);
        ui.label(
            "At the start and once a day, Tokhog can ask GitHub for a new version. It sends \
             nothing about you or your usage, and installs nothing until you click.",
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("Yes, look for updates").clicked() {
                self.set_updates(true);
            }
            if ui.button("No").clicked() {
                self.set_updates(false);
            }
        });
        ui.add_space(12.0);
        ui.label(
            RichText::new("You can change this in Settings at any time.")
                .small()
                .weak(),
        );
    }

    fn about(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("About Tokhog").heading());
        ui.horizontal(|ui| {
            ui.label(format!("Tokhog {}", update::VERSION));
            if ui.button("What's new").clicked() {
                self.changelog = true;
            }
            let idle = matches!(self.updates.state, State::Said(_));
            if update::possible() && idle && ui.button("Look now").clicked() {
                self.updates.look();
            }
        });
        if update::possible() {
            let words = match &self.updates.state {
                State::Said(words) => words.clone(),
                State::Looking => "Looking...".into(),
                State::Found(r) | State::Installing(r) | State::Started(r) => {
                    format!("Version {} is out.", r.version)
                }
            };
            if !words.is_empty() {
                ui.label(words);
            }
            let mut on = self.settings.updates == Some(true);
            if ui
                .checkbox(&mut on, "Look for new versions at the start and once a day")
                .changed()
            {
                self.set_updates(on);
            }
            ui.label(
                RichText::new("Asks GitHub. Sends nothing about you or your usage.")
                    .small()
                    .weak(),
            );
        }
        ui.label(RichText::new(OWNERS).small().weak());
        ui.add_space(10.0);
    }

    fn changelog(&mut self, ui: &mut egui::Ui, c: &Palette) {
        dress(ui, c);
        if ui.button("Back to settings").clicked() {
            self.changelog = false;
        }
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let found = match &self.updates.state {
                    State::Found(r) => Some((r.clone(), "")),
                    State::Installing(r) => Some((r.clone(), "Downloading and checking...")),
                    State::Started(r) => Some((r.clone(), "Starting the new version...")),
                    State::Said(words) => {
                        if !words.is_empty() {
                            ui.label(words);
                            ui.add_space(8.0);
                        }
                        None
                    }
                    State::Looking => None,
                };
                if let Some((release, doing)) = found {
                    ui.label(
                        RichText::new(format!("Version {} is out", release.version)).heading(),
                    );
                    if !doing.is_empty() {
                        ui.label(doing);
                    } else if update::can_install(&release) {
                        if ui.button("Update now").clicked() {
                            self.updates.install();
                        }
                        ui.label(
                            RichText::new("Tokhog closes and opens again as the new version.")
                                .small()
                                .weak(),
                        );
                    } else if ui.button("Open the download page").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&release.page));
                    }
                    ui.add_space(4.0);
                    notes(ui, &release.notes);
                    ui.add_space(12.0);
                    ui.label(format!("You have {}. What it brought:", update::VERSION));
                }
                notes(ui, update::CHANGELOG);
            });
    }

    /// Folders beside the usual ones, for logs kept elsewhere and other profiles.
    fn folders(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("More folders").heading());
        if self.start.sample {
            ui.label(NO_SAMPLE);
            ui.add_space(10.0);
            return;
        }
        let how = "For logs that a tool keeps in another place, or a second profile. \
                   Choose the folder of the tool, such as .codex-work.";
        ui.label(RichText::new(how).small().weak());
        let mut result = None;
        for (tool, folder) in &self.env.folders.clone() {
            ui.horizontal(|ui| {
                if ui.button("Remove").clicked() {
                    result = Some(self.env.remove_folder(*tool, folder));
                }
                let folder = view::folder(folder, &self.env);
                // Its end can be read by pointing at it.
                ui.add(egui::Label::new(format!("{}: {folder}", tool.title())).truncate());
            });
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("folder for")
                .selected_text(self.folder_for.title())
                .show_ui(ui, |ui| {
                    // Cursor's numbers come from a file or a key.
                    for tool in Tool::ALL.into_iter().filter(|t| *t != Tool::Cursor) {
                        ui.selectable_value(&mut self.folder_for, tool, tool.title());
                    }
                });
            if ui.button("Add folder").clicked()
                && let Some(folder) = picture::folder()
            {
                result = Some(self.env.add_folder(self.folder_for, &folder));
            }
        });
        match result {
            Some(Ok(())) => {
                self.note.clear();
                self.found = None;
                self.worker.set_folders(self.env.clone());
            }
            Some(Err(e)) => self.note = format!("Not changed: {e}."),
            None => {}
        }
        ui.add_space(10.0);
    }

    fn settings(&mut self, ui: &mut egui::Ui, c: &Palette) {
        dress(ui, c);
        if !self.note.is_empty() {
            ui.label(&self.note);
            ui.add_space(6.0);
        }
        let mut chosen = false;
        scroll(ui, "settings", |ui| {
            // The edge of the chosen skin.
            ui.add_space(3.0);
            self.skins(ui, c);
            ui.add_space(6.0);
            if ui
                .checkbox(&mut self.settings.on_top, "Keep on top of other windows")
                .changed()
            {
                let level = level(self.settings.on_top);
                ui.ctx()
                    .send_viewport_cmd(ViewportCommand::WindowLevel(level));
                self.save_settings();
            }
            self.numbers(ui);
            ui.add_space(10.0);
            self.budgets(ui);
            self.limits(ui);
            self.about(ui);
            ui.label(RichText::new("Tools to count").heading());
            ui.label(
                RichText::new("Read from this computer, no sign-in needed.")
                    .small()
                    .weak(),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Find a tool")
                    .desired_width(f32::INFINITY),
            );
            let find = self.search.trim().to_lowercase();
            let env = &self.env;
            let ctx = ui.ctx();
            let found = self
                .found
                .get_or_insert_with(|| look_for_folders(env, ctx))
                .get();
            for (tool, on) in &mut self.settings.tools {
                if tool.title().to_lowercase().contains(&find) {
                    chosen |= ui.checkbox(on, tool.title()).changed();
                    let news = self.news.as_ref().filter(|_| *on);
                    if let (Some(news), Some(found)) = (news, found) {
                        let words = view::found(*tool, env, found.contains(tool), news);
                        ui.label(RichText::new(words).small().weak());
                    }
                }
            }
            ui.add_space(10.0);
            self.folders(ui);
            ui.label(RichText::new("Cursor").heading());
            let how = "Export the usage file (CSV) from Cursor's dashboard, then drop it on \
                       this window.";
            ui.label(RichText::new(how).small().weak());
            #[cfg(any(windows, target_os = "macos"))]
            if ui.button("Import usage file").clicked()
                && let Some(file) = rfd::FileDialog::new()
                    .add_filter("Usage file", &["csv"])
                    .pick_file()
            {
                self.import(&file);
            }
            ui.add_space(10.0);
            if ui.button("Quit").clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
            ui.add_space(10.0);
        });
        if chosen {
            self.save_settings();
            self.worker.set_tools(self.settings.chosen());
        }
    }
}

/// Which tools have a folder for logs. A folder on another computer can take long to
/// answer, so this does not wait for it.
fn look_for_folders(env: &Env, ctx: &egui::Context) -> Arc<OnceLock<Vec<Tool>>> {
    let found = Arc::new(OnceLock::new());
    let (tell, env, ctx) = (found.clone(), env.clone(), ctx.clone());
    std::thread::spawn(move || {
        let has_folder = |t: &Tool| t.roots(&env).iter().any(|r| r.is_dir());
        let _ = tell.set(Tool::ALL.into_iter().filter(has_folder).collect());
        ctx.request_repaint();
    });
    found
}

impl shell::App for App {
    /// Runs on every wake-up, also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context) {
        while let Ok(news) = self.worker.news.try_recv() {
            self.write_log(&format!(
                "totals at {} ms, reading took {} ms",
                self.start.at.elapsed().as_millis(),
                news.took.as_millis()
            ));
            self.warn(ctx, &news);
            self.nav.life.follow(&news);
            let all = |n: &News| n.snapshot.all.total;
            if self.news.as_ref().is_some_and(|old| all(old) != all(&news)) {
                self.asker.used();
            }
            self.news = Some(news);
            self.follow_pet();
        }
        while let Ok((tool, result)) = self.asker.results.try_recv() {
            self.refused.retain(|(t, _)| *t != tool);
            if let Err(e) = result {
                self.refused.push((tool, e));
            }
        }
        if self.updates.follow() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let looks = self.settings.updates == Some(true) && !self.start.sample;
        if looks && update::possible() && self.updates.is_due() {
            self.updates.look();
            ctx.request_repaint_after(update::EVERY);
        }
        self.nav.new_version = self.updates.unseen;
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            // The answer is shown there. First, as a new page clears what the last one said.
            self.nav.page = Page::Settings;
            self.changelog = false;
        }
        let page = (self.nav.page == Page::More).then(|| self.settings.what_if.clone());
        if page != self.page {
            self.worker.set_extras(page.clone());
            self.page = page;
            self.note.clear();
        }
        self.week &= self.nav.page == Page::More;
        if self.nav.page != Page::Settings {
            self.found = None;
        }
        self.follow_hog_page(ctx);
        if std::mem::take(&mut self.nav.private) {
            self.settings.private = !self.settings.private;
            view::set_private(self.settings.private);
            // It may tell where something was saved.
            self.note.clear();
            self.save_settings();
        }
        for dropped in dropped {
            self.import(dropped.path());
        }
        while let Ok(action) = self.actions.try_recv() {
            match action {
                Action::Show => self.set_visible(ctx, true),
                Action::Toggle => self.set_visible(ctx, !self.visible),
                Action::Pet => self.set_pet(!self.settings.pet),
                Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        self.frames += 1;
        if self.frames == 1 {
            update::started(&self.env.data_dir().join("window"));
            self.write_log(&format!(
                "first frame after {} ms",
                self.start.at.elapsed().as_millis()
            ));
        }
        let c = self.settings.skin.palette(ui.visuals().dark_mode);
        let all = ui.max_rect();
        if self.settings.mini {
            // Paper on a desk is the one skin whose text is not on `bg`.
            let back = if self.settings.skin == Skin::Receipt {
                c.panel
            } else {
                c.bg
            };
            if more::mini(
                ui,
                (&c, back),
                self.news.as_ref(),
                &self.nav,
                self.settings.decimals,
            ) {
                self.set_mini(ui.ctx(), false);
            }
            return;
        }
        // The window has no title bar, so any empty place moves it.
        let empty = ui.interact(all, ui.scope_id().with("move"), Sense::drag());
        if empty.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        let asks = update::possible() && self.settings.updates.is_none() && !self.start.sample;
        self.changelog &= self.nav.page == Page::Settings;
        if self.nav.page != Page::Numbers || asks {
            let sheet = skins::sheet(ui, self.settings.skin, &c);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(sheet));
            let ui = &mut ui;
            ui.shrink_clip_rect(sheet);
            ui.spacing_mut().item_spacing.y = 0.0;
            skins::top(ui, &c, &mut self.nav);
            ui.spacing_mut().item_spacing.y = 5.0;
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 16,
                    right: 8,
                    top: 4,
                    bottom: 0,
                })
                .show(ui, |ui| {
                    if self.nav.page == Page::Settings && self.updates.unseen {
                        self.updates.unseen = false;
                        self.changelog = true;
                    }
                    if asks {
                        self.ask_about_updates(ui, &c);
                    } else if self.nav.page == Page::More {
                        self.more(ui, &c);
                    } else if self.nav.page == Page::Hog {
                        self.hog(ui, &c);
                    } else if self.changelog {
                        self.changelog(ui, &c);
                    } else {
                        self.settings(ui, &c);
                    }
                });
        } else {
            let view = match &self.news {
                _ if self.start.sample => Some(view::sample(self.settings.decimals, &self.nav)),
                Some(news) => Some(View::new(news, &self.settings, &self.nav)),
                None => None,
            };
            match view {
                Some(view) => skins::draw(ui, self.settings.skin, &c, &view, &mut self.nav),
                None => {
                    ui.painter().rect_filled(all, 0, c.bg);
                }
            }
        }
        if std::mem::take(&mut self.nav.mini) {
            self.set_mini(ui.ctx(), true);
        }
        if std::mem::take(&mut self.nav.close) {
            self.close(&ui.ctx().clone());
        }
        if self.start.log.is_some() {
            self.write_log(&format!(
                "frame {} at {} ms",
                self.frames,
                self.start.at.elapsed().as_millis()
            ));
        }
    }
}

fn copy_or_save(ui: &mut egui::Ui) -> (bool, bool) {
    ui.horizontal(|ui| {
        let copy = ui.button("Copy picture").clicked();
        (copy, ui.button("Save picture").clicked())
    })
    .inner
}

/// Copies or saves a picture, and tells how it went.
fn share(ctx: &egui::Context, name: &str, image: Option<egui::ColorImage>, save: bool) -> String {
    match image {
        Some(image) if save => picture::save(name, &image),
        Some(image) => {
            ctx.copy_image(image);
            "Copied. Paste it anywhere.".into()
        }
        None => String::new(),
    }
}

/// The little Markdown that a changelog needs.
fn notes(ui: &mut egui::Ui, text: &str) {
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with("# ")) {
        let plain = line.replace("**", "").replace('`', "");
        if let Some(title) = plain.strip_prefix("##") {
            ui.add_space(8.0);
            ui.label(RichText::new(title.trim_start_matches('#').trim()).heading());
        } else if let Some(item) = plain.strip_prefix("- ").or(plain.strip_prefix("* ")) {
            ui.horizontal_top(|ui| {
                ui.label("\u{2022}");
                ui.add(egui::Label::new(item).wrap());
            });
        } else if !plain.is_empty() {
            ui.label(plain);
        }
    }
}

/// A page that scrolls. Each remembers its own place, by its `name`.
fn scroll<T>(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui) -> T) -> T {
    egui::ScrollArea::vertical()
        .id_salt(name)
        .auto_shrink(false)
        .show(ui, add)
        .inner
}

/// Gives egui's own controls the letters and colours of the skin.
fn dress(ui: &mut egui::Ui, c: &Palette) {
    use egui::TextStyle::{Body, Button, Heading, Small};
    let styles = &mut ui.style_mut().text_styles;
    styles.insert(Body, look::text(c.unit));
    styles.insert(Button, look::text(c.unit));
    styles.insert(Small, look::text(c.unit - 1.5));
    styles.insert(Heading, look::bold(c.unit + 1.5));
    let v = ui.visuals_mut();
    v.widgets.noninteractive.fg_stroke.color = c.ink;
    v.weak_text_color = Some(c.soft);
    v.extreme_bg_color = c.track;
    v.selection.bg_fill = c.main;
    v.selection.stroke.color = c.on_main;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_fill = c.track;
        w.weak_bg_fill = c.track;
        w.fg_stroke.color = c.ink;
    }
}
