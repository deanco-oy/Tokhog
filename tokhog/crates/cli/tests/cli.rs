use std::process::{Command, Output};

use serde_json::{Value, json};

fn run(home: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tokhog"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home.join("local"))
        .env("SYSTEMROOT", std::env::var_os("SYSTEMROOT").unwrap_or_default())
        .output()
        .unwrap()
}

fn home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".claude/projects/p");
    std::fs::create_dir_all(&dir).unwrap();
    let line = json!({ "sessionId": "abc", "timestamp": "2026-12-01T10:00:00Z", "requestId": "r", "message":
        { "id": "m", "model": "claude-opus-5-6", "usage": { "input_tokens": 1_000_000, "output_tokens": 100_000 } } });
    std::fs::write(dir.join("abc.jsonl"), format!("{line}\n")).unwrap();
    home
}

fn text(o: &Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout.clone()).unwrap()
}

#[test]
fn prints_every_view() {
    let home = home();
    for (view, key) in [("daily", "2026-12-01"), ("monthly", "2026-12"), ("models", "claude-opus-5-6"),
        ("sessions", "abc"), ("tools", "Claude Code")]
    {
        let out = text(&run(home.path(), &[view, "--utc"]));
        assert!(out.contains(key) && out.contains("  1.0M "), "{out}");
        let out = text(&run(home.path(), &[view, "--utc", "--exact"]));
        assert!(out.contains(key) && out.contains("1,000,000") && out.contains("$6.00"), "{out}");
    }
    assert!(text(&run(home.path(), &["sources"])).contains("Claude Code: 1 requests"));
}

#[test]
fn forgets_deleted_logs_only_when_told_to() {
    let home = home();
    let requests = || text(&run(home.path(), &["tools", "--exact"])).contains("1,000,000");
    assert!(requests());
    std::fs::remove_file(home.path().join(".claude/projects/p/abc.jsonl")).unwrap();
    assert!(text(&run(home.path(), &["forget-deleted"])).starts_with("1 deleted log with 1100000 tokens"));
    assert!(requests());
    assert!(text(&run(home.path(), &["forget-deleted", "--yes"])).starts_with("Forgot 1"));
    assert!(!requests());
}

#[test]
fn forgets_only_the_tools_named_and_refuses_what_it_would_ignore() {
    let home = home();
    let log = home.path().join(".codex/sessions/2026/12/01/rollout-1.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let u = json!({ "input_tokens": 77, "cached_input_tokens": 0, "output_tokens": 5, "total_tokens": 82 });
    let lines = [
        json!({ "timestamp": "2026-12-01T10:00:00Z", "type": "session_meta", "payload": { "id": "t" } }),
        json!({ "timestamp": "2026-12-01T10:00:01Z", "type": "event_msg", "payload": { "type": "token_count",
            "info": { "total_token_usage": u, "last_token_usage": u } } }),
    ];
    std::fs::write(&log, lines.map(|l| format!("{l}\n")).concat()).unwrap();
    text(&run(home.path(), &["tools"]));
    std::fs::remove_file(&log).unwrap();
    std::fs::remove_file(home.path().join(".claude/projects/p/abc.jsonl")).unwrap();
    text(&run(home.path(), &["tools"]));
    assert!(!run(home.path(), &["forget-deleted", "--yes", "--since", "2026-12-05"]).status.success());
    let done = text(&run(home.path(), &["forget-deleted", "--yes", "--tool", "codex"]));
    assert!(done.starts_with("Forgot 1 deleted log with 82 tokens"), "{done}");
    let left = text(&run(home.path(), &["tools", "--exact"]));
    assert!(left.contains("Claude Code") && !left.contains("Codex"), "{left}");
    // A damaged file is not the same as nothing to forget.
    let kept = env_of(home.path()).data_dir().join("kept.bin");
    std::fs::write(&kept, "garbage").unwrap();
    let out = run(home.path(), &["forget-deleted"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("damaged"), "{out:?}");
    // It is put aside, and whoever wants everything forgotten should know where.
    let done = text(&run(home.path(), &["forget-deleted", "--yes"]));
    assert!(done.contains(&kept.with_file_name("kept.damaged").display().to_string()), "{done}");
}

#[test]
fn prints_json_and_filters() {
    let home = home();
    let get = |args: &[&str]| -> Value { serde_json::from_str(&text(&run(home.path(), args))).unwrap() };
    let all = get(&["--json", "--utc"]);
    assert_eq!(all["rows"][0]["day"], "2026-12-01");
    assert_eq!(all["total"]["output_tokens"], 100_000);
    assert_eq!(get(&["--json", "--since", "2026-12-03"])["total"]["requests"], 0);
    assert_eq!(get(&["--json", "--tool", "codex,gemini"])["total"]["requests"], 0);
    assert!(!run(home.path(), &["--tool", "nothing"]).status.success());
}

#[test]
fn imports_a_cursor_export_and_deletes_it_again() {
    let home = home();
    let file = home.path().join("usage.csv");
    std::fs::write(&file, "Date,Model,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Total Tokens,Cost\n\
        2026-12-02T10:00:00Z,composer-2,0,5,0,2,7,$0.10\n").unwrap();
    text(&run(home.path(), &["cursor", "import", file.to_str().unwrap()]));
    assert!(text(&run(home.path(), &["tools"])).contains("Cursor"));
    // Without a key nothing is sent anywhere.
    if cfg!(target_os = "linux") {
        let out = run(home.path(), &["cursor", "sync"]);
        assert!(String::from_utf8_lossy(&out.stderr).contains("no Cursor team key"));
        text(&run(home.path(), &["cursor", "disconnect"]));
        assert!(!text(&run(home.path(), &["tools"])).contains("Cursor"));
    }
}

#[test]
fn shows_the_last_30_days_unless_asked() {
    let home = home();
    let lines: String = (1..=28).flat_map(|d| [(9, d), (10, d)]).map(|(m, d)| {
        json!({ "sessionId": "s", "timestamp": format!("2026-{m:02}-{d:02}T10:00:00Z"), "requestId": "r", "message":
            { "id": format!("{m}-{d}"), "model": "claude-opus-5-6", "usage": { "input_tokens": 1, "output_tokens": 1 } } })
        .to_string() + "\n"
    }).collect();
    std::fs::write(home.path().join(".claude/projects/p/more.jsonl"), lines).unwrap();
    let out = text(&run(home.path(), &["--utc"]));
    assert!(out.contains("These 30") && out.contains("All time") && out.contains("27 earlier days"), "{out}");
    assert!(!out.contains("2026-09-27") && out.contains("2026-09-28"), "{out}");
    for args in [["--utc", "--all"], ["--utc", "--since=2026-01-01"]] {
        assert!(text(&run(home.path(), &args)).contains("2026-09-01"));
    }
}

#[test]
fn a_narrow_terminal_cuts_names_but_no_numbers() {
    // The width is only used for a person, so this asks the table itself.
    let long = "a-model-with-a-name-that-goes-on-and-on-and-on-and-on-and-on";
    let home = home();
    let line = json!({ "sessionId": "s", "timestamp": "2026-12-02T10:00:00Z", "requestId": "r2", "message":
        { "id": "m2", "model": long, "usage": { "input_tokens": 1, "output_tokens": 1 } } });
    std::fs::write(home.path().join(".claude/projects/p/more.jsonl"), line.to_string() + "\n").unwrap();
    if cfg!(target_os = "linux") {
        // `script` gives the program a terminal.
        let program = env!("CARGO_BIN_EXE_tokhog");
        let out = std::process::Command::new("script")
            .args(["-qec", &format!("{program} sessions --utc"), "/dev/null"])
            .env("HOME", home.path())
            .env("COLUMNS", "40")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CACHE_HOME")
            .output();
        let Ok(out) = out else { return }; // Not installed.
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        // Below the table it is named in full, as one without a known price.
        let table = out.split("? No price").next().unwrap();
        assert!(table.contains("Total") && table.contains("2026-12-02") && !table.contains(long), "{out}");
    }
}

#[test]
fn sessions_fit_a_usual_terminal() {
    let home = home();
    let line = json!({ "sessionId": "0123abcd-0123-0123-0123-0123456789ab", "timestamp": "2026-12-02T10:00:00Z", "requestId": "r2",
        "message": { "id": "m2", "model": "claude-opus-5-6", "usage": { "input_tokens": 1_000_000, "output_tokens": 1 } } });
    std::fs::write(home.path().join(".claude/projects/p/more.jsonl"), line.to_string() + "\n").unwrap();
    if cfg!(target_os = "linux") {
        let program = env!("CARGO_BIN_EXE_tokhog");
        let out = std::process::Command::new("script")
            .args(["-qec", &format!("{program} sessions --utc"), "/dev/null"])
            .env("HOME", home.path())
            .env("COLUMNS", "80")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CACHE_HOME")
            .output();
        let Ok(out) = out else { return }; // Not installed.
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.contains("0123abcd") && out.contains("1.0M") && out.contains("$4.00"), "{out}");
        let table = &out[out.find("Last used").unwrap()..];
        assert!(table.lines().all(|l| l.trim_end().chars().count() <= 80), "{out}");
    }
}

#[test]
fn takes_over_the_folder_from_before_the_name() {
    let home = home();
    // The first run makes the folder; put it back under its old name.
    text(&run(home.path(), &["--stats"]));
    let env = env_of(home.path());
    let new = env.cache_dir();
    std::fs::rename(&new, new.with_file_name("toktally")).unwrap();
    let again = run(home.path(), &["--stats"]);
    assert!(String::from_utf8_lossy(&again.stderr).contains("0 read"), "{again:?}");
    assert!(new.exists() && !new.with_file_name("toktally").exists());
}

fn env_of(home: &std::path::Path) -> tokhog_core::Env {
    let local = home.join("local").to_string_lossy().into_owned();
    tokhog_core::Env { home: home.to_owned(), vars: [("LOCALAPPDATA".to_owned(), local)].into(), folders: vec![], removed: vec![] }
}

#[test]
fn knows_its_version_and_stays_offline_without_a_release_address() {
    let home = home();
    let version = text(&run(home.path(), &["--version"]));
    let log = text(&run(home.path(), &["changelog"]));
    assert!(log.starts_with(&format!("## {}\n", version.split_whitespace().last().unwrap())), "{log}");
    if option_env!("TOKHOG_REPOSITORY").is_none() {
        let out = run(home.path(), &["update"]);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("cannot update itself"));
    }
}

#[cfg(unix)]
#[test]
fn a_file_name_cannot_command_the_terminal() {
    let home = home();
    let dir = home.path().join(".gemini/antigravity/conversations");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("\x1b]0;x\x07evil.db"), "not a database".repeat(100)).unwrap();
    let told = run(home.path(), &["tools"]).stderr;
    let told = String::from_utf8_lossy(&told);
    assert!(told.contains("evil.db"), "{told}");
    assert!(!told.contains(['\x1b', '\x07']), "{told:?}");
}
