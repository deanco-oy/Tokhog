//! Folders the person added.

mod common;

use std::fs;

use common::{Home, report, sums};
use serde_json::json;
use tokhog_core::*;

fn line(id: &str) -> String {
    json!({ "type": "assistant", "uuid": id, "sessionId": id, "timestamp": "2026-12-01T10:00:00.000Z", "requestId": id,
        "message": { "id": id, "role": "assistant", "model": "claude-sonnet-5-6", "usage": { "input_tokens": 1, "output_tokens": 1 } } })
    .to_string()
        + "\n"
}

fn scan(h: &Home, env: Env) -> u64 {
    let mut s = Scanner::new(Options {
        env,
        tools: Tool::ALL.to_vec(),
        cache: Some(h.path("cache.bin")),
        kept: Some(h.path("kept.bin")),
        rebuild: false,
    });
    let stats = s.refresh();
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    s.save().unwrap();
    sums(&report(&s, GroupBy::Tool))[0]
}

#[test]
fn added_folders_count_until_they_are_taken_out() {
    let h = Home::new();
    h.write(".claude/projects/p/a.jsonl", line("a"));
    h.write("work/claude/projects/p/b.jsonl", line("b"));
    let mut env = h.env();
    env.vars.insert("LOCALAPPDATA".into(), h.path("local/x").parent().unwrap().to_str().unwrap().into());
    assert_eq!(scan(&h, env.clone()), 1);

    let work = h.dir.path().join("work/claude");
    env.add_folder(Tool::Claude, &work).unwrap();
    assert!(env.add_folder(Tool::Claude, &work.join("projects")).is_err());
    assert!(env.add_folder(Tool::Claude, h.dir.path()).is_err());
    assert!(env.add_folder(Tool::Claude, h.dir.path().parent().unwrap()).is_err());
    // The same files, by mistake also for a tool that reads such names.
    env.add_folder(Tool::Qwen, &work).unwrap();
    assert_eq!(scan(&h, env.clone()), 2);
    assert_eq!(scan(&h, env.clone()), 2);

    let mut again = h.env();
    again.vars.clone_from(&env.vars);
    again.load_folders();
    assert_eq!(again.folders, env.folders);
    // Not taken for deleted logs, which would go on counting.
    env.remove_folder(Tool::Qwen, &work).unwrap();
    env.remove_folder(Tool::Claude, &work).unwrap();
    assert_eq!(scan(&h, env.clone()), 1);
    assert_eq!(scan(&h, env.clone()), 1);

    // One that was deleted in an added folder does.
    env.add_folder(Tool::Claude, &work).unwrap();
    assert_eq!(scan(&h, env.clone()), 2);
    fs::remove_file(work.join("projects/p/b.jsonl")).unwrap();
    assert_eq!(scan(&h, env), 2);
}
