//! The whole window without a screen: what it says and where.

use std::fs;

use super::*;
use egui::{Event, Pos2, RawInput, Rect, ViewportId, pos2};
use tokhog_core::{Forecast, Limit, Window};

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err(String::new())
    }
}

struct Screen {
    app: App,
    ctx: egui::Context,
    time: f64,
    home: tempfile::TempDir,
    /// What can be seen, and where.
    texts: Vec<(Rect, String)>,
}

fn texts(shape: &egui::Shape, clip: Rect, found: &mut Vec<(Rect, String)>) {
    match shape {
        egui::Shape::Vec(list) => list.iter().for_each(|s| texts(s, clip, found)),
        egui::Shape::Text(text) => {
            let place = text.visual_bounding_rect();
            if place.intersects(clip) {
                let rows: Vec<String> = text.galley.rows.iter().map(|r| r.text()).collect();
                found.push((place, rows.join(" ")));
            }
        }
        _ => {}
    }
}

fn line(id: &str, at: &str) -> String {
    format!(
        r#"{{"type":"assistant","uuid":"{id}","sessionId":"s","cwd":"/w/shop","timestamp":"{at}","requestId":"r{id}","message":{{"id":"m{id}","type":"message","role":"assistant","model":"claude-sonnet-5-6","content":[],"usage":{{"input_tokens":20000,"output_tokens":60000,"cache_read_input_tokens":4000000,"cache_creation_input_tokens":0}}}}}}"#
    ) + "\n"
}

impl Screen {
    fn new(sample: bool, change: impl FnOnce(&mut Settings, &mut Env)) -> Self {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("s.jsonl"), line("a", "2026-12-01T10:00:00Z")).unwrap();
        let data = home.path().join("data").display().to_string();
        let vars = ["XDG_DATA_HOME", "LOCALAPPDATA"].map(|v| (v.to_owned(), data.clone()));
        let mut env = Env {
            home: home.path().into(),
            vars: vars.into(),
            folders: vec![],
            removed: vec![],
        };
        let mut settings = Settings {
            updates: Some(false),
            ..Settings::default()
        };
        change(&mut settings, &mut env);
        let only = only::start(&env.data_dir().join("window")).unwrap();
        let ctx = egui::Context::default();
        let start = Start {
            at: Instant::now(),
            log: None,
            sample,
        };
        let app = App::new(&ctx, start, env, settings, only, Arc::default());
        let mut screen = Self {
            app,
            ctx,
            time: 0.0,
            home,
            texts: vec![],
        };
        if !sample {
            let begin = Instant::now();
            while (screen.app.news.as_ref()).is_none_or(|n| n.reading.is_some()) {
                assert!(begin.elapsed() < Duration::from_secs(30));
                std::thread::sleep(Duration::from_millis(10));
                screen.frame(vec![], vec![]);
            }
        }
        screen.settle();
        screen
    }

    fn frame(&mut self, events: Vec<Event>, dropped: Vec<PathBuf>) {
        self.time += 0.1;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WHOLE.into())),
            time: Some(self.time),
            events,
            focused: true,
            max_texture_side: Some(8192),
            ..RawInput::default()
        };
        input.dropped_files = (dropped.into_iter())
            .map(|p| Arc::new(Dropped(p)) as egui::DroppedFileHandle)
            .collect();
        input.viewports.entry(ViewportId::ROOT).or_default();
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| {
            shell::App::logic(app, ui.ctx());
            shell::App::ui(app, ui);
        });
        out.textures_delta.clear();
        self.texts.clear();
        for s in &out.shapes {
            texts(&s.shape, s.clip_rect, &mut self.texts);
        }
    }

    fn settle(&mut self) {
        (0..4).for_each(|_| self.frame(vec![], vec![]));
    }

    fn open(&mut self, page: Page) {
        self.app.nav.page = page;
        self.settle();
    }

    fn scroll(&mut self) {
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -300.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        let at = Event::PointerMoved(pos2(170.0, 400.0));
        self.frame(vec![at, wheel], vec![]);
        (0..12).for_each(|_| self.frame(vec![], vec![]));
    }

    fn all(&self) -> String {
        let words: Vec<&str> = self.texts.iter().map(|t| t.1.as_str()).collect();
        words.join("|")
    }

    /// Everything on the page, from top to bottom.
    fn whole(&mut self) -> String {
        let mut all = self.all();
        for _ in 0..9 {
            self.scroll();
            all += &self.all();
        }
        all
    }

    /// Shows these limits, without a worker that would replace them.
    fn limits(&mut self, limits: Vec<Limit>) {
        self.app.worker = Worker::idle();
        self.app.news.as_mut().unwrap().limits = limits;
        self.settle();
    }
}

const HOUR: i64 = 3_600_000;

fn limit(name: Option<&str>, window: Window, hours: i64, forecast: Forecast) -> Limit {
    let now = Timestamp::now().as_millisecond();
    Limit {
        tool: Tool::Codex,
        plan: None,
        name: name.map(str::to_owned),
        window,
        used_percent: 12.0,
        began_at: Some(now - 9 * HOUR),
        resets_at: Some(now + hours * HOUR),
        seen_at: now,
        forecast,
    }
}

#[test]
fn a_file_dropped_on_another_page_is_answered() {
    let mut screen = Screen::new(false, |_, _| {});
    let file = screen.home.path().join("x.csv");
    fs::write(&file, "nonsense").unwrap();
    for page in [Page::More, Page::Hog, Page::Numbers, Page::Settings] {
        screen.open(page);
        screen.frame(vec![], vec![file.clone()]);
        screen.settle();
        assert!(screen.all().contains("Not imported"), "{}", screen.all());
    }
}

#[test]
fn private_mode_hides_the_persons_folders() {
    for private in [false, true] {
        let mut screen = Screen::new(false, |s, env| {
            s.private = private;
            let folder = env.home.join("clients/Acme/.claude");
            env.folders.push((Tool::Claude, folder));
        });
        screen.open(Page::Settings);
        assert_eq!(screen.whole().contains("Acme"), !private);
    }
}

#[test]
fn made_up_numbers_come_without_the_persons_folders() {
    let mut screen = Screen::new(true, |_, env| {
        env.folders.push((Tool::Claude, "/srv/clients/Acme".into()));
    });
    screen.open(Page::Settings);
    assert!(!screen.whole().contains("Acme"));
}

#[test]
fn the_board_shows_whole_dates_and_names() {
    let mut screen = Screen::new(false, |s, _| s.skin = look::Skin::Board);
    let now = Timestamp::now().as_millisecond();
    let out = Forecast::RunsOut(now + 14 * 24 * HOUR);
    screen.limits(vec![limit(None, Window::Month, 21 * 24, out)]);
    let day = jiff::Zoned::now().saturating_add(jiff::Span::new().days(14));
    let words = day.strftime("OUT%-d%b").to_string().to_uppercase();
    let shown = screen.all().replace('|', "");
    let after = shown.split(&words).nth(1);
    // With the whole time or none, not a part of it.
    let is_cut = after.is_none_or(|s| s.starts_with(|c: char| c.is_ascii_digit()));
    assert!(!is_cut, "{shown}");

    let name = Some("GPT-5.3-Codex-Spark");
    screen.limits(vec![limit(name, Window::FiveHour, 4, Forecast::Lasts)]);
    let shown = screen.all().replace('|', "");
    assert!(shown.contains("SPARK5H12%"), "{shown}");
}

#[test]
fn a_long_name_of_a_limit_leaves_room_for_its_end() {
    let mut screen = Screen::new(false, |s, _| s.skin = look::Skin::Headline);
    let name = Some("GPT-5.3-Codex-Spark");
    screen.limits(vec![limit(name, Window::FiveHour, 4, Forecast::Lasts)]);
    let find = |words: &str| {
        let found = screen.texts.iter().find(|t| t.1.contains(words));
        found
            .unwrap_or_else(|| panic!("{words}: {}", screen.all()))
            .0
    };
    let (name, end) = (find("Codex, GPT"), find("resets in 4 h"));
    assert!(name.right() < end.left(), "{name} {end}");
}

#[test]
fn no_words_of_the_year_lie_over_others() {
    let day = |i: i8| trophies::tests::day(jiff::civil::date(2026, 11, i), Tool::Claude, 1000, 23);
    let mut story = tokhog_core::Story {
        days: (1..6).map(day).collect(),
        years: vec![tokhog_core::StoryYear {
            year: 2026,
            models: vec![("a/x".into(), 3000)],
            sessions: 2,
        }],
    };
    for totals in story.days.iter_mut().map(|d| &mut d.totals) {
        totals.unpriced_tokens = totals.tokens.total() / 2;
        totals.cache_saved = 1234.5;
        totals.cost = 6789.0;
    }
    let wrapped = Wrapped::new(&story).unwrap();
    let ctx = egui::Context::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WHOLE.into())),
        max_texture_side: Some(8192),
        ..RawInput::default()
    };
    ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
    let large = hogs::Large::for_page(&ctx, &outfit::worn(&[]));
    let tools = wrapped::Tools::load(&ctx, &wrapped);
    for number in 0..wrapped::CARDS {
        let mut out = ctx.run_ui(input.clone(), |ui| {
            let rect = look::band(ui, wrapped::high(ui.available_width()));
            wrapped::card(ui, rect, &wrapped, (&large, &tools), number);
        });
        out.textures_delta.clear();
        let mut found = vec![];
        for s in &out.shapes {
            texts(&s.shape, s.clip_rect, &mut found);
        }
        for (i, a) in found.iter().enumerate() {
            for b in &found[i + 1..] {
                // Letters rarely fill the height of their line.
                let (a_in, b_in) = (a.0.shrink(2.0), b.0.shrink(2.0));
                assert!(!a_in.intersects(b_in), "card {number}: {a:?} {b:?}");
            }
        }
    }
}
