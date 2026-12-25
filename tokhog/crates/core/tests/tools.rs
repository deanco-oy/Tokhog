//! Reads a small made-up log of every tool. The shapes follow each tool's
//! source code or documentation, or the notes of other open source counters.

mod common;
use common::*;
use rusqlite::{Connection, params};
use serde_json::json;
use tokhog_core::{Answer, Forecast, GroupBy, Live, Scanner, Tool, Window};

fn lines(list: &[serde_json::Value]) -> String {
    list.iter().map(|v| format!("{v}\n")).collect()
}

fn claude(message: &str, request: &str, output: u64) -> serde_json::Value {
    json!({ "type": "assistant", "sessionId": "s1", "timestamp": "2026-12-01T10:00:00.000Z", "requestId": request,
            "message": { "id": message, "model": "claude-opus-5-6", "role": "assistant", "content": [],
            "usage": { "input_tokens": 10, "output_tokens": output, "cache_read_input_tokens": 1000,
                "cache_creation_input_tokens": 300,
                "cache_creation": { "ephemeral_5m_input_tokens": 100, "ephemeral_1h_input_tokens": 200 } } } })
}

#[test]
fn claude_counts_an_answer_once_and_leaves_copies_out() {
    let h = Home::new();
    // Two content blocks of one answer, then another answer.
    let own = [claude("m1", "r1", 5), claude("m1", "r1", 50), claude("m2", "r2", 7)];
    h.write(".claude/projects/p/s1.jsonl", lines(&own));
    // A resumed session repeats the first answer in a new file.
    h.write(".claude/projects/p/s2.jsonl", lines(&own[1..2]));
    // A side conversation repeats it under a new request id.
    let mut side = claude("m1", "r9", 50);
    side["isSidechain"] = true.into();
    h.write(".claude/projects/p/s1/subagents/a.jsonl", lines(&[side]));
    let r = h.read(Tool::Claude);
    assert_eq!(sums(&r), [2, 20, 57, 2000, 600]);
    assert_eq!(r.total.tokens.cache_write_1h, 400);
    // 20 * 4 + 57 * 20 + 2000 * 0.2 + 200 * 5 + 400 * 8, per million
    assert!((r.total.cost - 5820e-6).abs() < 1e-12, "{}", r.total.cost);
}

fn codex(kind: &str, payload: serde_json::Value) -> serde_json::Value {
    json!({ "timestamp": "2026-12-01T10:00:00.000Z", "type": kind, "payload": payload })
}

fn codex_usage(input: u64, cached: u64, output: u64) -> serde_json::Value {
    json!({ "input_tokens": input, "cached_input_tokens": cached, "output_tokens": output,
            "reasoning_output_tokens": 0, "total_tokens": input + output })
}

fn codex_count(total: serde_json::Value, last: serde_json::Value) -> serde_json::Value {
    codex("event_msg", json!({ "type": "token_count", "info": { "total_token_usage": total, "last_token_usage": last } }))
}

#[test]
fn codex_joins_records_and_counts_and_leaves_the_parent_out_of_a_fork() {
    let h = Home::new();
    let model = codex("turn_context", json!({ "model": "gpt-6.2-sol" }));
    let first = codex_count(codex_usage(100, 60, 10), codex_usage(100, 60, 10));
    let second = codex_count(codex_usage(300, 200, 30), codex_usage(200, 140, 20));
    let parent = [
        codex("session_meta", json!({ "id": "parent" })),
        model.clone(),
        first.clone(),
        first.clone(), // Repeated for new rate limits.
        second.clone(),
    ];
    h.write(".codex/sessions/2026/12/01/rollout-parent.jsonl", lines(&parent));
    let fork = [
        codex("session_meta", json!({ "id": "fork", "forked_from_id": "parent" })),
        model.clone(),
        first,
        second,
        codex_count(codex_usage(800, 600, 90), codex_usage(500, 400, 60)),
    ];
    h.write(".codex/sessions/2026/12/02/rollout-fork.jsonl", lines(&fork));
    // A current session: the record and the count after it are one request.
    let record = json!({ "thread_id": "new", "response_id": "resp_1", "usage": codex_usage(40, 0, 4),
                         "thread_token_usage": codex_usage(40, 0, 4) });
    let new = [
        codex("session_meta", json!({ "id": "new" })),
        model,
        codex("token_usage_record", record),
        codex_count(codex_usage(40, 0, 4), codex_usage(40, 0, 4)),
    ];
    let packed: Vec<u8> = new
        .chunks(2)
        .flat_map(|part| {
            let level = ruzstd::encoding::CompressionLevel::Fastest;
            ruzstd::encoding::compress_to_vec(lines(part).as_bytes(), level)
        })
        .collect();
    h.write(".codex/archived_sessions/rollout-new.jsonl.zst", packed);
    // 100 + 200 + 500 + 40 in, of which 60 + 140 + 400 cached.
    assert_eq!(sums(&h.read(Tool::Codex)), [4, 240, 94, 600, 0]);
}

fn opencode_message(created: i64, provider: &str) -> String {
    json!({ "role": "assistant", "modelID": "claude-sonnet-5-6", "providerID": provider, "cost": 0.5,
            "time": { "created": created, "completed": created + 5 },
            "tokens": { "input": 10, "output": 20, "reasoning": 5, "cache": { "read": 100, "write": 30 } } })
    .to_string()
}

fn opencode_database(h: &Home, path: &str) -> Connection {
    let db = Connection::open(h.path(path)).unwrap();
    db.execute_batch(
        "CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT)",
    )
    .unwrap();
    db
}

fn opencode_insert(db: &Connection, id: &str, created: i64, provider: &str) {
    db.execute(
        "INSERT INTO message VALUES (?1, 's', ?2, ?2, ?3)",
        params![id, created, opencode_message(created, provider)],
    )
    .unwrap();
}

#[test]
fn opencode_reads_its_database_and_leaves_forks_out() {
    let h = Home::new();
    let db = opencode_database(&h, ".local/share/opencode/opencode.db");
    opencode_insert(&db, "a", 1_796_000_000_000, "anthropic");
    opencode_insert(&db, "copy-of-a", 1_796_000_000_000, "anthropic");
    opencode_insert(&db, "b", 1_796_000_001_000, "anthropic");
    opencode_insert(&db, "in-claudes-own-log", 1_796_000_002_000, "claude-agent");
    assert_eq!(sums(&h.read(Tool::OpenCode)), [2, 20, 50, 200, 60]);

    let mut live = Live::open_in(h.env(), h.path("data/x").parent().unwrap().to_owned(), vec![Tool::OpenCode]);
    db.execute_batch(
        "CREATE TABLE session_v2 (id TEXT, directory TEXT); INSERT INTO session_v2 VALUES ('s', '/work/app');",
    )
    .unwrap();
    opencode_insert(&db, "d", 1_796_000_001_500, "commandcode");
    live.refresh();
    let all = live.snapshot().all;
    let brief: Vec<_> = all.by_provider.iter().map(|((t, p), u)| (*t, p.as_str(), u.input)).collect();
    assert_eq!(brief, [(Tool::OpenCode, "anthropic", 20), (Tool::OpenCode, "commandcode", 10)]);
    assert_eq!((all.total.input, all.by_project[0].0.name.as_str()), (30, "app"));
    // 30 in, 75 out, 300 cached, 90 to the cache, all at $1 and $5 a million.
    let other = live.what_if("claude-haiku-4-5", &[Tool::OpenCode], 0).unwrap();
    let usd = (30.0 + 75.0 * 5.0 + 300.0 * 0.1 + 90.0 * 1.25) / 1e6;
    assert!((other.other_usd - usd).abs() < 1e-12, "{other:?}");
    assert!((other.actual_usd - 0.001_065).abs() < 1e-12, "{other:?}");
    db.execute("DELETE FROM message WHERE id = 'd'", []).unwrap();

    // New rows are found while OpenCode still has the database open.
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    let mut s = h.scanner(&[Tool::OpenCode], false);
    s.refresh();
    opencode_insert(&db, "c", 1_796_000_003_000, "anthropic");
    assert!(s.refresh().changed);
    assert_eq!(sums(&report(&s, tokhog_core::GroupBy::Model))[0], 3);
}

#[test]
fn opencode_reads_big_databases_in_parts_and_then_only_the_end() {
    let h = Home::new();
    let db = opencode_database(&h, ".local/share/opencode/opencode.db");
    let many = |ids: std::ops::Range<i64>| {
        db.execute_batch("BEGIN").unwrap();
        ids.for_each(|i| opencode_insert(&db, &format!("m{i}"), 1_796_000_000_000 + i, "anthropic"));
        db.execute_batch("COMMIT").unwrap();
    };
    let requests = |s: &Scanner| sums(&report(s, GroupBy::Model))[0];
    many(0..30_000);
    db.execute("DELETE FROM message WHERE id = 'm7'", []).unwrap();
    let mut s = h.scanner(&[Tool::OpenCode], true);
    assert!(s.refresh().errors.is_empty());
    assert_eq!(requests(&s), 29_999);
    s.save().unwrap();

    // In steps, from the newest row down, even if closed in between.
    std::fs::remove_file(h.path("cache.bin")).unwrap();
    let mut steps = 0;
    loop {
        let mut s = h.scanner(&[Tool::OpenCode], true);
        steps += 1;
        let finished = s.step(std::time::Duration::ZERO).finished;
        s.save().unwrap();
        if finished {
            assert_eq!(requests(&s), 29_999);
            break;
        }
        assert!(requests(&s) < 29_999);
        assert_eq!(report(&s, GroupBy::Model).rows[0].last.as_millisecond(), 1_796_000_029_999);
    }
    assert!(steps > 1 || std::thread::available_parallelism().unwrap().get() > 14);

    // An answer grows, and more arrive. The cache remembers where to go on.
    let grown = opencode_message(1_796_000_029_990, "anthropic").replace("\"input\":10", "\"input\":11");
    db.execute(
        "UPDATE message SET data = ?1, time_updated = 1796000040000 WHERE id = 'm29990'",
        [grown],
    )
    .unwrap();
    many(30_000..30_010);
    let mut s = h.scanner(&[Tool::OpenCode], true);
    s.refresh();
    assert_eq!(sums(&report(&s, GroupBy::Model))[..2], [30_009, 300_091]);

    // Compacting numbers the rows anew.
    db.execute_batch("DELETE FROM message WHERE id < 'm2'; VACUUM").unwrap();
    many(30_010..30_020);
    s.refresh();
    assert_eq!(requests(&s), 30_019);
}

#[test]
fn opencode_reads_the_old_message_files() {
    let h = Home::new();
    let mut m: serde_json::Value = serde_json::from_str(&opencode_message(1_796_000_000_000, "x")).unwrap();
    m["id"] = "msg_1".into();
    m["sessionID"] = "ses_1".into();
    h.write(".local/share/opencode/storage/message/ses_1/msg_1.json", m.to_string());
    assert_eq!(sums(&h.read(Tool::OpenCode)), [1, 10, 25, 100, 30]);
}

#[test]
fn mimo_code_uses_opencodes_tables() {
    let h = Home::new();
    let db = opencode_database(&h, ".local/share/mimocode/mimocode.db");
    opencode_insert(&db, "a", 1_796_000_000, "xiaomi"); // Seconds.
    let r = h.read(Tool::Mimo);
    assert_eq!(sums(&r), [1, 10, 25, 100, 30]);
    assert_eq!(r.rows[0].first.as_second(), 1_796_000_000);
}

#[test]
fn gemini_takes_the_last_version_of_a_message() {
    let h = Home::new();
    let message = |output: u64| {
        json!({ "id": "m1", "timestamp": "2026-12-01T10:00:00Z", "type": "gemini", "model": "gemini-3.8-flash",
                "tokens": { "input": 100, "output": output, "cached": 40, "thoughts": 5, "tool": 1, "total": 0 } })
    };
    let log = [json!({ "sessionId": "s", "startTime": "2026-12-01T10:00:00Z" }), message(1), message(10)];
    h.write(".gemini/tmp/p/chats/session-1.jsonl", lines(&log));
    let old = json!({ "sessionId": "old", "messages": [{ "id": "m0", "timestamp": "2026-01-01T10:00:00Z",
        "model": "gemini-3.8-flash", "tokens": { "input": 7, "output": 3 } }] });
    h.write(".gemini/tmp/p/chats/session-0.json", old.to_string());
    assert_eq!(sums(&h.read(Tool::Gemini)), [2, 68, 18, 40, 0]);
}

#[test]
fn copilot_takes_records_or_else_totals() {
    let h = Home::new();
    let totals = |input: u64, output: u64, calls: u64| {
        json!({ "type": "session.shutdown", "id": "x", "timestamp": format!("2026-12-01T10:0{calls}:00Z"), "data": { "modelMetrics":
            { "gpt-6.2-sol": { "requests": { "count": calls }, "usage": { "inputTokens": input, "outputTokens": output,
              "cacheReadTokens": 10, "cacheWriteTokens": 0 } } } } })
    };
    // Closed, resumed and closed again: the second total includes the first.
    h.write(".copilot/session-state/old/events.jsonl", lines(&[totals(100, 5, 2), totals(150, 8, 3)]));
    let record = json!({ "type": "session.usage_record", "id": "r", "timestamp": "2026-12-01T10:00:00Z", "data": { "usage":
        { "model": "gpt-6.2-sol", "inputTokens": 20, "outputTokens": 2, "cacheReadTokens": 5 } } });
    h.write(".copilot/session-state/new/events.jsonl", lines(&[record, totals(20, 2, 1)]));
    assert_eq!(sums(&h.read(Tool::Copilot)), [4, 155, 10, 15, 0]);
}

#[test]
fn qwen_does_not_count_a_branch_twice() {
    let h = Home::new();
    let answer = json!({ "type": "assistant", "uuid": "u1", "sessionId": "s", "timestamp": "2026-12-01T10:00:00Z",
        "model": "qwen4-max", "usageMetadata": { "promptTokenCount": 100, "candidatesTokenCount": 10,
        "cachedContentTokenCount": 30, "thoughtsTokenCount": 4, "totalTokenCount": 114 } });
    h.write(".qwen/projects/p/chats/s.jsonl", lines(std::slice::from_ref(&answer)));
    let mut copy = answer;
    copy["uuid"] = "u2".into();
    copy["forkedFrom"] = json!({ "messageUuid": "u1" });
    h.write(".qwen/projects/p/chats/s2.jsonl", lines(&[copy]));
    assert_eq!(sums(&h.read(Tool::Qwen)), [1, 70, 14, 30, 0]);
}

#[test]
fn cline_reads_the_extension_and_the_command_line_tool() {
    let h = Home::new();
    let request = json!({ "tokensIn": 10, "tokensOut": 5, "cacheReads": 100, "cacheWrites": 20, "cost": 0.01 }).to_string();
    let task = json!([{ "ts": 1_796_000_000_000_i64, "type": "say", "say": "api_req_started", "text": request,
        "modelInfo": { "modelId": "claude-sonnet-5-6" } }, { "ts": 1, "say": "text", "text": "hello" }]);
    h.write(".config/Code/User/globalStorage/saoudrizwan.claude-dev/tasks/1/ui_messages.json", task.to_string());
    let session = json!({ "messages": [{ "ts": 1_796_000_001_000_i64, "modelInfo": { "id": "claude-sonnet-5-6" },
        "metrics": { "inputTokens": 100, "outputTokens": 6, "cacheReadTokens": 50, "cacheWriteTokens": 0 } }] });
    h.write(".cline/data/sessions/s/s.messages.json", session.to_string());
    assert_eq!(sums(&h.read(Tool::Cline)), [2, 60, 11, 150, 20]);
}

#[test]
fn grok_splits_a_turn_by_model() {
    let h = Home::new();
    let turn = |id: &str| {
        json!({ "timestamp": 1_796_000_000, "method": "session/update", "params": { "sessionId": "s", "update": {
            "sessionUpdate": "turn_completed", "prompt_id": id, "usage": { "inputTokens": 1100, "outputTokens": 60,
            "modelUsage": {
                "grok-4.5-build": { "inputTokens": 1000, "outputTokens": 50, "cachedReadTokens": 400,
                    "cacheCreationTokens": 100, "reasoningTokens": 20, "modelCalls": 3 },
                "secret-model": { "inputTokens": 100, "outputTokens": 10, "costUsdTicks": 5_000_000_000_i64 } } } },
            "_meta": { "eventId": "e", "agentTimestampMs": 1_796_000_000_123_i64 } } })
    };
    h.write(".grok/sessions/%2Fhome/s/updates.jsonl", lines(&[turn("p1"), turn("p1"), turn("p2")]));
    let r = h.read(Tool::Grok);
    assert_eq!(sums(&r), [8, 1200, 120, 800, 200]);
    assert_eq!(r.total.unpriced_tokens, 0);
    let secret = r.rows.iter().find(|r| r.key == "secret-model").unwrap();
    assert!((secret.totals.cost - 1.0).abs() < 1e-9);
}

#[test]
fn kimi_reads_the_old_and_the_new_tool() {
    let h = Home::new();
    let status = json!({ "timestamp": 1_796_000_000.5, "message": { "type": "StatusUpdate", "payload": { "message_id": "m",
        "token_usage": { "input_other": 100, "input_cache_read": 25, "input_cache_creation": 10, "output": 40 } } } });
    h.write(".kimi/sessions/hash/s/wire.jsonl", lines(&[status]));
    let record = |scope: &str| {
        json!({ "type": "usage.record", "time": 1_796_000_001_000_i64, "model": "fast", "usageScope": scope,
            "usage": { "inputOther": 1, "output": 2, "inputCacheRead": 3, "inputCacheCreation": 4 } })
    };
    let log = [json!({ "type": "llm.request", "modelAlias": "fast", "model": "k3.1-pro" }), record("turn"), record("session")];
    h.write(".kimi-code/sessions/wd/session_1/agents/main/wire.jsonl", lines(&log));
    let r = h.read(Tool::Kimi);
    assert_eq!(sums(&r), [2, 101, 42, 28, 14]);
    assert_eq!(r.unpriced_models, ["kimi-for-coding"]);
}

#[test]
fn kimi_forks_count_once() {
    let h = Home::new();
    let status = |id: Option<&str>, at: f64| json!({ "timestamp": at, "message": { "type": "StatusUpdate", "payload":
        { "message_id": id, "token_usage": { "input_other": 100, "output": 40 } } } });
    let (a, b, c) = (status(Some("m"), 1_796_000_000.5), status(None, 1_796_000_001.5), status(Some("n"), 1_796_000_002.5));
    h.write(".kimi/sessions/hash/one/wire.jsonl", lines(&[a.clone(), b.clone()]));
    h.write(".kimi/sessions/hash/two/wire.jsonl", lines(&[a, b, c]));
    assert_eq!(sums(&h.read(Tool::Kimi)), [3, 300, 120, 0, 0]);
}

#[test]
fn one_hour_cache_writes_cost_more() {
    let h = Home::new();
    h.write(".openclaw/agents/main/sessions/s.jsonl", lines(&[json!({ "type": "message", "id": "a",
        "timestamp": "2026-12-01T10:00:00Z", "message": { "role": "assistant", "model": "claude-opus-5-6",
        "usage": { "input": 0, "output": 0, "cacheWrite": 1_000_000, "cacheWrite1h": 1_000_000 } } })]));
    h.write(".commandcode/projects/p/s.jsonl", lines(&[json!({ "type": "message", "id": "a",
        "timestamp": "2026-12-01T10:00:00Z", "model": "claude-opus-5-6",
        "message": { "role": "assistant", "meta": { "messageId": "m" } },
        "usage": { "inputTokens": 1_000_000, "cacheWriteTokens": 1_000_000, "cacheWriteTokens1h": 1_000_000 } })]));
    for tool in [Tool::OpenClaw, Tool::CommandCode] {
        let total = h.read(tool).total;
        assert_eq!(total.tokens.cache_write, 1_000_000);
        assert!((total.cost - 8.0).abs() < 1e-9, "{tool:?} {}", total.cost);
    }
}

#[test]
fn openclaw_does_not_count_moved_sessions_twice() {
    let h = Home::new();
    let answer = |id: &str| {
        json!({ "type": "message", "id": id, "timestamp": "2026-12-01T10:00:00Z", "message": { "role": "assistant",
            "provider": "anthropic", "model": "claude-opus-5-6",
            "usage": { "input": 1, "output": 2, "cacheRead": 3, "cacheWrite": 4, "cost": { "total": 0.1 } } } })
    };
    h.write(".openclaw/agents/main/sessions/s.jsonl.deleted.2026", lines(&[answer("a"), answer("b")]));
    let db = Connection::open(h.path(".openclaw/agents/main/agent/openclaw-agent.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE transcript_events (session_id TEXT, seq INTEGER, event_json TEXT, created_at INTEGER, event_zstd BLOB)",
    )
    .unwrap();
    let level = ruzstd::encoding::CompressionLevel::Fastest;
    let packed = ruzstd::encoding::compress_to_vec(answer("c").to_string().as_bytes(), level);
    db.execute("INSERT INTO transcript_events VALUES ('s', 1, ?1, 1, NULL)", [answer("b").to_string()]).unwrap();
    db.execute("INSERT INTO transcript_events VALUES ('s', 2, NULL, 2, ?1)", [packed]).unwrap();
    assert_eq!(sums(&h.read(Tool::OpenClaw)), [3, 3, 6, 9, 12]);
}

#[test]
fn hermes_reads_every_profile() {
    let h = Home::new();
    for path in [".hermes/state.db", ".hermes/profiles/coder/state.db"] {
        let db = Connection::open(h.path(path)).unwrap();
        db.execute_batch(
            "CREATE TABLE sessions (id TEXT, model TEXT, started_at REAL, input_tokens INTEGER, output_tokens INTEGER,
                cache_read_tokens INTEGER, cache_write_tokens INTEGER, reasoning_tokens INTEGER, estimated_cost_usd REAL)",
        )
        .unwrap();
        db.execute("INSERT INTO sessions VALUES (?1, 'my-model', 1796000000.5, 10, 20, 30, 40, 5, 0.25)", [path]).unwrap();
    }
    let r = h.read(Tool::Hermes);
    assert_eq!(sums(&r), [2, 20, 40, 60, 80]);
    assert!((r.total.cost - 0.5).abs() < 1e-9);
}

#[test]
fn hermes_tells_requests_and_projects() {
    let h = Home::new();
    let db = Connection::open(h.path(".hermes/state.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE sessions (id TEXT, model TEXT, started_at REAL, input_tokens INTEGER, output_tokens INTEGER,
            cwd TEXT, api_call_count INTEGER);
         INSERT INTO sessions VALUES ('a', 'claude-opus-5-6', 1796000000.5, 10, 20, '/work/app', 25);
         INSERT INTO sessions VALUES ('b', 'claude-opus-5-6', 1796000001.5, 10, 20, NULL, 0);",
    )
    .unwrap();
    let mut s = h.scanner(&[Tool::Hermes], false);
    s.refresh();
    assert_eq!(sums(&report(&s, GroupBy::Tool)), [26, 20, 40, 0, 0]);
    let projects = report(&s, GroupBy::Project);
    let app = projects.rows.iter().find(|r| r.key.ends_with("app")).unwrap();
    assert_eq!(app.totals.requests, 25);
}

#[test]
fn zcode_counts_completed_requests() {
    let h = Home::new();
    let db = Connection::open(h.path(".zcode/cli/db/db.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE model_usage (id TEXT, session_id TEXT, started_at INTEGER, model_id TEXT, status TEXT,
            input_tokens INTEGER, output_tokens INTEGER, cache_read_input_tokens INTEGER, cache_creation_input_tokens INTEGER);
         INSERT INTO model_usage VALUES ('a', 's', 1796000000000, 'glm-5.4', 'completed', 100, 10, 60, 5);
         INSERT INTO model_usage VALUES ('b', 's', 1796000001000, 'glm-5.4', 'running', 7, 0, 0, 0);",
    )
    .unwrap();
    let mut s = h.scanner(&[Tool::ZCode], false);
    s.refresh();
    let read = |s: &tokhog_core::Scanner| sums(&report(s, tokhog_core::GroupBy::Model));
    assert_eq!(read(&s), [1, 35, 10, 60, 5]);
    db.execute_batch("UPDATE model_usage SET status = 'completed', output_tokens = 3 WHERE id = 'b'").unwrap();
    drop(db);
    s.refresh();
    assert_eq!(read(&s), [2, 42, 13, 60, 5]);
}

/// Writes one protobuf field.
fn number(field: u64, n: u64) -> Vec<u8> {
    [varint(field << 3), varint(n)].concat()
}

fn bytes(field: u64, b: &[u8]) -> Vec<u8> {
    [&varint(field << 3 | 2)[..], &varint(b.len() as u64), b].concat()
}

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = vec![];
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
    out
}

#[test]
fn antigravity_reads_protobuf_rows_and_counts_retries() {
    let usage = |id: &str, input: u64| {
        [number(2, input), number(3, 50), number(5, 900), number(9, 20), number(10, 30), bytes(11, id.as_bytes())].concat()
    };
    let time = bytes(9, &bytes(4, &[number(1, 1_796_000_000), number(2, 500_000_000)].concat()));
    let retry = |u: &[u8]| bytes(17, &bytes(2, u));
    let first = [
        bytes(4, &usage("r1", 100)),
        retry(&usage("r0", 70)),
        retry(&usage("r1", 100)),
        time,
        bytes(21, b"Gemini 3.8 Flash (High)"),
    ]
    .concat();
    let second = bytes(4, &usage("r2", 200)); // Without model and time.

    let h = Home::new();
    let db = Connection::open(h.path(".gemini/antigravity/conversations/c1.db")).unwrap();
    db.execute_batch("CREATE TABLE gen_metadata (idx INTEGER, data BLOB)").unwrap();
    for (i, chat) in [first, second].iter().enumerate() {
        db.execute("INSERT INTO gen_metadata VALUES (?1, ?2)", params![i as i64, bytes(1, chat)]).unwrap();
    }
    let r = h.read(Tool::Antigravity);
    assert_eq!(sums(&r), [3, 370, 150, 2700, 0]);
    assert_eq!(keys(&r), ["gemini-3.8-flash"]);
    assert_eq!(r.rows[0].first.as_millisecond(), 1_796_000_000_500);
}

#[test]
fn command_code_leaves_forks_and_side_files_out() {
    let h = Home::new();
    let answer = json!({ "type": "message", "id": "ab12", "timestamp": "2026-12-01T10:00:00Z", "model": "deepseek/deepseek-v4-pro",
        "message": { "role": "assistant", "content": [], "meta": { "messageId": "long-id" } },
        "usage": { "inputTokens": 100, "outputTokens": 10, "cacheReadTokens": 70, "cacheWriteTokens": 5, "costUsd": 0.2 } });
    for name in ["s", "fork", "s.checkpoints"] {
        h.write(&format!(".commandcode/projects/p/{name}.jsonl"), lines(std::slice::from_ref(&answer)));
    }
    assert_eq!(sums(&h.read(Tool::CommandCode)), [1, 25, 10, 70, 5]);
}

#[test]
fn muse_reads_sub_agents_too() {
    let h = Home::new();
    let done = |at: i64| {
        json!({ "recorded_at": at, "payload_type": "runtime.session", "payload": { "kind": "run", "event":
            { "kind": "model_completed", "model": "muse-spark-1.3", "duration_ms": 5, "usage": { "input_tokens": 100,
              "output_tokens": 20, "cached_tokens": 60, "cache_read_tokens": 60, "cache_write_tokens": 0, "reasoning_tokens": 8 } } } })
    };
    h.write(".local/share/muse/sessions/2026/12/01/s/session.jsonl", lines(&[done(1_796_000_000_000_000)]));
    h.write(".local/share/muse/sessions/2026/12/01/s/subagent/c/session.jsonl", lines(&[done(1_796_000_001_000_000)]));
    let r = h.read(Tool::Muse);
    assert_eq!(sums(&r), [2, 80, 40, 120, 0]);
    assert_eq!(r.rows[0].first.as_second(), 1_796_000_000);
    assert_eq!(r.total.unpriced_tokens, 0);
}

#[test]
fn deepseek_harness_counts_every_format_and_fork_once() {
    let h = Home::new();
    let usage = json!({ "inputTokens": 100, "outputTokens": 20, "cacheReadTokens": 30, "cacheWriteTokens": 5 });
    let log = [
        json!({ "type": "session", "version": 2, "id": "a", "createdAt": 1 }),
        json!({ "type": "request/header", "seq": 1, "time": 1, "data": { "header": { "config": { "model": "deepseek-flash" } } } }),
        json!({ "type": "assistant/message", "seq": 2, "time": 1_796_000_000_000_i64, "data": { "usage": usage } }),
        json!({ "type": "assistant/attempt", "seq": 3, "time": 1_796_000_001_000_i64, "data": { "stream": [
            { "type": "chunk", "chunk": { "type": "usage", "usage": usage } }, { "type": "text-chunks" }] } }),
    ];
    let packed: Vec<u8> = log
        .iter()
        .flat_map(|l| {
            let level = ruzstd::encoding::CompressionLevel::Fastest;
            ruzstd::encoding::compress_to_vec(format!("{l}\n").as_bytes(), level)
        })
        .collect();
    // The last write was cut off.
    let cut = [&packed[..], &packed[..9]].concat();
    h.write(".dsh/sessions/--p--/a/session.v2.jsonl.zstd", cut);
    h.write(".dsh/sessions/--p--/a/session.jsonl", lines(&log));
    h.write(".dsh/sessions/--p--/fork/session.v2.jsonl", lines(&log[..3]));
    let r = h.read(Tool::DeepSeek);
    assert_eq!(sums(&r), [2, 200, 40, 60, 10]);
    assert_eq!(keys(&r), ["deepseek-flash"]);
}

#[test]
fn lm_studio_finds_answers_in_its_text_log() {
    let h = Home::new();
    let log = r#"[2026-12-01 10:00:00][INFO][qwen-local] Received request: {"messages":[{"content":"\"usage\": {"}]}
[2026-12-01 10:00:02][INFO][qwen-local] Generated prediction:  {
  "id": "chatcmpl-1",
  "object": "chat.completion",
  "model": "qwen-local",
  "choices": [ { "message": { "content": "[2019-01-01 00:00:00] said \"id\": 5" } } ],
  "usage": {
    "prompt_tokens": 100,
    "completion_tokens": 20,
    "total_tokens": 120,
    "completion_tokens_details": {
      "reasoning_tokens": 3
    },
    "prompt_tokens_details": {
      "cached_tokens": 40
    }
  }
}
[2026-12-01 10:00:09][INFO][qwen-local] Final response: {"id":"resp_2","model":"qwen-local","usage":{"input_tokens":7,"output_tokens":3}}
"#;
    h.write(".lmstudio/server-logs/2026-12/2026-12-01.1.log", log);
    let r = h.read(Tool::LmStudio);
    assert_eq!(sums(&r), [2, 67, 23, 40, 0]);
    assert_eq!(r.total.tokens.reasoning, 3);
    // It runs on this computer, so it costs nothing.
    assert_eq!((r.total.cost, r.total.unpriced_tokens), (0.0, 0));
}

#[test]
fn minimax_reads_shortened_history_once() {
    let h = Home::new();
    let answer = |id: &str| {
        json!({ "message_id": id, "turn_id": "t", "message": { "role": "assistant", "model": "MiniMax-M3", "provider": "minimax",
            "timestamp": 1_796_000_000_000_i64, "usage": { "input": 10, "output": 2, "cacheRead": 5, "cacheWrite": 1 } } })
    };
    let dir = ".minimax/v2/sessions/2026/12/01/1000-session_s";
    h.write(&format!("{dir}/messages.jsonl"), lines(&[answer("msg-2"), answer("msg-3")]));
    h.write(&format!("{dir}/snapshots/g000000000000--x.jsonl"), lines(&[answer("msg-1"), answer("msg-2")]));
    assert_eq!(sums(&h.read(Tool::MiniMax)), [3, 30, 6, 15, 3]);
}

#[test]
fn vibe_reads_both_layouts() {
    let h = Home::new();
    let old = json!({ "session_id": "old", "start_time": "2026-12-01T10:00:00", "config": { "active_model": "mistral-medium-3.5" },
        "stats": { "session_prompt_tokens": 100, "session_completion_tokens": 10, "session_cached_tokens": 60 } });
    h.write(".vibe/logs/session/session_1/meta.json", old.to_string());
    let dir = ".vibe/logs/session/unified/new";
    h.write(&format!("{dir}/meta.json"), json!({ "session_id": "new", "start_time": "2026-12-01T10:00:00Z" }).to_string());
    h.write(&format!("{dir}/CURRENT"), json!({ "generation": "0002" }).to_string());
    let running = |input: u64| json!({ "session": { "tokenUsage": { "inputTokens": input, "outputTokens": 9, "cachedInputTokens": 50 } } });
    h.write(&format!("{dir}/generations/0002/projection-state.json"), json!({ "snapshot": running(200) }).to_string());
    let mut s = h.scanner(&[Tool::Vibe], false);
    s.refresh();
    let read = |s: &tokhog_core::Scanner| sums(&report(s, tokhog_core::GroupBy::Model));
    assert_eq!(read(&s), [2, 190, 19, 110, 0]);
    // The journal goes on without `meta.json` changing.
    let step = json!({ "type": "projection_delta", "payload": { "delta": [{ "op": "set_envelope", "state": running(260) }] } });
    h.write(&format!("{dir}/journal/0003.jsonl"), lines(&[step]));
    assert!(s.refresh().changed);
    assert_eq!(read(&s), [2, 250, 19, 110, 0]);
}

#[test]
fn cursor_counts_only_what_was_imported() {
    let h = Home::new();
    let head = "Date,Kind,Model,Max Mode,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Total Tokens,Cost\n";
    let a = "\"2026-11-13T18:36:05.846Z\",\"Included\",\"auto\",\"No\",\"28342\",\"775\",\"105891\",\"21282\",\"156290\",\"0.19\"\n";
    let b = "\"2026-11-13T18:36:09.000Z\",\"On-Demand\",\"gpt-6.2-sol\",\"No\",\"0\",\"10\",\"0\",\"5\",\"15\",\"$0.01\"\n";
    let data = h.env().data_dir().join("cursor");
    std::fs::create_dir_all(&data).unwrap();
    // Two exports whose days overlap. Equal rows within one are two requests.
    std::fs::write(data.join("november.csv"), format!("{head}{a}")).unwrap();
    std::fs::write(data.join("all.csv"), format!("{head}{a}{b}{b}")).unwrap();
    let team = json!({ "timestamp": "1796000000000", "model": "composer-2", "conversationId": "c",
        "tokenUsage": { "inputTokens": 1, "outputTokens": 2, "cacheReadTokens": 3, "cacheWriteTokens": 4, "totalCents": 50.0 } });
    // The first row of an export, as the team key gives it.
    let at = "2026-11-13T18:36:05.846Z".parse::<jiff::Timestamp>().unwrap().as_millisecond().to_string();
    let same = json!({ "timestamp": at, "model": "auto", "conversationId": "c", "tokenUsage":
        { "inputTokens": 775, "outputTokens": 21282, "cacheReadTokens": 105_891, "cacheWriteTokens": 28342 } });
    std::fs::write(data.join("team.jsonl"), lines(&[team, same])).unwrap();
    let r = h.read(Tool::Cursor);
    assert_eq!(sums(&r), [4, 796, 21294, 105894, 28346]);
    assert_eq!(r.total.unpriced_tokens, 0);
}

const MINUTE: i64 = 60_000;

fn limits_line(at: &str, id: &str, five_hours: (f64, i64), week: (f64, i64)) -> serde_json::Value {
    let window = |(used, resets): (f64, i64), minutes: u32| {
        json!({ "used_percent": used, "window_minutes": minutes, "resets_at": resets })
    };
    json!({ "timestamp": at, "type": "event_msg", "payload": { "type": "token_count", "info": null, "rate_limits": {
        "limit_id": id, "limit_name": null, "plan_type": "plus",
        "primary": window(five_hours, 300), "secondary": window(week, 10_080), "credits": { "balance": "0" },
    }}})
}

#[test]
fn codex_tells_its_plan_limits() {
    let h = Home::new();
    let ms = |at: &str| at.parse::<jiff::Timestamp>().unwrap().as_millisecond();
    let (five, week) = (ms("2026-12-20T15:00:00Z"), ms("2026-12-25T00:00:00Z"));
    let line = |at: &str, a: f64, b: f64| limits_line(at, "codex", (a, five / 1000), (b, week / 1000));
    h.write(
        ".codex/sessions/rollout-a.jsonl",
        lines(&[
            codex("session_meta", json!({ "id": "a", "cwd": "/work/app" })),
            line("2026-12-20T11:00:00Z", 10.0, 40.0),
            line("2026-12-20T12:00:00Z", 40.0, 45.0),
            json!({ "timestamp": "2026-12-20T12:30:00Z", "type": "event_msg", "payload":
                { "type": "token_count", "rate_limits": { "limit_id": "premium", "primary": null, "secondary": null }}}),
            line("2026-12-20T13:00:00Z", 40.0, 45.0),
        ]),
    );
    // A fork repeats its parent's old news under a new time.
    h.write(
        ".codex/sessions/rollout-b.jsonl",
        lines(&[
            codex("session_meta", json!({ "id": "b", "forked_from_id": "a" })),
            line("2026-12-20T13:30:00Z", 10.0, 40.0),
        ]),
    );
    let mut live = Live::open_in(h.env(), h.path("data/x").parent().unwrap().to_owned(), vec![Tool::Codex]);
    live.refresh();
    let found = live.limits_at(ms("2026-12-20T13:00:00Z"));
    let brief: Vec<_> = found.iter().map(|l| (l.window, l.used_percent, l.resets_at, l.forecast)).collect();
    assert_eq!(
        brief,
        [
            (Window::FiveHour, 40.0, Some(five), Forecast::Lasts),
            (Window::Week, 45.0, Some(week), Forecast::Unknown),
        ]
    );
    assert_eq!(found[0].plan.as_deref(), Some("plus"));
    assert_eq!(found[0].seen_at, ms("2026-12-20T13:00:00Z"));
    assert_eq!(found[0].began_at, Some(five - 300 * MINUTE));

    // A direct answer is newer. The other two limits stay in place around it.
    let answer = |tool, id: &str, minutes, used_percent, resets_at| Answer {
        tool, id: id.into(), name: None, plan: None, minutes, used_percent, resets_at,
    };
    let now = ms("2026-12-20T14:00:00Z");
    live.tell_at(&[answer(Tool::Codex, "codex", 300, 90.0, Some(five + 3000)), answer(Tool::Codex, "codex", 10_080, 50.0, Some(week))], now).unwrap();
    live.tell_at(&[answer(Tool::Claude, "session", 300, 0.0, None), answer(Tool::Claude, "weekly_all", 10_080, 7.0, Some(week))], now).unwrap();
    let again = Live::open_in(h.env(), h.path("data/x").parent().unwrap().to_owned(), vec![Tool::Codex]);
    let found = again.limits_at(now);
    let brief: Vec<_> = found.iter().map(|l| (l.tool, l.window, l.used_percent, l.resets_at.is_some())).collect();
    assert_eq!(
        brief,
        [
            (Tool::Claude, Window::FiveHour, 0.0, false),
            (Tool::Claude, Window::Week, 7.0, true),
            (Tool::Codex, Window::FiveHour, 90.0, true),
            (Tool::Codex, Window::Week, 50.0, true),
        ]
    );
    drop(found);
    let found = live.limits_at(now);
    assert_eq!((found.len(), found[2].used_percent), (4, 90.0));
    assert_eq!(found[2].forecast, Forecast::RunsOut(now + 12 * MINUTE));
}

#[test]
fn projects_sessions_and_savings_come_from_the_same_logs() {
    let h = Home::new();
    let line = |n: u64, session: &str, folder: &str, minute: u64, output: u64| {
        json!({ "type": "assistant", "sessionId": session, "cwd": folder, "requestId": format!("r{n}"),
            "timestamp": format!("2026-12-20T{:02}:{:02}:00Z", minute / 60, minute % 60),
            "message": { "id": format!("m{n}"), "model": "claude-opus-5-6",
                "usage": { "input_tokens": 0, "output_tokens": output, "cache_read_input_tokens": 1_000_000 }}})
    };
    // $0.20 for reading the cache, $0.20 more for the answer.
    let mut all: Vec<_> = (0..40).map(|n| line(n, "old", "/work/old", n * 10, 10_000)).collect();
    all.push(line(50, "old", "/work/old/deeper", 401, 10_000));
    h.write(".claude/projects/p/old.jsonl", lines(&all));
    h.write(".claude/projects/p/new.jsonl", lines(&[line(100, "new", "/work/new", 455, 200_000)]));
    let mut live = Live::open_in(h.env(), h.path("data/x").parent().unwrap().to_owned(), vec![Tool::Claude]);
    live.refresh();

    let now: jiff::Timestamp = "2026-12-20T07:40:00Z".parse().unwrap();
    let shot = live.snapshot_at(&now.to_zoned(jiff::tz::TimeZone::UTC));
    let names: Vec<_> = shot.all.by_project.iter().map(|(p, _)| p.name.as_str()).collect();
    assert_eq!(names, ["old", "new"]);
    let saved = shot.all.by_project[1].1.cache_saved_usd.unwrap();
    assert!((saved - 3.8).abs() < 1e-9, "{saved}");

    let list = live.sessions_at(std::time::Duration::from_secs(1800), now.as_millisecond());
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id.as_str(), list[0].project.name.as_str()), ("new", "new"));
    assert!((list[0].last_ten_minutes.cost_usd.unwrap() - 4.2).abs() < 1e-9);
    assert!((list[0].spike_over_usd.unwrap() - 0.4).abs() < 1e-9);
}

#[test]
fn the_story_tells_days_hours_and_years() {
    let h = Home::new();
    let line = |n: u64, session: &str, at: &str, model: &str| {
        json!({ "type": "assistant", "sessionId": session, "requestId": format!("r{n}"), "timestamp": at,
            "message": { "id": format!("m{n}"), "model": model,
                "usage": { "input_tokens": 100, "output_tokens": 10 }}})
    };
    let first = [
        line(1, "a", "2025-12-31T21:30:00Z", "claude-opus-5-6"),
        // Already the new year two hours to the east.
        line(2, "a", "2025-12-31T22:30:00Z", "claude-opus-5-6"),
        line(3, "a", "2026-01-01T12:00:00Z", "claude-haiku-5-5"),
    ];
    h.write(".claude/projects/p/a.jsonl", lines(&first));
    h.write(".claude/projects/p/b.jsonl", lines(&[line(4, "b", "2026-01-01T12:20:00Z", "claude-haiku-5-5")]));
    let mut live = Live::open_in(h.env(), h.path("data/x").parent().unwrap().to_owned(), vec![Tool::Claude]);
    live.refresh();
    let story = live.story(&jiff::tz::TimeZone::fixed(jiff::tz::offset(2)));

    let days: Vec<_> = story.days.iter().map(|d| (d.date.to_string(), d.totals.tokens.total())).collect();
    assert_eq!(days, [("2025-12-31".to_owned(), 110), ("2026-01-01".to_owned(), 330)]);
    assert_eq!(story.days[1].tools, [(Tool::Claude, 330)]);
    assert_eq!((story.days[0].hours[23], story.days[1].hours[0], story.days[1].hours[14]), (1, 1, 2));
    let year = &story.years[1];
    assert_eq!((year.year, year.sessions), (2026, 2));
    assert_eq!(year.models, [("claude-haiku-5-5".to_owned(), 220), ("claude-opus-5-6".to_owned(), 110)]);
}
