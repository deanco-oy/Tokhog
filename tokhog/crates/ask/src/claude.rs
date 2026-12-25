//! `claude -p "/usage"` prints the plan's limits without using a model. The
//! shape is described as `SDKUsageReport`, which may still change:
//! <https://code.claude.com/docs/en/agent-sdk/typescript>

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;
use tokhog_core::{Answer, Env, Tool};

use crate::program::{below, on_path, start};
use crate::{Error, time};

const FOREIGN: [&str; 3] = ["CLAUDECODE", "CLAUDE_CODE_", "ANTHROPIC_"];
const LIMIT: Duration = Duration::from_secs(45);

/// Asks the installed Claude Code. It must be signed in by itself.
pub fn claude(env: &Env) -> Result<Vec<Answer>, Error> {
    let program = find(env).ok_or(Error::NotInstalled)?;
    // Signed out, `/usage` says nothing about it.
    let mut status = start(&program, &["auth", "status"], &FOREIGN, LIMIT)?;
    status.end_of_input();
    let mut text = String::new();
    while let Some(line) = status.line()? {
        text += &line;
    }
    if serde_json::from_str::<Value>(&text).is_ok_and(|v| v["loggedIn"] == false) {
        return Err(Error::SignedOut);
    }

    let args = [
        "-p", "/usage", "--output-format", "stream-json", "--verbose",
        // Leaves no session behind, and runs none of the person's own hooks,
        // skills or servers.
        "--no-session-persistence", "--safe-mode", "--strict-mcp-config",
    ];
    let mut usage = start(&program, &args, &FOREIGN, LIMIT)?;
    usage.end_of_input();
    let mut answer = Err(Error::NoPlan);
    while let Some(line) = usage.line()? {
        if let Ok(line) = serde_json::from_str::<Value>(&line)
            && line["usage_report"].is_object()
        {
            answer = Ok(limits(&line["usage_report"]));
        }
    }
    answer.and_then(|list| if list.is_empty() { Err(Error::NoPlan) } else { Ok(list) })
}

fn limits(report: &Value) -> Vec<Answer> {
    let rows = report["rate_limits"]["limits"].as_array().into_iter().flatten();
    rows.filter_map(|row| {
        let kind = row["kind"].as_str()?;
        let minutes = match row["group"].as_str()? {
            "session" => 300,
            "weekly" => 7 * 24 * 60,
            _ => return None,
        };
        let scope = &row["scope"];
        let name = ["model", "surface"].iter().find_map(|s| scope[s]["display_name"].as_str());
        Some(Answer {
            tool: Tool::Claude,
            id: format!("{kind} {}", name.unwrap_or_default()).trim_end().to_owned(),
            name: name.map(str::to_owned),
            plan: None,
            minutes,
            used_percent: row["percent"].as_f64()?,
            resets_at: time(row["resets_at"].as_str()),
        })
    })
    .collect()
}

/// Lets the person sign in with Claude Code's own `claude auth login`, in a
/// window of its own, which goes on in the browser. Returns at once.
pub fn claude_sign_in(env: &Env) -> Result<(), Error> {
    let program = find(env).ok_or(Error::NotInstalled)?;
    #[cfg(target_os = "macos")]
    let mut command = {
        // Only Terminal can show it; it runs a file that ends in `.command`.
        let file = std::env::temp_dir().join("Sign in to Claude Code.command");
        let quoted = program.to_string_lossy().replace('\'', r"'\''");
        std::fs::write(&file, format!("#!/bin/sh\nexec '{quoted}' auth login\n"))?;
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        let mut command = Command::new("open");
        command.arg(file);
        command
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = {
        let mut command = Command::new(program);
        command.args(["auth", "login"]);
        command
    };
    #[cfg(windows)]
    {
        const NEW_WINDOW: u32 = 0x10;
        std::os::windows::process::CommandExt::creation_flags(&mut command, NEW_WINDOW);
    }
    command.spawn()?;
    Ok(())
}

/// The one for the terminal, or else the newest that the desktop app keeps.
fn find(env: &Env) -> Option<PathBuf> {
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let own = env.home.join(".local/bin").join(name);
    on_path("claude").or_else(|| own.is_file().then_some(own)).or_else(|| {
        let folders = if cfg!(windows) {
            vec![
                env.home.join("AppData/Local/Claude-Data"),
                env.home.join("AppData/Roaming/Claude/claude-code"),
            ]
        } else {
            vec![env.home.join("Library/Application Support/Claude/claude-code")]
        };
        folders.iter().flat_map(|f| below(f, name, 5)).next()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_documented_report() {
        let row = |kind: &str, group: &str, percent: u32, resets: Option<&str>, scope: Value| {
            serde_json::json!({ "kind": kind, "group": group, "percent": percent, "resets_at": resets,
                "scope": scope, "severity": "normal", "is_active": false })
        };
        let report = serde_json::json!({ "session": {}, "rate_limits": { "limits": [
            row("session", "session", 0, None, Value::Null),
            row("weekly_all", "weekly", 41, Some("2026-12-27T10:00:00Z"), Value::Null),
            row("weekly_scoped", "weekly", 12, Some("2026-12-27T10:00:00+00:00"),
                serde_json::json!({ "model": { "display_name": "Fable" }, "surface": null })),
            row("new", "yearly", 1, None, Value::Null),
        ]}});
        let list = limits(&report);
        let brief: Vec<_> = list.iter().map(|a| (a.id.as_str(), a.name.as_deref(), a.minutes, a.used_percent)).collect();
        assert_eq!(
            brief,
            [
                ("session", None, 300, 0.0),
                ("weekly_all", None, 10_080, 41.0),
                ("weekly_scoped Fable", Some("Fable"), 10_080, 12.0),
            ]
        );
        assert_eq!((list[0].resets_at, list[1].resets_at), (None, list[2].resets_at));
        assert!(limits(&serde_json::json!({ "rate_limits": null })).is_empty());
    }
}
