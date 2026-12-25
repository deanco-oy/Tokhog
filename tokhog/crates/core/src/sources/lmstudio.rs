//! LM Studio: `~/.lmstudio/server-logs/**/*.log`, the text log of its local
//! server. Answers are printed as JSON, usually over many lines. Chats inside
//! the app do not go through the server and are not counted.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Env;
use crate::event::{Event, FileData, Tokens, hash};

pub(super) const WORDS: &[&str] = &["][", "\"id\"", "\"model\"", "\"usage\"", "_tokens\""];

pub(super) fn roots(env: &Env) -> Vec<PathBuf> {
    let base = env.path("LM_STUDIO_HOME").unwrap_or_else(|| env.home.join(".lmstudio"));
    vec![base.join("server-logs")]
}

/// The answer being read.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    ts: i64,
    id: String,
    model: String,
    in_usage: bool,
    prompt: u64,
    output: u64,
    cached: u64,
    reasoning: u64,
}

pub(super) fn line(s: &mut State, text: &[u8], out: &mut FileData) -> Option<()> {
    let text = String::from_utf8_lossy(text);
    let mut text = text.trim();
    // `[2026-12-24 10:00:00][INFO][model] ...`, in local time.
    if let Some((stamp, rest)) = text.strip_prefix('[').and_then(|t| t.split_once(']'))
        && rest.starts_with('[')
        && let Ok(when) = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", stamp)
    {
        s.ts = when.to_zoned(jiff::tz::TimeZone::system()).ok()?.timestamp().as_millisecond();
        s.in_usage = false;
        text = rest;
    }
    // A whole answer on one line.
    if let Some(at) = text.find('{')
        && let Ok(v) = serde_json::from_str::<Value>(&text[at..])
    {
        if v["usage"].is_object() {
            s.id = v["id"].as_str().unwrap_or_default().to_owned();
            s.model = v["model"].as_str().unwrap_or_default().to_owned();
            s.start_usage();
            for (name, value) in v["usage"].as_object()? {
                s.set(name, value);
            }
            s.write(out);
            s.in_usage = false;
        }
        return Some(());
    }
    // One `"name": value,` per line. Text inside answers has its quotes escaped.
    let (name, value) = text.strip_prefix('"')?.split_once("\":").or(Some(("", "")))?;
    let value = value.trim().trim_end_matches(',');
    match name {
        "usage" => s.start_usage(),
        "id" | "model" => {
            let value = serde_json::from_str::<String>(value).unwrap_or_default();
            *(if name == "id" { &mut s.id } else { &mut s.model }) = value;
            s.in_usage = false;
        }
        _ if s.in_usage => {
            if let Ok(v) = serde_json::from_str::<Value>(value) {
                s.set(name, &v);
                s.write(out);
            }
        }
        _ => {}
    }
    Some(())
}

impl State {
    fn start_usage(&mut self) {
        (self.prompt, self.output, self.cached, self.reasoning) = (0, 0, 0, 0);
        self.in_usage = true;
    }

    fn set(&mut self, name: &str, value: &Value) {
        if let Some(parts) = value.as_object() {
            for (name, value) in parts {
                self.set(name, value);
            }
        }
        let Some(n) = value.as_u64() else { return };
        match name {
            "prompt_tokens" | "input_tokens" => self.prompt = n,
            "completion_tokens" | "output_tokens" => self.output = n,
            "cached_tokens" => self.cached = n,
            "reasoning_tokens" => self.reasoning = n,
            _ => {}
        }
    }

    /// Adds the answer, or corrects it as more of its counts come in.
    fn write(&self, out: &mut FileData) {
        let cache_read = self.cached.min(self.prompt);
        let id = if self.id.is_empty() {
            hash(&[b"lmstudio", self.model.as_bytes(), &self.ts.to_le_bytes()])
        } else {
            hash(&[b"lmstudio", self.id.as_bytes()])
        };
        let event = Event {
            ts: self.ts,
            id,
            model: out.intern(if self.model.is_empty() { "unknown" } else { &self.model }),
            session: out.intern("local server"),
            tokens: Tokens {
                input: self.prompt - cache_read,
                output: self.output,
                reasoning: self.reasoning.min(self.output),
                cache_read,
                ..Tokens::default()
            },
            requests: 1,
            ..Event::default()
        };
        let last = out.events.len().checked_sub(1);
        let grown = last.is_some_and(|i| {
            out.events.change(i, |last| {
                let same = last.id == id;
                if same {
                    *last = event.clone();
                }
                same
            })
        });
        if !grown {
            out.push(event);
        }
    }
}
