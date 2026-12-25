//! A window that stays open must show what a new one would.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use common::Home;
use rusqlite::Connection;
use tokhog_core::*;

const LONG: Duration = Duration::from_secs(60);
const TOOLS: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::OpenCode];

/// The same always, so that a failure can be repeated.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

fn close(a: Option<f64>, b: Option<f64>) -> bool {
    a.is_none() == b.is_none() && (a.unwrap_or(0.0) - b.unwrap_or(0.0)).abs() < 1e-9
}

fn same_usage(a: &Usage, b: &Usage) -> bool {
    let plain = |u: &Usage| Usage { cost_usd: None, cache_saved_usd: None, ..*u };
    plain(a) == plain(b) && close(a.cost_usd, b.cost_usd) && close(a.cache_saved_usd, b.cache_saved_usd)
}

fn same_rows<K: PartialEq + std::fmt::Debug>(a: &[(K, Usage)], b: &[(K, Usage)]) {
    assert_eq!(a.len(), b.len(), "{a:?} {b:?}");
    for (key, usage) in a {
        let other = b.iter().find(|r| r.0 == *key).unwrap_or_else(|| panic!("{key:?}"));
        assert!(same_usage(usage, &other.1), "{key:?} {usage:?} {:?}", other.1);
    }
}

fn check(live: &mut Live, home: &Home, now: i64) {
    let day = jiff::Timestamp::from_millisecond(now).unwrap().to_zoned(jiff::tz::TimeZone::UTC);
    let mut fresh = Live::open_in(home.env(), home.path("nothing/cache.bin").parent().unwrap().to_owned(), TOOLS.to_vec());
    fresh.refresh();
    let (a, b) = (live.snapshot_at(&day), fresh.snapshot_at(&day));
    for (a, b) in [(&a.today, &b.today), (&a.month, &b.month), (&a.all, &b.all)] {
        assert!(same_usage(&a.total, &b.total), "{:?} {:?}", a.total, b.total);
        same_rows(&a.by_tool, &b.by_tool);
        same_rows(&a.by_model, &b.by_model);
        same_rows(&a.by_provider, &b.by_provider);
        same_rows(&a.by_project, &b.by_project);
    }
    let within = Duration::from_secs(3 * 24 * 3600);
    let (a, b) = (live.sessions_at(within, now), fresh.sessions_at(within, now));
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(&b) {
        assert_eq!((&a.id, &a.project, &a.model, a.first, a.last), (&b.id, &b.project, &b.model, b.first, b.last));
        assert!(same_usage(&a.total, &b.total));
    }
}

#[test]
fn an_open_window_agrees_with_a_new_one() {
    let home = Home::new();
    let start: i64 = 1_796_000_000_000;
    let mut dice = Dice(7);
    let database = home.path(".local/share/opencode/opencode.db");
    let db = Connection::open(&database).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = wal;
         CREATE TABLE session (id TEXT PRIMARY KEY, directory TEXT);
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
    )
    .unwrap();
    let data = home.path("data/x").parent().unwrap().to_owned();
    let mut live = Live::open_in(home.env(), data, TOOLS.to_vec());
    live.refresh();
    let mut rows = 0;
    let mut was_deleted = false;
    for round in 0..400i64 {
        let mut at = start + round * 1_800_000;
        let mut changed: Vec<PathBuf> = vec![];
        for _ in 0..=dice.roll(3) {
            at += 1; // So that one model is the last.
            let output = dice.roll(5000);
            if dice.roll(2) == 0 {
                // Also the same answer again with more tokens, in the same file
                // or as a copy in another.
                let (session, message) = (dice.roll(4 + round as u64 / 10), dice.roll(150 + round as u64 * 4));
                let side = dice.roll(4) == 0;
                let model = ["claude-opus-5-6", "claude-sonnet-5-6", "never-heard-of"][dice.roll(3) as usize];
                let path = home.path(&format!(".claude/projects/p/{session}.jsonl"));
                let mut line = serde_json::json!({
                    "type": "assistant", "sessionId": format!("s{}", session / 2), "cwd": format!("/work/{}", session / 2),
                    "isSidechain": side, "requestId": format!("r{message}"),
                    "timestamp": jiff::Timestamp::from_millisecond(at).unwrap().to_string(),
                    "message": {"id": format!("m{message}"), "model": model,
                                "usage": {"input_tokens": 10, "output_tokens": output, "cache_read_input_tokens": 500}},
                })
                .to_string();
                line.push('\n');
                let old = fs::read_to_string(&path).unwrap_or_default();
                fs::write(&path, old + &line).unwrap();
                changed.push(path);
            } else {
                // A new row, or an older one that went on.
                let id = if rows == 0 || dice.roll(3) > 0 { rows += 1; rows } else { 1 + dice.roll(rows) };
                let session = format!("ses_{}", id / 20);
                db.execute("INSERT OR IGNORE INTO session VALUES (?1, ?2)", [&session, &format!("/code/{}", id / 60)]).unwrap();
                let provider = ["anthropic", "commandcode"][id as usize % 2];
                let message = serde_json::json!({
                    "role": "assistant", "modelID": "claude-sonnet-5-6", "providerID": provider,
                    "tokens": {"input": output, "output": output * 2, "reasoning": 1, "cache": {"read": 7, "write": 9}},
                })
                .to_string();
                db.execute(
                    "INSERT INTO message VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (id) DO UPDATE SET data = excluded.data, time_updated = excluded.time_updated",
                    rusqlite::params![format!("msg_{id}"), session, start + id as i64 * 60_000, at, message],
                )
                .unwrap();
                changed.push(home.path(".local/share/opencode/opencode.db-wal"));
            }
        }
        if dice.roll(100) == 0 {
            let path = home.path(".claude/projects/p/0.jsonl");
            let _ = fs::remove_file(&path);
            changed.push(path);
            was_deleted = true;
        }
        let progress = match dice.roll(5) {
            0 => live.step(LONG),
            _ => live.step_for(&changed, LONG),
        };
        assert!(progress.finished, "{round} {:?}", progress.errors);
        if std::mem::take(&mut was_deleted) {
            // A new window knows what is gone only from the file for that.
            live.save().unwrap();
        }
        check(&mut live, &home, at);
        if dice.roll(10) == 0 {
            // Closed and opened again.
            live.save().unwrap();
            live = Live::open_in(home.env(), home.path("data/x").parent().unwrap().to_owned(), TOOLS.to_vec());
        }
    }
}

#[test]
fn a_look_at_changed_files_finds_new_ones_too() {
    let home = Home::new();
    home.write(".claude/projects/p/a.jsonl", "");
    let mut live = Live::open_in(home.env(), home.path("data/x").parent().unwrap().to_owned(), vec![Tool::Claude]);
    live.refresh();
    let line = r#"{"type":"assistant","sessionId":"s","requestId":"r","timestamp":"2026-12-01T10:00:00Z","message":{"id":"m","model":"claude-opus-5-6","usage":{"input_tokens":3,"output_tokens":4}}}"#;
    home.write(".claude/projects/p/b.jsonl", format!("{line}\n"));
    assert!(!live.step_for(&[], LONG).changed);
    assert!(!live.step_for(&[home.path(".claude/projects/p/notes.txt")], LONG).changed);
    assert!(live.step_for(&[home.path(".claude/projects/p/b.jsonl")], LONG).changed);
    assert_eq!(live.snapshot().all.total.output, 4);
    // Read without a look at everything, which would find the other one too.
    home.write(".claude/projects/p/c.jsonl", format!("{}\n", line.replace("\"r\"", "\"r2\"")));
    home.write(".claude/projects/p/d.jsonl", format!("{}\n", line.replace("\"r\"", "\"r3\"")));
    assert!(live.step_for(&[home.path(".claude/projects/p/c.jsonl")], LONG).changed);
    assert_eq!(live.snapshot().all.total.output, 8);
    // One that another log has already counts once.
    home.write(".claude/projects/p/e.jsonl", format!("{line}\n"));
    live.step_for(&[home.path(".claude/projects/p/e.jsonl")], LONG);
    assert_eq!(live.snapshot().all.total.output, 8);
    live.step(LONG);
    assert_eq!(live.snapshot().all.total.output, 12);
}

#[cfg(unix)]
#[test]
fn a_new_log_behind_a_link_to_a_folder_is_left_out() {
    let home = Home::new();
    home.write(".claude/projects/p/a.jsonl", "");
    let elsewhere = home.path("elsewhere/x").parent().unwrap().to_owned();
    std::os::unix::fs::symlink(&elsewhere, home.path(".claude/projects/link")).unwrap();
    let mut live = Live::open_in(home.env(), home.path("data/x").parent().unwrap().to_owned(), vec![Tool::Claude]);
    live.refresh();
    let line = r#"{"type":"assistant","sessionId":"s","requestId":"r","timestamp":"2026-12-01T10:00:00Z","message":{"id":"m","model":"claude-opus-5-6","usage":{"input_tokens":3,"output_tokens":4}}}"#;
    let log = home.path(".claude/projects/link/b.jsonl");
    fs::write(&log, format!("{line}\n")).unwrap();
    live.step_for(&[log], LONG);
    assert_eq!(live.snapshot().all.total.output, 0);
}

#[test]
fn logs_that_a_tool_may_have_open_are_known() {
    let home = Home::new();
    home.write(".claude/projects/p/new.jsonl", "");
    home.write(".claude/projects/p/old.jsonl", "");
    let day_ago = std::time::SystemTime::now() - Duration::from_secs(24 * 3600);
    let old = fs::OpenOptions::new().append(true).open(home.path(".claude/projects/p/old.jsonl")).unwrap();
    old.set_modified(day_ago).unwrap();
    let database = home.path(".local/share/opencode/opencode.db");
    Connection::open(&database).unwrap().execute_batch("CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);").unwrap();
    fs::OpenOptions::new().append(true).open(&database).unwrap().set_modified(day_ago).unwrap();
    let mut live = Live::open_in(home.env(), home.path("data/x").parent().unwrap().to_owned(), TOOLS.to_vec());
    live.refresh();
    let mut open = live.maybe_open();
    open.sort();
    assert_eq!(open, [home.path(".claude/projects/p/new.jsonl"), database]);
}

#[test]
fn command_codes_limits_are_estimated_from_opencode_too() {
    let home = Home::new();
    let db = Connection::open(home.path(".local/share/opencode/opencode.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
    )
    .unwrap();
    let now = jiff::Timestamp::now().as_millisecond();
    let hour = 3_600_000;
    let add = |id: i64, provider: &str, at: i64| {
        let data = serde_json::json!({
            "role": "assistant", "modelID": "claude-opus-5-6", "providerID": provider,
            // $2 at $20 a million.
            "tokens": {"input": 0, "output": 100_000, "reasoning": 0, "cache": {"read": 0, "write": 0}},
        });
        db.execute("INSERT INTO message VALUES (?1, 's', ?2, ?2, ?3)", rusqlite::params![id.to_string(), at + id, data.to_string()])
            .unwrap();
    };
    add(1, "commandcode", now - 10 * hour);
    add(2, "commandcode", now - 2 * hour);
    add(3, "anthropic", now - hour);
    let mut live = Live::open_in(home.env(), home.path("data/x").parent().unwrap().to_owned(), vec![Tool::OpenCode]);
    live.refresh();
    assert!(live.limits().is_empty());
    live.set_command_code_plan(Some(CommandCodePlan::Goat));
    let used = |live: &Live| live.limits().iter().map(|l| (l.window, l.used_percent.round())).collect::<Vec<_>>();
    assert_eq!(used(&live), [(Window::FiveHour, 10.0), (Window::Week, 8.0)]);
    assert_eq!(live.limits()[0].resets_at, Some(now + 3 * hour + 2));
    add(4, "commandcode", now - hour / 2);
    live.step(LONG);
    assert_eq!(used(&live), [(Window::FiveHour, 20.0), (Window::Week, 12.0)]);
}
