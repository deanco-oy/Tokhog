//! Incremental reading, the cache, periods and prices.

mod common;
use common::*;
use jiff::civil::date;
use jiff::tz::TimeZone;
use serde_json::json;
use tokhog_core::*;

const LOG: &str = ".claude/projects/p/s.jsonl";

fn answer(n: u64, at: &str) -> String {
    json!({ "type": "assistant", "sessionId": "s", "timestamp": at, "requestId": format!("r{n}"), "message":
        { "id": format!("m{n}"), "model": "claude-opus-5-6", "usage": { "input_tokens": n, "output_tokens": 1 } } })
    .to_string()
        + "\n"
}

const NOON: &str = "2026-12-01T12:00:00Z";

fn input(s: &Scanner) -> u64 {
    report(s, GroupBy::Day).total.tokens.input
}

fn read_input(h: &Home, rebuild: bool) -> u64 {
    let (cache, kept) = (Some(h.path("cache.bin")), Some(h.path("kept.bin")));
    let mut s = Scanner::new(Options { env: h.env(), tools: vec![Tool::Claude], cache, kept, rebuild });
    s.refresh();
    s.save().unwrap();
    input(&s)
}

#[test]
fn reads_only_what_was_added() {
    let h = Home::new();
    h.write(LOG, answer(1, NOON) + &answer(2, NOON));
    let mut s = h.scanner(&[Tool::Claude], false);
    assert!(s.refresh().changed);
    let new = answer(4, NOON);
    h.append(LOG, &new);
    let stats = s.refresh();
    assert_eq!((stats.bytes_read, stats.changed), (new.len() as u64, true));
    assert_eq!(input(&s), 7);
    // Nothing new, then something that is not usage.
    let stats = s.refresh();
    assert_eq!((stats.files_read, stats.changed), (0, false));
    h.append(LOG, "{\"type\":\"user\"}\n");
    let stats = s.refresh();
    assert_eq!((stats.files_read, stats.changed), (1, false));
    assert_eq!(input(&s), 7);
}

#[test]
fn waits_for_a_half_written_line() {
    let h = Home::new();
    let line = answer(5, NOON);
    let (a, b) = line.split_at(40);
    h.write(LOG, answer(1, NOON) + a);
    let mut s = h.scanner(&[Tool::Claude], false);
    assert_eq!(s.refresh().bad_lines, 0);
    assert_eq!(input(&s), 1);
    h.append(LOG, b);
    s.refresh();
    assert_eq!(input(&s), 6);
}

#[test]
fn starts_over_when_a_file_was_rewritten_or_deleted() {
    let h = Home::new();
    h.write(LOG, answer(1, NOON));
    let mut s = h.scanner(&[Tool::Claude], false);
    s.refresh();
    h.write(LOG, answer(20, NOON) + &answer(30, NOON));
    s.refresh();
    assert_eq!(input(&s), 50);
    h.write(LOG, answer(3, NOON));
    s.refresh();
    assert_eq!(input(&s), 3);
    std::fs::remove_file(h.path(LOG)).unwrap();
    assert!(s.refresh().changed);
    assert_eq!(input(&s), 0);
}

#[test]
fn deleted_logs_still_count() {
    let h = Home::new();
    let other = ".claude/projects/p/t.jsonl";
    h.write(LOG, answer(1, NOON));
    h.write(other, answer(2, NOON) + &answer(4, NOON));
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    std::fs::remove_file(h.path(other)).unwrap();
    s.refresh();
    assert_eq!((input(&s), s.deleted()), (7, Deleted { logs: 1, tokens: 8 }));
    s.save().unwrap();
    // Neither a new start, a lost cache nor reading all again loses them.
    assert_eq!(read_input(&h, false), 7);
    std::fs::remove_file(h.path("cache.bin")).unwrap();
    assert_eq!(read_input(&h, false), 7);
    assert_eq!(read_input(&h, true), 7);
    // Not even when all happened while nothing ran.
    std::fs::remove_file(h.path(LOG)).unwrap();
    assert_eq!(read_input(&h, true), 7);
    // Back again, then a new log in its place that goes too.
    h.write(LOG, answer(1, NOON));
    assert_eq!(read_input(&h, false), 7);
    h.write(LOG, answer(8, NOON));
    assert_eq!(read_input(&h, false), 14);
    std::fs::remove_file(h.path(LOG)).unwrap();
    assert_eq!(read_input(&h, false), 14);
}

#[test]
fn a_moved_log_counts_once() {
    let h = Home::new();
    h.write(LOG, answer(1, NOON) + &answer(2, NOON));
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    let to = ".claude/projects/q/s.jsonl";
    h.write(to, "");
    std::fs::rename(h.path(LOG), h.path(to)).unwrap();
    s.refresh();
    assert_eq!((input(&s), s.deleted()), (3, Deleted::default()));
    s.save().unwrap();
    assert_eq!(read_input(&h, false), 3);
}

#[test]
fn forgotten_logs_stay_forgotten() {
    let h = Home::new();
    h.write(LOG, answer(1, NOON));
    assert_eq!(read_input(&h, false), 1);
    // The cache of another copy of the program, that still knows the log.
    let cache = std::fs::read(h.path("cache.bin")).unwrap();
    std::fs::remove_file(h.path(LOG)).unwrap();
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    s.forget_deleted().unwrap();
    assert_eq!((input(&s), s.deleted()), (0, Deleted::default()));
    std::fs::write(h.path("cache.bin"), cache).unwrap();
    assert_eq!(read_input(&h, false), 0);
    // A new log there is kept again.
    h.write(LOG, answer(5, NOON));
    assert_eq!(read_input(&h, false), 5);
    std::fs::remove_file(h.path(LOG)).unwrap();
    assert_eq!(read_input(&h, false), 5);
}

#[test]
fn the_cache_saves_reading_and_survives_damage() {
    let h = Home::new();
    h.write(LOG, answer(1, NOON) + &answer(2, NOON));
    let run = || {
        let mut s = h.scanner(&[Tool::Claude], true);
        let stats = s.refresh();
        s.save().unwrap();
        (stats.files_read, input(&s))
    };
    assert_eq!(run(), (1, 3));
    assert_eq!(run(), (0, 3));
    h.append(LOG, &answer(4, NOON));
    assert_eq!(run(), (1, 7));
    let cache = h.path("cache.bin");
    let bytes = std::fs::read(&cache).unwrap();
    for damaged in [&bytes[..bytes.len() / 2], b"something else"] {
        std::fs::write(&cache, damaged).unwrap();
        assert_eq!(run(), (1, 7));
    }
}

/// A cache large enough that a few new requests go to the file beside it.
fn many_logs(h: &Home) -> u64 {
    let mut sum = 0;
    for file in 0..40u64 {
        let ids = file * 500 + 100..file * 500 + 600;
        sum += ids.clone().sum::<u64>();
        h.write(&format!(".claude/projects/p/{file}.jsonl"), ids.map(|n| answer(n, NOON)).collect::<String>());
    }
    sum
}

#[test]
fn a_few_new_requests_do_not_write_the_whole_cache() {
    let h = Home::new();
    let mut sum = many_logs(&h);
    assert_eq!(read_input(&h, false), sum);
    let (cache, newer) = (h.path("cache.bin"), h.path("cache.bin.newer"));
    let base = std::fs::read(&cache).unwrap();
    assert!(!newer.exists());
    // One more in an old log, and one in a new log.
    h.append(".claude/projects/p/3.jsonl", &answer(1, NOON));
    h.write(LOG, answer(2, NOON));
    sum += 3;
    assert_eq!(read_input(&h, false), sum);
    assert!(std::fs::read(&cache).unwrap() == base);
    let small = std::fs::metadata(&newer).unwrap().len() as usize;
    assert!(small > 0 && small < base.len() / 10, "{small} of {}", base.len());
    let mut s = h.scanner(&[Tool::Claude], true);
    assert_eq!((s.refresh().files_read, input(&s)), (0, sum));
    // Only what is in the damaged file is read again.
    let bytes = std::fs::read(&newer).unwrap();
    std::fs::write(&newer, &bytes[..bytes.len() / 2]).unwrap();
    let mut s = h.scanner(&[Tool::Claude], true);
    assert_eq!((s.refresh().files_read, input(&s)), (2, sum));
    // After much more, there is one file again.
    std::fs::write(&newer, &bytes).unwrap();
    for file in 0..40u64 {
        h.append(&format!(".claude/projects/p/{file}.jsonl"), &answer(100_000 + file, NOON));
        sum += 100_000 + file;
    }
    assert_eq!(read_input(&h, false), sum);
    assert!(!newer.exists());
    // One from before says nothing about the new file.
    std::fs::write(&newer, &bytes).unwrap();
    let mut s = h.scanner(&[Tool::Claude], true);
    assert_eq!((s.refresh().files_read, input(&s)), (0, sum));
}

#[test]
fn a_cache_that_another_copy_replaced_is_written_whole() {
    let h = Home::new();
    let sum = many_logs(&h);
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    s.save().unwrap();
    std::fs::write(h.path("cache.bin"), "something else").unwrap();
    h.write(LOG, answer(2, NOON));
    s.refresh();
    s.save().unwrap();
    let mut s = h.scanner(&[Tool::Claude], true);
    assert_eq!((s.refresh().files_read, input(&s)), (0, sum + 2));
}

#[test]
fn a_deleted_log_goes_from_the_cache_to_the_kept_ones() {
    let h = Home::new();
    let sum = many_logs(&h);
    read_input(&h, false);
    let base = std::fs::read(h.path("cache.bin")).unwrap();
    std::fs::remove_file(h.path(".claude/projects/p/7.jsonl")).unwrap();
    assert_eq!(read_input(&h, false), sum);
    assert!(std::fs::read(h.path("cache.bin")).unwrap() == base);
    // Without that file only the cache would know it, and it must not.
    std::fs::remove_file(h.path("kept.bin")).unwrap();
    assert_eq!(read_input(&h, false), sum - (3600..4100).sum::<u64>());
}

#[test]
fn a_run_with_fewer_tools_keeps_the_others_in_the_cache() {
    let h = Home::new();
    h.write(LOG, answer(1, NOON));
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    s.save().unwrap();
    let mut s = h.scanner(&[Tool::Codex], true);
    s.refresh();
    assert_eq!(input(&s), 0);
    s.save().unwrap();
    assert_eq!(h.scanner(&[Tool::Claude], true).refresh().files_read, 0);
}

#[test]
fn days_follow_the_time_zone() {
    let h = Home::new();
    h.write(LOG, answer(1, "2026-11-30T23:30:00Z") + &answer(2, "2026-12-01T10:00:00Z"));
    let mut s = h.scanner(&[Tool::Claude], false);
    s.refresh();
    assert_eq!(keys(&report(&s, GroupBy::Day)), ["2026-11-30", "2026-12-01"]);
    assert_eq!(keys(&report(&s, GroupBy::Month)), ["2026-11", "2026-12"]);
    let zone = TimeZone::fixed(jiff::tz::offset(1));
    let first = date(2026, 12, 1);
    let day = Filter { since: Some(first), until: Some(first), zone };
    assert_eq!(build(&s, &Prices::bundled(), GroupBy::Day, &day).total.tokens.input, 3);
}

#[test]
fn the_window_gets_three_periods() {
    let h = Home::new();
    let unknown = answer(100, "2026-12-10T10:00:00Z").replace("claude-opus-5-6", "my-model");
    h.write(
        LOG,
        answer(1, "2026-11-02T10:00:00Z") + &answer(2, "2026-12-02T10:00:00Z") + &answer(4, "2026-12-10T10:00:00Z") + &unknown,
    );
    let mut live = Live::open_in(h.env(), h.dir.path().join("data"), vec![Tool::Claude, Tool::Codex]);
    assert!(live.refresh().changed);
    assert!(!live.refresh().changed);
    let now = "2026-12-10T15:00:00[UTC]".parse().unwrap();
    let shot = live.snapshot_at(&now);
    assert_eq!([&shot.today, &shot.month, &shot.all].map(|p| p.total.input), [104, 106, 107]);
    assert_eq!(shot.today.by_tool.len(), 1);
    let cost = |name: &str| shot.today.by_model.iter().find(|m| m.0 == name).unwrap().1.cost_usd;
    assert_eq!(cost("my-model"), None);
    assert!(cost("claude-opus-5-6").unwrap() > 0.0);
    assert_eq!(live.folders(), [h.dir.path().join(".claude/projects")]);
    live.save().unwrap();
    let mut again = Live::open_in(h.env(), h.dir.path().join("data"), vec![Tool::Claude]);
    assert_eq!(again.refresh().files_read, 0);
}

/// Windows updates the folder listing only when the file is closed.
#[test]
fn sees_growth_while_the_log_is_held_open() {
    use std::io::Write;
    let h = Home::new();
    h.write(LOG, answer(1, NOON));
    let mut s = h.scanner(&[Tool::Claude], false);
    s.refresh();
    let mut log = std::fs::OpenOptions::new().append(true).open(h.path(LOG)).unwrap();
    for n in [2, 4] {
        log.write_all(answer(n, NOON).as_bytes()).unwrap();
        assert!(s.refresh().changed);
    }
    assert_eq!(input(&s), 7);
}

#[test]
fn steps_show_the_newest_first_and_keep_their_place() {
    let h = Home::new();
    let path = |n: u64| format!(".claude/projects/p/{n}.jsonl");
    for n in 0..3 {
        h.write(&path(n), answer(1 << n, NOON));
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_796_000_000 + n);
        std::fs::File::options().append(true).open(h.path(&path(n))).unwrap().set_modified(time).unwrap();
    }
    // One file is long enough to need several turns, with a line across each cut.
    let noise = "{\"type\":\"user\",\"text\":\"".to_owned() + &"x".repeat(1_000_000) + "\"}\n";
    let mut long = String::new();
    for n in 0..80 {
        long += &noise;
        long += &answer(1000 + n, NOON);
    }
    h.append(&path(0), &long);

    let open = || Live::open_in(h.env(), h.dir.path().join("data"), vec![Tool::Claude]);
    let input = |live: &mut Live| live.snapshot().all.total.input;
    let mut live = open();
    let mut seen = vec![];
    for steps in 1.. {
        let p = live.step(std::time::Duration::ZERO);
        assert!(p.errors.is_empty() && p.done_bytes <= p.total_bytes);
        assert_eq!(p.unfinished.is_empty(), p.finished);
        seen.push(input(&mut live));
        if p.finished {
            assert!(steps > 3, "{steps}");
            assert_eq!(p.done_bytes, p.total_bytes);
            break;
        }
        // Closed and opened again after every step, nothing is lost.
        live.save().unwrap();
        live = open();
        assert_eq!(input(&mut live), *seen.last().unwrap());
    }
    assert!(seen.is_sorted(), "{seen:?}");
    assert_eq!(input(&mut live), 7 + (1000..1080).sum::<u64>());
    let p = live.step(std::time::Duration::ZERO);
    assert!(p.finished && !p.changed);
}

#[test]
fn a_damaged_cache_is_read_anew_and_never_crashes() {
    let h = Home::new();
    let line = |i: usize| {
        format!(
            r#"{{"type":"assistant","sessionId":"s{}","cwd":"/p{}","timestamp":"2026-12-01T10:00:00.000Z","requestId":"r{i}","message":{{"id":"m{i}","model":"claude-opus-5-6","role":"assistant","content":[],"usage":{{"input_tokens":10,"output_tokens":5}}}}}}"#,
            i % 7,
            i % 3
        ) + "\n"
    };
    for file in 0..20 {
        let text: String = (0..30).map(|i| line(file * 30 + i)).collect();
        h.write(&format!(".claude/projects/p/{file}.jsonl"), text);
    }
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    s.save().unwrap();
    let cache = h.dir.path().join("cache.bin");
    let good = std::fs::read(&cache).unwrap();
    for at in (20..good.len()).step_by(good.len() / 40) {
        let mut bad = good.clone();
        let end = (at + 4096).min(bad.len());
        bad[at..end].fill(0); // As a power cut leaves it.
        std::fs::write(&cache, bad).unwrap();
        let mut live = Live::open_in(h.env(), h.dir.path().to_owned(), vec![Tool::Claude]);
        live.snapshot();
        live.refresh();
        assert_eq!(live.snapshot().all.total.input, 6000);
    }
}

#[test]
fn rows_far_apart_and_endless_views_do_not_hang() {
    let h = Home::new();
    let db = rusqlite::Connection::open(h.path(".local/share/opencode/opencode.db")).unwrap();
    db.execute_batch("CREATE TABLE message (id TEXT, session_id TEXT, time_created INT, time_updated INT, data TEXT)").unwrap();
    let data = r#"{"role":"assistant","modelID":"m","providerID":"p","tokens":{"input":5,"output":6}}"#;
    for (row, id) in [(1i64, "a"), (1 << 62, "b")] {
        let time = 1_796_000_000_000i64 + row % 1000;
        db.execute("INSERT INTO message(rowid, id, session_id, time_created, time_updated, data) VALUES (?1, ?2, 's', ?3, ?3, ?4)", rusqlite::params![row, id, time, data]).unwrap();
    }
    let db = rusqlite::Connection::open(h.path(".hermes/state.db")).unwrap();
    db.execute_batch(
        "CREATE VIEW sessions AS WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c)
         SELECT 'a' || x id, 'm' model, 1796000000.0 started_at, 1 input_tokens, 1 output_tokens FROM c",
    )
    .unwrap();
    let mut s = h.scanner(&[Tool::OpenCode, Tool::Hermes], false);
    s.refresh();
    assert_eq!(sums(&report(&s, GroupBy::Tool))[..3], [2, 10, 12]);
}
