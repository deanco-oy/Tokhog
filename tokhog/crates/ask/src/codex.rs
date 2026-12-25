//! `codex app-server` answers `account/rateLimits/read`, the way editors get
//! Codex's limits:
//! <https://github.com/openai/codex/blob/main/codex-rs/app-server/README.md>

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use tokhog_core::{Answer, Env, Tool};

use crate::Error;
use crate::program::{Running, below, on_path, start};

const LIMIT: Duration = Duration::from_secs(45);

/// Asks the installed Codex. More current than its logs, which only show what
/// it heard the last time it was used.
pub fn codex(env: &Env) -> Result<Vec<Answer>, Error> {
    let program = find(env).ok_or(Error::NotInstalled)?;
    let mut server = start(&program, &["app-server"], &[], LIMIT)?;
    let version = env!("CARGO_PKG_VERSION");
    let client = json!({ "clientInfo": { "name": "tokhog", "title": "Tokhog", "version": version }});
    ask(&mut server, 1, "initialize", client)?;
    server.say(&json!({ "method": "initialized" }).to_string())?;
    let answer = ask(&mut server, 2, "account/rateLimits/read", Value::Null)?;
    let list = limits(&answer, jiff::Timestamp::now().as_millisecond());
    if list.is_empty() { Err(Error::NoPlan) } else { Ok(list) }
}

fn ask(server: &mut Running, id: u32, method: &str, params: Value) -> Result<Value, Error> {
    let mut message = json!({ "id": id, "method": method });
    if !params.is_null() {
        message["params"] = params;
    }
    server.say(&message.to_string())?;
    // Other news may come in between.
    while let Some(line) = server.line()? {
        let Ok(mut line) = serde_json::from_str::<Value>(&line) else { continue };
        if line["id"] != id {
            continue;
        }
        if let Some(error) = line["error"]["message"].as_str() {
            let signed_out = error.contains("authentication required") || error.contains("not logged in");
            return Err(if signed_out { Error::SignedOut } else { Error::Other(error.to_owned()) });
        }
        return Ok(line["result"].take());
    }
    Err(Error::Other("Codex ended without an answer".to_owned()))
}

fn limits(answer: &Value, now: i64) -> Vec<Answer> {
    let mut found = vec![];
    let single = &answer["rateLimits"];
    let mut all: Vec<&Value> = answer["rateLimitsByLimitId"].as_object().into_iter().flat_map(|m| m.values()).collect();
    if all.is_empty() {
        all.push(single);
    }
    for limit in all {
        let id = limit["limitId"].as_str().unwrap_or("codex");
        for window in [&limit["primary"], &limit["secondary"]] {
            let (Some(used_percent), Some(minutes)) =
                (window["usedPercent"].as_f64(), window["windowDurationMins"].as_u64())
            else {
                continue;
            };
            let whole = now + minutes as i64 * 60_000;
            // Before the first use it names a full window from now.
            let resets_at = window["resetsAt"].as_i64().map(|s| s * 1000);
            let resets_at = resets_at.filter(|&at| used_percent > 0.0 || at < whole - 120_000);
            found.push(Answer {
                tool: Tool::Codex,
                id: id.to_owned(),
                name: limit["limitName"].as_str().map(str::to_owned),
                plan: limit["planType"].as_str().map(str::to_owned),
                minutes: minutes as u32,
                used_percent,
                resets_at,
            });
        }
    }
    found
}

fn find(env: &Env) -> Option<PathBuf> {
    on_path("codex").or_else(|| {
        if cfg!(windows) {
            below(&env.home.join("AppData/Local/OpenAI/Codex/bin"), "codex.exe", 2).into_iter().next()
        } else {
            let app = PathBuf::from("/Applications/Codex.app/Contents/Resources/codex");
            app.is_file().then_some(app)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_answer_and_sees_that_no_window_has_begun() {
        // As Codex 0.162.1 answered on 2026-12-24.
        let codex = json!({ "limitId": "codex", "limitName": null, "planType": "plus",
            "primary": { "usedPercent": 0, "windowDurationMins": 300, "resetsAt": 1_798_143_981 },
            "secondary": { "usedPercent": 88, "windowDurationMins": 10080, "resetsAt": 1_798_368_928 },
            "credits": { "hasCredits": false, "unlimited": false, "balance": "0" }});
        let answer = json!({ "rateLimits": codex, "rateLimitsByLimitId": { "codex": codex }});
        let list = limits(&answer, 1_798_125_981_500);
        let brief: Vec<_> = list.iter().map(|a| (a.minutes, a.used_percent, a.resets_at)).collect();
        assert_eq!(brief, [(300, 0.0, None), (10_080, 88.0, Some(1_798_368_928_000))]);
        assert_eq!(list[0].plan.as_deref(), Some("plus"));
    }
}
