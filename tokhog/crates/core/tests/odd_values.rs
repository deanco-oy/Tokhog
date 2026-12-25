//! One odd value must not lose anything but itself.

mod common;

use common::{Home, report, sums};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokhog_core::*;

const DB: &str = ".local/share/opencode/opencode.db";

fn message(input: u64) -> String {
    json!({ "role": "assistant", "modelID": "claude-sonnet-5-6", "providerID": "anthropic",
        "tokens": { "input": input, "output": 1, "reasoning": 0, "cache": { "read": 0, "write": 0 } }, "cost": 0 })
    .to_string()
}

fn count(s: &Scanner) -> u64 {
    sums(&report(s, GroupBy::Tool))[0]
}

#[test]
fn opencode_steps_over_a_broken_row() {
    let h = Home::new();
    let mut db = Connection::open(h.path(DB)).unwrap();
    db.execute_batch("CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT)")
        .unwrap();
    let add = |db: &mut Connection, rows: std::ops::Range<i64>, broken: i64| {
        let t = db.transaction().unwrap();
        for i in rows {
            let data = if i == broken { "{\"role\":\"assis".to_owned() } else { message(i as u64 + 1) };
            t.execute(
                "INSERT INTO message VALUES (?1, 's', ?2, ?2, ?3)",
                (format!("m{i}"), 1_796_000_000_000 + i, data),
            )
            .unwrap();
        }
        t.commit().unwrap();
    };
    add(&mut db, 0..12_000, 6_500);
    let mut s = h.scanner(&[Tool::OpenCode], false);
    let stats = s.refresh();
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    assert_eq!((count(&s), stats.bad_lines), (11_999, 1));

    // One more among the newest is told once, not at each look.
    for (rows, broken) in [(12_000..12_010, 12_003), (12_010..12_020, -1), (12_020..12_030, -1)] {
        add(&mut db, rows, broken);
        assert_eq!(s.refresh().bad_lines, 2);
    }
    assert_eq!(count(&s), 12_028);
}

#[test]
fn opencode_2_steps_over_a_broken_row() {
    let h = Home::new();
    let db = Connection::open(h.path(DB)).unwrap();
    db.execute_batch("CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT, time_created INTEGER, time_updated INTEGER, data TEXT)")
        .unwrap();
    for i in 0..5_i64 {
        let data = json!({ "model": { "id": "claude-sonnet-5-6", "providerID": "anthropic" },
            "tokens": { "input": i + 1, "output": 1, "reasoning": 0, "cache": { "read": 0, "write": 0 } } });
        let data = if i == 2 { "{\"model\":".to_owned() } else { data.to_string() };
        db.execute(
            "INSERT INTO session_message VALUES (?1, 's', 'assistant', ?2, ?2, ?3)",
            (format!("m{i}"), 1_796_000_000_000 + i, data),
        )
        .unwrap();
    }
    let mut s = h.scanner(&[Tool::OpenCode], false);
    let stats = s.refresh();
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    assert_eq!((count(&s), stats.bad_lines), (4, 1));
}

#[test]
fn other_databases_step_over_an_odd_row() {
    let open = |tool: Tool, path: &str, sql: &str| {
        let h = Home::new();
        Connection::open(h.path(path)).unwrap().execute_batch(sql).unwrap();
        let mut s = h.scanner(&[tool], false);
        let stats = s.refresh();
        assert!(stats.errors.is_empty(), "{tool:?} {:?}", stats.errors);
        assert_eq!((count(&s), stats.bad_lines), (2, 1), "{tool:?}");
        // An odd row that is met again is not another one.
        Connection::open(h.path(path)).unwrap().execute_batch("CREATE TABLE more (a)").unwrap();
        assert_eq!(s.refresh().bad_lines, 1, "{tool:?}");
    };
    open(
        Tool::Hermes,
        ".hermes/state.db",
        "CREATE TABLE sessions (id TEXT, model TEXT, started_at REAL, input_tokens INTEGER, output_tokens INTEGER, api_call_count INTEGER);
         INSERT INTO sessions VALUES ('a', 'claude-opus-5-6', 1796000000.5, 10, 20, 1);
         INSERT INTO sessions VALUES ('b', 'claude-opus-5-6', 1796000001.5, x'00', 20, 1);
         INSERT INTO sessions VALUES ('c', 'claude-opus-5-6', 1796000002.5, 10, 20, 1);",
    );
    open(
        Tool::ZCode,
        ".zcode/cli/db/db.sqlite",
        "CREATE TABLE model_usage (id TEXT, session_id TEXT, started_at, model_id TEXT, status TEXT, input_tokens, output_tokens);
         INSERT INTO model_usage VALUES ('a', 's', 1796000000000, 'glm-5.4', 'completed', 100, 10);
         INSERT INTO model_usage VALUES ('b', 's', 'yesterday', 'glm-5.4', 'completed', 100, 10);
         INSERT INTO model_usage VALUES ('c', 's', 1796000001000, 'glm-5.4', 'completed', 100, 10);",
    );
    let line = |id: &str| {
        json!({ "type": "message", "id": id, "timestamp": "2026-12-01T10:00:00Z", "message": { "role": "assistant",
            "model": "claude-opus-5-6", "usage": { "input": 1, "output": 2 } } })
    };
    open(
        Tool::OpenClaw,
        ".openclaw/agents/main/agent/openclaw-agent.sqlite",
        &format!(
            "CREATE TABLE transcript_events (session_id TEXT, seq INTEGER, event_json, created_at);
             INSERT INTO transcript_events VALUES ('s', 1, '{}', 1);
             INSERT INTO transcript_events VALUES ('s', 2, '{}', 'x');
             INSERT INTO transcript_events VALUES ('s', 3, '{}', 3);",
            line("a"),
            line("b"),
            line("c")
        ),
    );
}

#[test]
fn an_odd_count_of_cache_writes_loses_nothing_else() {
    for odd in ["0.0", "-1", "\"0\"", "null", "[]"] {
        let h = Home::new();
        h.write(
            ".claude/projects/p/s.jsonl",
            format!(
                r#"{{"type":"assistant","uuid":"a","sessionId":"s","timestamp":"2026-12-01T10:00:00.000Z","requestId":"r","message":{{"id":"m","role":"assistant","model":"claude-sonnet-5-6","usage":{{"input_tokens":100,"output_tokens":7,"cache_creation_input_tokens":{odd}}}}}}}"#
            ) + "\n",
        );
        assert_eq!(sums(&h.read(Tool::Claude)), [1, 100, 7, 0, 0], "{odd}");
    }
}

#[test]
fn a_fraction_in_a_codex_limit_does_not_lose_the_limit() {
    let h = Home::new();
    let now = 1_796_120_000;
    let line = json!({ "timestamp": "2026-12-01T10:00:00.000Z", "type": "event_msg", "payload": { "type": "token_count",
        "rate_limits": { "limit_id": "codex", "primary": { "used_percent": 12.0, "window_minutes": 300.0, "resets_at": now as f64 } } } });
    h.write(
        ".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-00000000-0000-0000-0000-000000000001.jsonl",
        line.to_string() + "\n",
    );
    let mut live = Live::open_in(h.env(), h.path("data/x").parent().unwrap().to_owned(), vec![Tool::Codex]);
    live.refresh();
    let limits = live.limits_at((now - 3600) * 1000);
    assert_eq!(limits.len(), 1);
    assert_eq!((limits[0].window, limits[0].resets_at), (Window::FiveHour, Some(now * 1000)));
}

/// A tool that writes 0 for a model nobody knows a price of does not know it either.
#[test]
fn a_cost_of_zero_is_no_price() {
    let read = |tool: Tool, path: &str, line: Value| {
        let h = Home::new();
        h.write(path, line.to_string() + "\n");
        let r = h.read(tool);
        assert_eq!((r.total.tokens.total(), r.total.unpriced_tokens), (120, 120), "{tool:?}");
    };
    let request = json!({ "tokensIn": 100, "tokensOut": 20, "cost": 0 }).to_string();
    read(
        Tool::Cline,
        ".cline/data/tasks/1/ui_messages.json",
        json!([{ "ts": 1_796_000_000_000_i64, "say": "api_req_started", "text": request, "modelInfo": { "modelId": "my-model" } }]),
    );
    read(
        Tool::OpenClaw,
        ".openclaw/agents/main/sessions/s.jsonl",
        json!({ "type": "message", "id": "a", "timestamp": "2026-12-01T10:00:00Z", "message": { "role": "assistant",
            "model": "my-model", "usage": { "input": 100, "output": 20, "cost": { "total": 0 } } } }),
    );
}

#[test]
fn cline_counts_subagents_and_deleted_requests() {
    let h = Home::new();
    let message = |ts: i64, say: &str, tokens: u64| {
        let text = json!({ "tokensIn": tokens, "tokensOut": 1, "cost": 0.01 }).to_string();
        json!({ "ts": ts, "type": "say", "say": say, "text": text, "modelInfo": { "modelId": "claude-sonnet-5-6" } })
    };
    h.write(
        ".cline/data/tasks/1/ui_messages.json",
        json!([
            message(1_796_000_000_000, "api_req_started", 10),
            message(1_796_000_000_001, "deleted_api_reqs", 200),
            message(1_796_000_000_002, "subagent_usage", 3000),
        ])
        .to_string(),
    );
    assert_eq!(sums(&h.read(Tool::Cline)), [3, 3210, 3, 0, 0]);
}

#[test]
fn pi_counts_all_that_was_used_once() {
    let h = Home::new();
    let usage = |input: u64| {
        json!({ "input": input, "output": 20, "cacheRead": 30, "cacheWrite": 8, "cacheWrite1h": 2, "reasoning": 5,
            "totalTokens": input + 58, "cost": { "total": 0.5 } })
    };
    let head = |id: &str| json!({ "type": "session", "version": 3, "id": id, "timestamp": "2026-12-01T09:00:00.000Z", "cwd": "/work/app" });
    let answer = |id: &str, input: u64| {
        json!({ "type": "message", "id": id, "timestamp": "2026-12-01T10:00:00.000Z", "message": { "role": "assistant",
            "provider": "anthropic", "model": "claude-sonnet-5-6", "content": [], "usage": usage(input) } })
    };
    let user = json!({ "type": "message", "id": "u", "timestamp": "2026-12-01T10:00:00.000Z", "message": { "role": "user", "content": "usage" } });
    let warm = json!({ "type": "usage", "id": "w", "timestamp": "2026-12-01T10:05:00.000Z", "kind": "cache_warm", "provider": "anthropic",
        "model": "claude-haiku-5-5", "usage": { "input": 0, "output": 0, "cacheRead": 1000, "cacheWrite": 0, "totalTokens": 1000 } });
    let compaction = json!({ "type": "compaction", "id": "c", "timestamp": "2026-12-01T10:06:00.000Z", "summary": "x", "usage": usage(100) });
    let old_compaction =
        json!({ "type": "compaction", "id": "d", "timestamp": "2026-12-01T10:07:00.000Z", "summary": "x" });
    let text = |list: &[&Value]| list.iter().map(|v| v.to_string() + "\n").collect::<String>();
    let dir = ".pi/agent/sessions/--work-app--";
    let (a, b) = (answer("a", 1), answer("b", 2));
    h.write(
        &format!("{dir}/2026_one.jsonl"),
        text(&[&head("one"), &user, &a, &b, &warm, &compaction, &old_compaction]),
    );
    // A fork begins with copies.
    let tool = json!({ "type": "message", "id": "t", "timestamp": "2026-12-01T10:01:00.000Z", "message": { "role": "toolResult",
        "content": [], "usage": usage(1000) } });
    h.write(&format!("{dir}/2026_two.jsonl"), text(&[&head("two"), &user, &a, &answer("e", 4), &tool]));
    let r = h.read(Tool::Pi);
    assert_eq!(sums(&r), [6, 1107, 100, 1150, 40]);
    assert_eq!(r.total.tokens.cache_write_1h, 10);
    // It does not name its model, but its cost.
    assert_eq!(r.total.unpriced_tokens, 0);
    // The summary was written by the model in use.
    let sonnet = r.rows.iter().find(|r| r.key == "claude-sonnet-5-6").unwrap();
    assert_eq!(sonnet.totals.requests, 4);

    let mut s = h.scanner(&[Tool::Pi], false);
    s.refresh();
    let projects = report(&s, GroupBy::Project);
    assert_eq!(projects.rows.len(), 1);
    assert!(projects.rows[0].key.ends_with("app"));
}

#[test]
fn a_damaged_row_number_does_not_stop_the_reading() {
    let h = Home::new();
    let path = h.path(".local/share/opencode/opencode.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE message(id TEXT, session_id TEXT, time_created INT, time_updated INT, data TEXT);
         CREATE TABLE marker(x)",
    )
    .unwrap();
    for n in 1..=8 {
        let data = json!({ "role": "assistant", "modelID": "m", "tokens": { "input": n, "output": 1 } });
        db.execute(
            "INSERT INTO message VALUES (?1, 's', 1796000000000 + ?2, 1796000000000, ?3)",
            (format!("id{n}"), n, data.to_string()),
        )
        .unwrap();
    }
    let root: u32 =
        db.query_row("SELECT rootpage FROM sqlite_schema WHERE name = 'message'", [], |r| r.get(0)).unwrap();
    drop(db);
    let mut bytes = std::fs::read(&path).unwrap();
    let page = (root as usize - 1) * 4096;
    // The first row's place is told in the page's list, and its number comes after its length.
    let row = page + u16::from_be_bytes([bytes[page + 8], bytes[page + 9]]) as usize;
    let number = row + if bytes[row] < 128 { 1 } else { 2 };
    assert_eq!(bytes[number], 1);
    bytes[number] = 2;
    std::fs::write(&path, bytes).unwrap();
    assert!(h.read(Tool::OpenCode).total.requests >= 7);
}

#[test]
fn a_table_made_of_an_endless_view_is_left_alone() {
    let h = Home::new();
    let db = rusqlite::Connection::open(h.path(".hermes/state.db")).unwrap();
    db.execute_batch(
        "CREATE VIEW v AS WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c)
            SELECT x AS id, 'm' AS model, 1796000000.0 AS started_at, 1 AS input_tokens, 1 AS output_tokens FROM c;
         CREATE VIRTUAL TABLE sessions USING fts4(content=\"v\", id, model, started_at, input_tokens, output_tokens)",
    )
    .unwrap();
    drop(db);
    assert_eq!(h.read(Tool::Hermes).total.requests, 0);
}

#[test]
fn endless_names_are_cut() {
    let h = Home::new();
    let line = json!({ "type": "assistant", "sessionId": "s", "timestamp": "2026-12-01T10:00:00.000Z", "requestId": "r",
        "message": { "id": "m", "model": "é".repeat(100_000), "usage": { "input_tokens": 1, "output_tokens": 1 } } });
    h.write(".claude/projects/p/s.jsonl", format!("{line}\n"));
    let r = h.read(Tool::Claude);
    assert_eq!(r.total.requests, 1);
    assert_eq!(r.rows[0].key, "é".repeat(2048));
}

#[cfg(unix)]
#[test]
fn a_pipe_beside_a_vibe_session_is_not_read() {
    let h = Home::new();
    h.write(".vibe/logs/session/s1/meta.json", r#"{"session_id":"s1","start_time":"2026-12-01T10:00:00Z"}"#);
    let pipe = h.path(".vibe/logs/session/s1/journal/a.jsonl");
    assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());
    assert_eq!(h.read(Tool::Vibe).total.requests, 0);
}

#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_settings_is_not_read() {
    let h = Home::new();
    let pipe = |path: &str| {
        assert!(std::process::Command::new("mkfifo").arg(h.path(path)).status().unwrap().success());
    };
    pipe(".pi/agent/settings.json");
    pipe(".cline/data/sessions/s1/s1.json");
    h.write(".cline/data/sessions/s1/s1.messages.json", r#"{"origin":{"mode":"import"},"messages":[]}"#);
    let env = h.env();
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        Tool::Pi.roots(&env);
        let options = Options { tools: vec![Tool::Cline], cache: None, kept: None, rebuild: false, env };
        Scanner::new(options).refresh();
        let _ = done.send(());
    });
    assert!(wait.recv_timeout(std::time::Duration::from_secs(20)).is_ok());
}
