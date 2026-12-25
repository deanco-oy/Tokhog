//! Logs that are deleted, moved or in folders the person adds and takes out, with two
//! programs that share the file of deleted logs.
mod common;
use common::{Home, report, sums};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tokhog_core::*;

fn line(id: &str) -> String {
    sized(id, 1)
}
fn sized(id: &str, input: u64) -> String {
    json!({ "type": "assistant", "uuid": id, "sessionId": id, "timestamp": "2026-12-01T10:00:00.000Z", "requestId": id,
        "message": { "id": id, "role": "assistant", "model": "claude-sonnet-5-6", "usage": { "input_tokens": input, "output_tokens": 1 } } }).to_string() + "\n"
}
fn codex(thread: &str, out: u64) -> String {
    let u = json!({ "input_tokens": 10, "cached_input_tokens": 0, "output_tokens": out, "total_tokens": 10 + out });
    [json!({ "timestamp": "2026-12-01T10:00:00.000Z", "type": "session_meta", "payload": { "id": thread } }),
     json!({ "timestamp": "2026-12-01T10:00:00.000Z", "type": "turn_context", "payload": { "model": "gpt-6.2-sol" } }),
     json!({ "timestamp": "2026-12-01T10:00:01.000Z", "type": "event_msg", "payload": { "type": "token_count",
        "info": { "total_token_usage": u, "last_token_usage": u } } })].map(|l| l.to_string() + "\n").concat()
}
/// One of two programs: own cache, shared kept.bin.
fn open(h: &Home, env: &Env, who: &str) -> Scanner {
    Scanner::new(Options {
        env: env.clone(),
        tools: Tool::ALL.to_vec(),
        cache: Some(h.path(&format!("{who}.bin"))),
        kept: Some(h.path("kept.bin")),
        rebuild: false,
    })
}
fn n(s: &Scanner) -> u64 {
    sums(&report(s, GroupBy::Tool))[0]
}
fn run(h: &Home, env: &Env, who: &str) -> u64 {
    let mut s = open(h, env, who);
    let st = s.refresh();
    assert!(st.errors.is_empty(), "{:?}", st.errors);
    s.save().unwrap();
    n(&s)
}
fn env(h: &Home) -> Env {
    let mut e = h.env();
    e.vars.insert(
        "XDG_DATA_HOME".into(),
        h.dir.path().join(".local/share").to_str().unwrap().into(),
    );
    e
}
fn is(what: &str, got: u64, want: u64) {
    println!("{what}: got {got}, expected {want}");
    assert_eq!(got, want, "{what}");
}

#[test]
fn deleted_logs_of_a_removed_folder() {
    let h = Home::new();
    let mut e = env(&h);
    h.write("work/projects/p/a.jsonl", line("a"));
    h.write("work/projects/p/b.jsonl", line("b"));
    let w = h.dir.path().join("work");
    e.add_folder(Tool::Claude, &w).unwrap();
    is("added", run(&h, &e, "window"), 2);
    fs::remove_file(w.join("projects/p/a.jsonl")).unwrap();
    is("tool deleted a", run(&h, &e, "window"), 2);
    e.remove_folder(Tool::Claude, &w).unwrap();
    is("folder removed", run(&h, &e, "window"), 0);
}
#[test]
fn removed_then_folder_deleted_other_program() {
    let h = Home::new();
    let mut e = env(&h);
    h.write("work/projects/p/a.jsonl", line("a"));
    let w = h.dir.path().join("work");
    e.add_folder(Tool::Claude, &w).unwrap();
    is("window", run(&h, &e, "window"), 1);
    is("cli", run(&h, &e, "cli"), 1);
    e.remove_folder(Tool::Claude, &w).unwrap();
    is("window, folder removed", run(&h, &e, "window"), 0);
    fs::remove_dir_all(&w).unwrap();
    is("window, files deleted too", run(&h, &e, "window"), 0);
    let cli = run(&h, &e, "cli");
    let win = run(&h, &e, "window");
    println!("cli {cli}, window after that {win}; expected 0 0");
    assert_eq!((cli, win), (0, 0));
}
#[test]
fn backup_added_and_removed_loses_kept() {
    let h = Home::new();
    let mut e = env(&h);
    h.write(".claude/projects/p/a.jsonl", line("a"));
    h.write("backup/projects/p/a.jsonl", line("a"));
    is("start", run(&h, &e, "window"), 1);
    fs::remove_file(h.path(".claude/projects/p/a.jsonl")).unwrap();
    is("tool deleted a", run(&h, &e, "window"), 1);
    let w = h.dir.path().join("backup");
    e.add_folder(Tool::Claude, &w).unwrap();
    is("backup added", run(&h, &e, "window"), 1);
    e.remove_folder(Tool::Claude, &w).unwrap();
    is("backup removed", run(&h, &e, "window"), 1);
}
#[test]
fn one_folder_for_two_tools() {
    let h = Home::new();
    let mut e = env(&h);
    h.write("other/.claude/projects/p/a.jsonl", line("a"));
    h.write("other/.codex/sessions/2026/12/01/rollout-1.jsonl", codex("t", 5));
    let w = h.dir.path().join("other");
    e.add_folder(Tool::Codex, &w).unwrap();
    is("other home for codex", run(&h, &e, "window"), 1);
    e.add_folder(Tool::Claude, &w).unwrap();
    is("and for claude", run(&h, &e, "window"), 2);
}
#[test]
fn wrong_tool_hides_usual_folder() {
    let h = Home::new();
    let mut e = env(&h);
    let log = ".codex/sessions/2026/12/01/rollout-1.jsonl";
    h.write(log, codex("t", 5));
    is("codex", run(&h, &e, "window"), 1);
    let w = h.dir.path().join(".codex");
    e.add_folder(Tool::Claude, &w).unwrap(); // wrong choice in the list, which starts at Claude?
    let during = run(&h, &e, "window");
    fs::remove_file(h.path(log)).unwrap();
    run(&h, &e, "window");
    e.remove_folder(Tool::Claude, &w).unwrap();
    let after = run(&h, &e, "window");
    println!("while added {during} (expected 1), log deleted meanwhile and folder removed {after} (expected 1)");
    assert_eq!((during, after), (1, 1));
}
#[test]
fn forgotten_comes_back_under_old_name() {
    let h = Home::new();
    let e = env(&h);
    let (a, b) = (
        ".codex/sessions/2026/12/01/rollout-1.jsonl",
        ".codex/archived_sessions/rollout-1.jsonl",
    );
    h.write(a, codex("t", 5));
    is("window", run(&h, &e, "window"), 1);
    is("cli", run(&h, &e, "cli"), 1);
    fs::rename(h.path(a), h.path(b)).unwrap();
    is("cli, archived", run(&h, &e, "cli"), 1);
    fs::remove_file(h.path(b)).unwrap();
    is("cli, deleted", run(&h, &e, "cli"), 1);
    let mut s = open(&h, &e, "cli");
    s.refresh();
    s.forget_deleted().unwrap();
    drop(s);
    is("cli, forgotten", run(&h, &e, "cli"), 0);
    let w = run(&h, &e, "window");
    let c = run(&h, &e, "cli");
    println!("window {w}, cli after that {c}; expected 0 0");
    assert_eq!((w, c), (0, 0));
}
#[test]
fn old_cache_beats_newer_kept() {
    let h = Home::new();
    let e = env(&h);
    let p = ".claude/projects/p/a.jsonl";
    h.write(p, line("a") + &line("b"));
    is("cli", run(&h, &e, "cli"), 2);
    is("window", run(&h, &e, "window"), 2);
    fs::remove_file(h.path(p)).unwrap();
    is("window, deleted", run(&h, &e, "window"), 2);
    h.write(p, line("c"));
    is("window, path used again", run(&h, &e, "window"), 3);
    fs::remove_file(h.path(p)).unwrap();
    is("window, deleted again", run(&h, &e, "window"), 3);
    let c = run(&h, &e, "cli");
    let w = run(&h, &e, "window");
    println!("cli {c}, window after that {w}; expected 3 3");
    assert_eq!((c, w), (3, 3));
}
fn hermes(h: &Home) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(h.path(".hermes/state.db")).unwrap();
    db.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, model TEXT, started_at REAL, input_tokens INTEGER, output_tokens INTEGER, cwd TEXT);
      INSERT INTO sessions VALUES ('a', 'claude-opus-5-6', 1796000000.5, 1000, 100, '/work/app');").unwrap();
    db
}
fn live(h: &Home, e: &Env, tool: Tool) -> Live {
    Live::open_in(e.clone(), h.path("data/x").parent().unwrap().into(), vec![tool])
}
#[test]
fn hermes_session_changes_model() {
    let h = Home::new();
    let e = env(&h);
    let db = hermes(&h);
    let mut l = live(&h, &e, Tool::Hermes);
    l.refresh();
    l.snapshot();
    db.execute_batch("UPDATE sessions SET model = 'claude-sonnet-5-6', input_tokens = 1500")
        .unwrap();
    l.step(Duration::from_secs(9));
    let a = l.snapshot().all;
    let mut l2 = live(&h, &e, Tool::Hermes);
    l2.refresh();
    let b = l2.snapshot().all;
    println!(
        "open window: input {} {:?}\nnew window: input {} {:?}",
        a.total.input,
        a.by_model.iter().map(|m| (&m.0, m.1.input)).collect::<Vec<_>>(),
        b.total.input,
        b.by_model.iter().map(|m| (&m.0, m.1.input)).collect::<Vec<_>>()
    );
    assert_eq!(a.total.input, b.total.input);
}
#[test]
fn hermes_folder_known_later() {
    let h = Home::new();
    let e = env(&h);
    let db = hermes(&h);
    db.execute_batch("UPDATE sessions SET cwd = NULL; INSERT INTO sessions VALUES ('b', 'gpt-6.2-sol', 1796000100.5, 7000, 1, '/work/two')").unwrap();
    let mut l = live(&h, &e, Tool::Hermes);
    l.refresh();
    l.snapshot();
    db.execute_batch("UPDATE sessions SET cwd = '/work/app', input_tokens = 1500 WHERE id = 'a'")
        .unwrap();
    l.step(Duration::from_secs(9));
    let show = |l: &mut Live| {
        let a = l.snapshot().all;
        (
            a.total.input,
            a.by_model.iter().map(|m| (m.0.clone(), m.1.input)).collect::<Vec<_>>(),
            a.by_project
                .iter()
                .map(|m| (m.0.name.clone(), m.1.input))
                .collect::<Vec<_>>(),
        )
    };
    let a = show(&mut l);
    let mut l2 = live(&h, &e, Tool::Hermes);
    l2.refresh();
    let b = show(&mut l2);
    println!("open {a:?}\nnew  {b:?}");
    assert_eq!(a, b);
}
#[test]
fn hermes_prunes_sessions() {
    let h = Home::new();
    let e = env(&h);
    let db = hermes(&h);
    is("before", run(&h, &e, "w"), 1);
    db.execute_batch(
        "INSERT INTO sessions VALUES ('b', 'm', 1796000100.5, 7000, 1, NULL); DELETE FROM sessions WHERE id = 'a'",
    )
    .unwrap();
    is("tool deleted session a", run(&h, &e, "w"), 2);
}
#[test]
fn drive_away_then_folder_removed() {
    let h = Home::new();
    let mut e = env(&h);
    h.write("usb/projects/p/a.jsonl", line("a"));
    let w = h.dir.path().join("usb");
    e.add_folder(Tool::Claude, &w).unwrap();
    is("added", run(&h, &e, "window"), 1);
    fs::rename(&w, h.dir.path().join("away")).unwrap();
    e.remove_folder(Tool::Claude, &w).unwrap();
    let gone = run(&h, &e, "window");
    fs::rename(h.dir.path().join("away"), &w).unwrap();
    let back = run(&h, &e, "window");
    println!("removed while away {gone}, drive back {back}; expected 0 0");
    assert_eq!((gone, back), (0, 0));
}
#[test]
fn drive_away_and_back_with_more() {
    let h = Home::new();
    let mut e = env(&h);
    h.write("usb/projects/p/a.jsonl", line("a"));
    let w: PathBuf = h.dir.path().join("usb");
    e.add_folder(Tool::Claude, &w).unwrap();
    is("added", run(&h, &e, "window"), 1);
    is("cli", run(&h, &e, "cli"), 1);
    fs::rename(&w, h.dir.path().join("away")).unwrap();
    is("away", run(&h, &e, "window"), 1);
    h.write("away/projects/p/a.jsonl", line("a") + &line("b"));
    fs::rename(h.dir.path().join("away"), &w).unwrap();
    is("back", run(&h, &e, "window"), 2);
    is("cli back", run(&h, &e, "cli"), 2);
    is("again", run(&h, &e, "window"), 2);
    // and unreachable during forget
    fs::rename(&w, h.dir.path().join("away")).unwrap();
    let mut s = open(&h, &e, "cli");
    s.refresh();
    s.forget_deleted().unwrap();
    drop(s);
    is("forgot", run(&h, &e, "window"), 0);
    fs::rename(h.dir.path().join("away"), &w).unwrap();
    is("back after forget", run(&h, &e, "window"), 2);
    is("cli", run(&h, &e, "cli"), 2);
}
#[test]
fn window_keeps_a_name_the_cli_dropped() {
    let h = Home::new();
    let e = env(&h);
    let d = ".codex/sessions/2026/12/01";
    let (x, z) = (format!("{d}/rollout-1.jsonl"), format!("{d}/rollout-1.jsonl.zst"));
    h.write(&x, codex("t", 5));
    let mut w = open(&h, &e, "window");
    w.refresh();
    w.save().unwrap();
    is("window", n(&w), 1);
    h.write(
        &z,
        ruzstd::encoding::compress_to_vec(codex("t", 5).as_bytes(), ruzstd::encoding::CompressionLevel::Fastest),
    );
    w.refresh();
    w.save().unwrap();
    is("window, packed copy beside it", n(&w), 1);
    fs::remove_file(h.path(&x)).unwrap();
    w.refresh();
    w.save().unwrap();
    is("window, plain one deleted", n(&w), 1);
    is("cli", run(&h, &e, "cli"), 1);
    fs::remove_file(h.path(&z)).unwrap();
    w.refresh();
    w.save().unwrap();
    is("window, packed one deleted too", n(&w), 1);
    h.write(".claude/projects/p/new.jsonl", line("n"));
    w.refresh();
    w.save().unwrap();
    is("window, some new log", n(&w), 2);
    drop(w);
    is("window opened again", run(&h, &e, "window"), 2);
}
#[test]
fn forgotten_until_name() {
    let h = Home::new();
    let e = env(&h);
    let p = ".claude/projects/p/a.jsonl";
    h.write(p, line("a"));
    run(&h, &e, "w");
    fs::remove_file(h.path(p)).unwrap();
    run(&h, &e, "w");
    h.write(p, line("b"));
    is("used again", run(&h, &e, "w"), 2);
    let mut s = open(&h, &e, "w");
    s.refresh();
    s.forget_deleted().unwrap();
    is("forgot a", n(&s), 1);
    drop(s);
    fs::remove_file(h.path(p)).unwrap();
    is("b deleted", run(&h, &e, "w"), 1);
    h.write(p, line("c"));
    is("used again, same newest time", run(&h, &e, "w"), 2);
    is("again", run(&h, &e, "w"), 2);
}
#[test]
fn overlapping_folders_and_order() {
    let h = Home::new();
    let mut e = env(&h);
    let root = h.dir.path().join("w");
    h.write("w/one/a.jsonl", line("a"));
    h.write("w/two/b.jsonl", line("b"));
    e.add_folder(Tool::Claude, &root.join("one")).unwrap();
    e.add_folder(Tool::Claude, &root).unwrap();
    is("both", run(&h, &e, "w"), 2);
    e.remove_folder(Tool::Claude, &root).unwrap();
    is("outer out", run(&h, &e, "w"), 1);
    e.add_folder(Tool::Claude, &root).unwrap();
    e.remove_folder(Tool::Claude, &root.join("one")).unwrap();
    is("inner out", run(&h, &e, "w"), 2);
    e.remove_folder(Tool::Claude, &root).unwrap();
    is("all out", run(&h, &e, "w"), 0);
    e.add_folder(Tool::Claude, &root).unwrap();
    is("in again", run(&h, &e, "w"), 2);
}
#[test]
fn two_sessions_one_growing_forks() {
    // Codex forks growing at random in an open window, against a new one.
    let mut seed = 5u64;
    let mut roll = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let mut bad = 0;
    for game in 0..30 {
        let h = Home::new();
        let e = env(&h);
        let mut l = live(&h, &e, Tool::Codex);
        let mut texts: Vec<(String, String, u64)> = vec![];
        let mut t = 0u64;
        for r in 0..60 {
            t += 1;
            let at = jiff::Timestamp::from_millisecond(1_796_000_000_000 + t as i64 * 1000)
                .unwrap()
                .to_string();
            let i;
            if texts.is_empty() || roll(8) == 0 {
                let k = texts.len();
                let parent = (k > 0 && roll(3) > 0).then(|| roll(k as u64) as usize);
                let mut text = json!({"timestamp":at,"type":"session_meta","payload":{"id":format!("t{k}"),"cwd":"/w/a","forked_from_id":parent.map(|p| format!("t{p}"))}}).to_string()+"\n";
                let mut tot = 0;
                if let Some(p) = parent {
                    text += &texts[p].1;
                    tot = texts[p].2;
                }
                texts.push((format!(".codex/sessions/rollout-{k}.jsonl"), text, tot));
                i = k;
                h.write(&texts[i].0, &texts[i].1);
            } else {
                i = roll(texts.len() as u64) as usize;
                let a = 1 + roll(3);
                let tot = texts[i].2 + a;
                texts[i].2 = tot;
                let mut s = String::new();
                if roll(3) == 0 {
                    s += &(json!({"timestamp":at,"type":"event_msg","payload":{"type":"thread_settings_applied","thread_id":format!("t{i}")}}).to_string()+"\n");
                }
                let u = |o: u64| json!({"input_tokens":0,"cached_input_tokens":0,"output_tokens":o,"total_tokens":o});
                s += &(json!({"timestamp":at,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":u(tot),"last_token_usage":u(a)}}}).to_string()+"\n");
                h.append(&texts[i].0, &s);
                texts[i].1 += &s;
            }
            let p = h.path(&texts[i].0);
            l.step_for(&[p], Duration::from_secs(9));
            let a = l.snapshot().all;
            let mut s = Scanner::new(Options {
                env: e.clone(),
                tools: vec![Tool::Codex],
                cache: None,
                kept: None,
                rebuild: false,
            });
            s.refresh();
            let b = report(&s, GroupBy::Tool);
            if a.total.output != b.total.tokens.output {
                println!(
                    "game {game} round {r}: open {} new {}",
                    a.total.output, b.total.tokens.output
                );
                bad += 1;
                break;
            }
        }
    }
    assert_eq!(bad, 0);
}
