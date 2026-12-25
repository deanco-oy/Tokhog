//! What was counted once stays, whatever happens to the file it came from.

mod common;

use std::fs;

use common::{Home, report, sums};
use serde_json::json;
use tokhog_core::*;

const CLINE: &str = ".cline/data/tasks/1/ui_messages.json";

fn cline(id: i64, input: u64) -> serde_json::Value {
    let request = json!({ "tokensIn": input, "tokensOut": 1 }).to_string();
    json!({ "ts": 1_796_000_000_000_i64 + id, "say": "api_req_started", "text": request,
        "modelInfo": { "modelId": "claude-sonnet-5-6" } })
}

fn claude(id: &str, output: u64) -> String {
    format!(
        r#"{{"type":"assistant","uuid":"{id}","sessionId":"s","timestamp":"2026-12-01T10:00:00.000Z","requestId":"req_{id}","message":{{"id":"msg_{id}","type":"message","role":"assistant","model":"claude-sonnet-5-6","content":[],"usage":{{"input_tokens":10,"output_tokens":{output},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
    ) + "\n"
}

fn codex(output: u64, second: u32) -> String {
    let usage =
        json!({ "input_tokens": 10, "cached_input_tokens": 0, "output_tokens": output, "total_tokens": 10 + output });
    [
        json!({ "timestamp": "2026-12-01T10:00:00.000Z", "type": "turn_context", "payload": { "model": "gpt-6.2-sol" } }),
        json!({ "timestamp": format!("2026-12-01T10:00:{second:02}.000Z"), "type": "event_msg", "payload": { "type": "token_count",
            "info": { "total_token_usage": usage, "last_token_usage": usage } } }),
    ]
    .map(|l| l.to_string() + "\n")
    .concat()
}

fn requests(s: &Scanner) -> u64 {
    sums(&report(s, GroupBy::Tool))[0]
}

#[test]
fn a_document_that_is_half_written_keeps_its_count() {
    let h = Home::new();
    let whole = json!([cline(1, 10), cline(2, 20)]).to_string();
    h.write(CLINE, &whole);
    let mut s = h.scanner(&[Tool::Cline], true);
    s.refresh();
    let before = sums(&report(&s, GroupBy::Tool));
    assert_eq!(before, [2, 30, 2, 0, 0]);

    for cut in [whole.len() / 2, 0] {
        h.write(CLINE, &whole[..cut]);
        s.refresh();
        assert_eq!(sums(&report(&s, GroupBy::Tool)), before);
    }
    // Whole again, with one more.
    h.write(CLINE, json!([cline(1, 10), cline(2, 20), cline(3, 30)]).to_string());
    s.refresh();
    assert_eq!(requests(&s), 3);

    // It stays cut off, and then the tool deletes it.
    h.write(CLINE, "[{\"ts\":1");
    s.refresh();
    fs::remove_file(h.path(CLINE)).unwrap();
    s.refresh();
    assert_eq!(requests(&s), 3);
    s.save().unwrap();
    let mut again = h.scanner(&[Tool::Cline], true);
    again.refresh();
    assert_eq!(requests(&again), 3);
}

#[test]
fn a_document_that_was_never_whole_is_told() {
    let h = Home::new();
    h.write(CLINE, "[{\"ts\":1");
    let mut s = h.scanner(&[Tool::Cline], true);
    assert_eq!(s.refresh().bad_lines, 1);
}

#[test]
fn a_broken_document_is_not_read_for_ever() {
    let h = Home::new();
    h.write(CLINE, json!([cline(1, 10)]).to_string());
    let mut s = h.scanner(&[Tool::Cline], true);
    s.refresh();
    h.write(CLINE, "[{\"ts\":1");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options().write(true).open(h.path(CLINE)).unwrap().set_modified(old).unwrap();
    assert_eq!(s.refresh().files_read, 1);
    assert_eq!(s.refresh().files_read, 0);
    assert_eq!(requests(&s), 1);
}

#[test]
fn a_packed_log_that_is_cut_off_keeps_its_count() {
    let h = Home::new();
    let pack =
        |text: String| ruzstd::encoding::compress_to_vec(text.as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
    let path = ".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-00000000-0000-0000-0000-000000000001.jsonl.zst";
    let first = pack(codex(5, 1));
    let whole = [first.clone(), pack(codex(7, 2))].concat();
    h.write(path, &whole);
    let mut s = h.scanner(&[Tool::Codex], true);
    s.refresh();
    let before = sums(&report(&s, GroupBy::Tool));
    assert_eq!(before[0], 2);
    h.write(path, &whole[..first.len() + 9]);
    s.refresh();
    assert_eq!(sums(&report(&s, GroupBy::Tool)), before);
}

/// `/proc/self/mem` is a file that opens and then cannot be read.
#[cfg(target_os = "linux")]
#[test]
fn a_read_error_keeps_the_count_and_is_told() {
    let h = Home::new();
    let log = ".claude/projects/p/s.jsonl";
    for (tool, path, text) in
        [(Tool::Claude, log, claude("a", 90)), (Tool::Cline, CLINE, json!([cline(1, 90)]).to_string())]
    {
        h.write(path, &text);
        let mut s = h.scanner(&[tool], true);
        s.refresh();
        let before = sums(&report(&s, GroupBy::Tool));
        assert_eq!(before[0], 1);
        fs::remove_file(h.path(path)).unwrap();
        std::os::unix::fs::symlink("/proc/self/mem", h.path(path)).unwrap();
        assert_eq!(s.refresh().errors.len(), 1, "{tool:?}");
        assert_eq!(sums(&report(&s, GroupBy::Tool)), before, "{tool:?}");
        // Readable again: each line counts once.
        fs::remove_file(h.path(path)).unwrap();
        h.write(path, &text);
        assert!(s.refresh().errors.is_empty());
        assert_eq!(sums(&report(&s, GroupBy::Tool)), before, "{tool:?}");
    }
}

#[test]
fn what_was_forgotten_stays_so_though_a_window_is_open() {
    let h = Home::new();
    let log = ".claude/projects/p/s.jsonl";
    h.write(log, claude("a", 90));
    let mut window = h.scanner(&[Tool::Claude], true);
    window.refresh();
    window.save().unwrap();
    fs::remove_file(h.path(log)).unwrap();
    window.refresh();
    assert_eq!(requests(&window), 1);

    let mut command = h.scanner(&[Tool::Claude], true);
    command.refresh();
    command.forget_deleted().unwrap();
    window.save().unwrap();
    // The window heard of it too.
    window.refresh();
    assert_eq!(requests(&window), 0);

    let mut later = h.scanner(&[Tool::Claude], true);
    later.refresh();
    assert_eq!(requests(&later), 0);

    // The log is back, for example from a backup. Then it counts.
    h.write(log, claude("a", 90));
    later.refresh();
    later.save().unwrap();
    assert_eq!(requests(&later), 1);
}

fn damaged() -> Home {
    let h = Home::new();
    h.write(".claude/projects/p/gone.jsonl", claude("a", 990));
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    s.save().unwrap();
    fs::remove_file(h.path(".claude/projects/p/gone.jsonl")).unwrap();
    s.refresh();
    s.save().unwrap();
    let mut bytes = fs::read(h.path("kept.bin")).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    fs::write(h.path("kept.bin"), &bytes).unwrap();
    h
}

#[test]
fn a_damaged_file_of_deleted_logs_is_told() {
    let h = damaged();
    let mut s = h.scanner(&[Tool::Claude], true);
    let errors = s.refresh().errors;
    assert!(errors.len() == 1 && errors[0].contains("kept.bin"), "{errors:?}");
    // Not only once, as a window looks again and again.
    assert_eq!(s.step(std::time::Duration::from_secs(5)).errors.len(), 1);
    assert!(Home::new().scanner(&[Tool::Claude], true).refresh().errors.is_empty());
}

#[test]
fn forgetting_puts_a_damaged_file_aside() {
    let h = damaged();
    fs::write(h.path("kept.damaged"), "an older one").unwrap();
    let bytes = fs::read(h.path("kept.bin")).unwrap();
    // There has to be something to forget, or nothing is written.
    h.write(".claude/projects/p/other.jsonl", claude("b", 1));
    let mut s = h.scanner(&[Tool::Claude], true);
    s.refresh();
    fs::remove_file(h.path(".claude/projects/p/other.jsonl")).unwrap();
    s.refresh();
    s.forget_deleted().unwrap();
    assert_eq!(fs::read(h.path("kept.damaged")).unwrap(), b"an older one");
    assert_eq!(fs::read(h.path("kept-2.damaged")).unwrap(), bytes);
}
