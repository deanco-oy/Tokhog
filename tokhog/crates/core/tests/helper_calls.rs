//! Use that is easy to miss: what tools ask models for by themselves, and what they
//! put away or delete later.

mod common;
use common::*;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tokhog_core::{GroupBy, Tool};

const DAY: &str = "2026-12-01T10:00:00.000Z";

fn lines(list: &[Value]) -> String {
    list.iter().map(|v| format!("{v}\n")).collect()
}

/// Input and output by model, after reading on in the same cache.
fn models(h: &Home, tool: Tool, rebuild: bool) -> Vec<(String, u64, u64)> {
    let mut s = tokhog_core::Scanner::new(tokhog_core::Options {
        env: h.env(),
        tools: vec![tool],
        cache: Some(h.path("cache.bin")),
        kept: Some(h.path("kept.bin")),
        rebuild,
    });
    let stats = s.refresh();
    assert_eq!((stats.errors, stats.bad_lines), (vec![], 0));
    s.save().unwrap();
    let mut rows: Vec<_> = (report(&s, GroupBy::Model).rows.into_iter())
        .map(|r| (r.key, r.totals.tokens.input, r.totals.tokens.output))
        .collect();
    rows.sort();
    rows
}

fn row(model: &str, input: u64, output: u64) -> (String, u64, u64) {
    (model.to_owned(), input, output)
}

#[test]
fn kimi_code_counts_every_kind_of_request() {
    let h = Home::new();
    let record = |scope: &str, at: i64, input: u64| {
        json!({ "type": "usage.record", "time": at, "model": "k3", "usageScope": scope,
            "usage": { "inputOther": input, "output": 1, "inputCacheRead": 0, "inputCacheCreation": 0 } })
    };
    let list = [record("turn", 1_796_000_000_000, 10), record("session", 1_796_000_001_000, 200), record("prediction", 1_796_000_002_000, 3000)];
    h.write(".kimi-code/sessions/wd/session_1/agents/main/wire.jsonl", lines(&list));
    assert_eq!(sums(&h.read(Tool::Kimi)), [3, 3210, 3, 0, 0]);
}

fn qwen(id: &str, input: u64) -> [Value; 2] {
    let answer = json!({ "type": "assistant", "uuid": id, "sessionId": "s", "timestamp": DAY, "model": "qwen4-max",
        "usageMetadata": { "promptTokenCount": input, "candidatesTokenCount": 5, "totalTokenCount": input + 5 } });
    [answer, qwen_note(id, "s########1", input)]
}

fn qwen_note(id: &str, prompt: &str, input: u64) -> Value {
    json!({ "type": "system", "subtype": "ui_telemetry", "uuid": format!("t{id}"), "sessionId": "s", "timestamp": DAY,
        "systemPayload": { "uiEvent": { "event.name": "qwen-code.api_response", "event.timestamp": DAY,
            "response_id": id, "model": "qwen4-max", "prompt_id": prompt, "input_token_count": input,
            "output_token_count": 5, "cached_content_token_count": 0, "thoughts_token_count": 0,
            "total_token_count": input + 5 } } })
}

#[test]
fn qwen_counts_compression_once_and_keeps_deleted_messages() {
    let h = Home::new();
    let log = ".qwen/projects/p/chats/s.jsonl";
    let first = qwen("a", 100).to_vec();
    let mut all = [first.clone(), qwen("b", 200).to_vec(), vec![qwen_note("c", "compress-17", 3000)]].concat();
    let mut asked = qwen_note("d", "s########2", 40_000);
    asked["systemPayload"]["uiEvent"]["permission_classifier"] = true.into();
    all.push(asked);
    h.write(log, lines(&all));
    assert_eq!(models(&h, Tool::Qwen, false), [row("qwen4-max", 43_300, 20)]);
    // Qwen Code can take messages out, and writes the file anew.
    h.write(log, lines(&first));
    assert_eq!(models(&h, Tool::Qwen, false), [row("qwen4-max", 43_300, 20)]);
    assert_eq!(models(&h, Tool::Qwen, true), [row("qwen4-max", 43_300, 20)]);
}

fn openclaw(h: &Home) -> Connection {
    let db = Connection::open(h.path(".openclaw/agents/main/agent/openclaw-agent.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE transcript_events (session_id TEXT, seq INTEGER, event_json TEXT, created_at INTEGER, event_zstd BLOB)")
        .unwrap();
    db
}

fn claw_answer(id: &str, input: u64) -> Value {
    json!({ "type": "message", "id": id, "timestamp": DAY, "message": { "role": "assistant", "model": "claude-opus-5-6",
        "usage": { "input": input, "output": 1 } } })
}

fn claw_add(db: &Connection, session: &str, seq: i64, line: &Value) {
    db.execute("INSERT INTO transcript_events VALUES (?1, ?2, ?3, ?2, NULL)", params![session, seq, line.to_string()]).unwrap();
}

#[test]
fn openclaw_counts_compaction() {
    let h = Home::new();
    let db = openclaw(&h);
    claw_add(&db, "s", 1, &claw_answer("a", 10));
    claw_add(&db, "s", 2, &json!({ "type": "custom", "customType": "openclaw.compaction-attempt", "id": "c", "timestamp": DAY,
        "data": { "provider": "anthropic", "model": "claude-haiku-4-5", "usage": { "input": 500, "output": 7 } } }));
    assert_eq!(models(&h, Tool::OpenClaw, false), [row("claude-haiku-4-5", 500, 7), row("claude-opus-5-6", 10, 1)]);
}

#[test]
fn openclaw_sessions_put_away_still_count() {
    let h = Home::new();
    let db = openclaw(&h);
    claw_add(&db, "old", 1, &claw_answer("a", 1000));
    claw_add(&db, "new", 2, &claw_answer("a", 10));
    let all = [row("claude-opus-5-6", 1010, 2)];
    assert_eq!(models(&h, Tool::OpenClaw, false), all);
    // Idle sessions move into packed files, and their rows become empty.
    db.execute_batch("UPDATE transcript_events SET event_json = NULL WHERE session_id = 'old'").unwrap();
    let cold = [
        json!({ "kind": "header", "version": 1, "sessionId": "old", "generation": "g" }),
        json!({ "kind": "event", "row": { "seq": 1, "event_json": claw_answer("a", 1000).to_string(), "created_at": 1 } }),
        json!({ "kind": "fts", "row": { "text": "said \"usage\"", "message_id": "a", "role": "assistant", "timestamp": 1 } }),
    ];
    let packed = ruzstd::encoding::compress_to_vec(lines(&cold).as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
    let file = format!(".openclaw/agents/main/sessions/cold/{}.jsonl.zst", "0a".repeat(32));
    assert_eq!(models(&h, Tool::OpenClaw, true), all, "remembered");
    h.write(&file, packed);
    assert_eq!(models(&h, Tool::OpenClaw, false), all, "once, though both are known");
    std::fs::remove_file(h.path("cache.bin")).unwrap();
    assert_eq!(models(&h, Tool::OpenClaw, false), all, "for someone new too");
}

fn hermes(h: &Home) -> Connection {
    let db = Connection::open(h.path(".hermes/state.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE sessions (id TEXT, model TEXT, started_at REAL, input_tokens INTEGER, output_tokens INTEGER, cwd TEXT);
         CREATE TABLE session_model_usage (session_id TEXT, model TEXT, billing_provider TEXT DEFAULT '', billing_base_url TEXT DEFAULT '',
            billing_mode TEXT DEFAULT '', task TEXT DEFAULT '', api_call_count INTEGER, input_tokens INTEGER, output_tokens INTEGER,
            cache_read_tokens INTEGER, cache_write_tokens INTEGER, reasoning_tokens INTEGER, estimated_cost_usd REAL,
            actual_cost_usd REAL, first_seen REAL, last_seen REAL);",
    )
    .unwrap();
    db
}

#[test]
fn hermes_counts_each_model_and_its_helpers() {
    let h = Home::new();
    let db = hermes(&h);
    let used = |model: &str, task: &str, input: i64| {
        db.execute(
            "INSERT INTO session_model_usage (session_id, model, task, api_call_count, input_tokens, output_tokens, first_seen)
             VALUES ('a', ?1, ?2, 1, ?3, 1, 1796000000)",
            params![model, task, input],
        )
        .unwrap();
    };
    db.execute_batch("INSERT INTO sessions VALUES ('a', 'claude-opus-5-6', 1796000000, 100, 1, NULL)").unwrap();
    // Before Hermes kept the table, or while a gateway writes only the sum.
    assert_eq!(models(&h, Tool::Hermes, false), [row("claude-opus-5-6", 100, 1)]);
    used("claude-opus-5-6", "", 100);
    used("claude-haiku-4-5", "compression", 2000);
    assert_eq!(models(&h, Tool::Hermes, false), [row("claude-haiku-4-5", 2000, 1), row("claude-opus-5-6", 100, 1)]);
    // The person changes the model; the sums of the session go on.
    used("claude-sonnet-5-6", "", 30);
    db.execute_batch("UPDATE sessions SET model = 'claude-sonnet-5-6', input_tokens = 150, output_tokens = 2").unwrap();
    let all = [row("claude-haiku-4-5", 2000, 1), row("claude-opus-5-6", 100, 1), row("claude-sonnet-5-6", 50, 1)];
    assert_eq!(models(&h, Tool::Hermes, false), all);
    // Deleting the session does not undo its use.
    db.execute_batch("DELETE FROM sessions; DELETE FROM session_model_usage; INSERT INTO sessions VALUES ('b', 'm', 1796000100, 7, 1, NULL)").unwrap();
    let with_b = [all.to_vec(), vec![row("m", 7, 1)]].concat();
    assert_eq!(models(&h, Tool::Hermes, false), with_b);
    assert_eq!(models(&h, Tool::Hermes, true), with_b);
}

#[test]
fn zcode_keeps_deleted_requests() {
    let h = Home::new();
    let db = Connection::open(h.path(".zcode/cli/db/db.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE model_usage (id TEXT, session_id TEXT, started_at INTEGER, model_id TEXT, status TEXT, input_tokens INTEGER, output_tokens INTEGER);
         INSERT INTO model_usage VALUES ('a', 's', 1796000000000, 'glm-5.4', 'completed', 100, 10);",
    )
    .unwrap();
    assert_eq!(models(&h, Tool::ZCode, false), [row("glm-5.4", 100, 10)]);
    db.execute_batch("DELETE FROM model_usage").unwrap();
    assert_eq!(models(&h, Tool::ZCode, false), [row("glm-5.4", 100, 10)]);
    assert_eq!(models(&h, Tool::ZCode, true), [row("glm-5.4", 100, 10)]);
}

#[test]
fn cline_leaves_imported_sessions_to_the_tool_they_came_from() {
    let h = Home::new();
    let answer = |ts: i64, input: u64| {
        json!({ "role": "assistant", "ts": ts, "modelInfo": { "id": "claude-opus-5-6" }, "metrics": { "inputTokens": input, "outputTokens": 1 } })
    };
    let session = json!({ "origin": { "mode": "import", "trigger": "claude-code" },
        "messages": [answer(1_796_000_000_000, 5000), answer(1_796_100_000_000, 30)] });
    h.write(".cline/data/sessions/s/s.messages.json", session.to_string());
    let about = json!({ "metadata": { "importedFrom": { "tool": "claude-code", "importedAt": "2026-11-30T19:00:00.000Z" } } });
    h.write(".cline/data/sessions/s/s.json", about.to_string());
    assert_eq!(models(&h, Tool::Cline, false), [row("claude-opus-5-6", 30, 1)]);
}

#[test]
fn pi_finds_the_folder_in_its_settings_and_the_model_that_answered() {
    let h = Home::new();
    let folder = h.dir.path().join("elsewhere");
    h.write(".pi/agent/settings.json", json!({ "sessionDir": folder }).to_string());
    let answer = |id: &str, model: &str, response: &str| {
        json!({ "type": "message", "id": id, "timestamp": DAY, "message": { "role": "assistant", "model": model,
            "responseModel": response, "usage": { "input": 10, "output": 1 } } })
    };
    h.write("elsewhere/2026_x.jsonl", lines(&[
        answer("a", "openrouter/auto", "claude-haiku-4-5"),
        answer("b", "claude-opus-5-6", "claude-opus-5-6-20261101"),
    ]));
    assert_eq!(models(&h, Tool::Pi, false), [row("claude-haiku-4-5", 10, 1), row("claude-opus-5-6", 10, 1)]);
    // Never the whole home folder.
    h.write(".pi/agent/settings.json", json!({ "sessionDir": "~" }).to_string());
    assert_eq!(Tool::Pi.roots(&h.env()).len(), 1);
}

#[test]
fn cursor_requests_corrected_in_the_middle_count_anew() {
    let h = Home::new();
    let line = |n: i64, output: u64| {
        json!({ "timestamp": (1_796_000_000_000 + n * 1000).to_string(), "model": "claude-opus-5-6", "conversationId": "c",
            "tokenUsage": { "inputTokens": 5, "outputTokens": output } })
    };
    let log = h.env().data_dir().join("cursor/team.jsonl");
    let log = log.to_str().unwrap();
    let mut all: Vec<Value> = (0..60).map(|n| line(n, 100)).collect();
    h.write(log, lines(&all));
    assert_eq!(models(&h, Tool::Cursor, false), [row("claude-opus-5-6", 300, 6000)]);
    // The days fetched again can differ in the middle, with the same beginning and a new end.
    all[30] = line(30, 900);
    all.push(line(60, 100));
    h.write(log, lines(&all));
    assert_eq!(models(&h, Tool::Cursor, false), [row("claude-opus-5-6", 305, 6900)]);
}
