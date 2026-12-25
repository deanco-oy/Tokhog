//! One module per tool: where its logs are and how to read them.

pub(crate) mod antigravity;
pub(crate) mod claude;
pub(crate) mod cline;
pub(crate) mod codex;
pub(crate) mod command_code;
pub(crate) mod copilot;
pub(crate) mod cursor;
pub(crate) mod deepseek;
pub(crate) mod gemini;
pub(crate) mod grok;
pub(crate) mod hermes;
pub(crate) mod kimi;
pub(crate) mod lmstudio;
pub(crate) mod minimax;
pub(crate) mod muse;
pub(crate) mod openclaw;
pub(crate) mod opencode;
pub(crate) mod pi;
pub(crate) mod qwen;
pub(crate) mod vibe;
pub(crate) mod zcode;
mod sqlite;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::event::FileData;
use crate::monitor::OneFile;
use crate::read::LineFilter;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tool {
    Claude,
    Codex,
    OpenCode,
    Gemini,
    Copilot,
    Grok,
    Kimi,
    OpenClaw,
    Hermes,
    Antigravity,
    CommandCode,
    Mimo,
    Muse,
    ZCode,
    DeepSeek,
    LmStudio,
    MiniMax,
    Vibe,
    Qwen,
    Cline,
    Cursor,
    // The cache holds the place in this list, so new ones go to the end.
    Pi,
}

impl Tool {
    pub const ALL: [Tool; 22] = [
        Tool::Claude,
        Tool::Codex,
        Tool::OpenCode,
        Tool::Gemini,
        Tool::Copilot,
        Tool::Grok,
        Tool::Kimi,
        Tool::OpenClaw,
        Tool::Hermes,
        Tool::Antigravity,
        Tool::CommandCode,
        Tool::Mimo,
        Tool::Muse,
        Tool::ZCode,
        Tool::DeepSeek,
        Tool::LmStudio,
        Tool::MiniMax,
        Tool::Vibe,
        Tool::Qwen,
        Tool::Cline,
        Tool::Cursor,
        Tool::Pi,
    ];

    /// Raise the number of a tool when its reader changes, so that its logs are
    /// read again. Those of others are not, and deleted ones stay as they were.
    pub(crate) fn reader(self) -> u8 {
        match self {
            Tool::Kimi | Tool::OpenClaw | Tool::Hermes | Tool::Cline | Tool::Cursor => 3,
            Tool::CommandCode | Tool::Qwen | Tool::Pi => 2,
            _ => 1,
        }
    }

    /// Whether a log is read on top of what was known when it has to be read from its
    /// beginning. These tools take things out of their logs, and what was used stays
    /// used. Only for readers that find again what they had read before.
    pub(crate) fn takes_out(self) -> bool {
        matches!(self, Tool::OpenClaw | Tool::Hermes | Tool::Qwen | Tool::ZCode)
    }

    /// Whether the texts of these databases get other numbers at every look, so that
    /// what changed in one cannot be told.
    pub(crate) fn renumbers(self) -> bool {
        matches!(self, Tool::Hermes | Tool::Antigravity)
    }

    /// Short name for the command line and JSON.
    pub fn key(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::OpenCode => "opencode",
            Tool::Gemini => "gemini",
            Tool::Copilot => "copilot",
            Tool::Grok => "grok",
            Tool::Kimi => "kimi",
            Tool::OpenClaw => "openclaw",
            Tool::Hermes => "hermes",
            Tool::Antigravity => "antigravity",
            Tool::CommandCode => "commandcode",
            Tool::Mimo => "mimo",
            Tool::Muse => "muse",
            Tool::ZCode => "zcode",
            Tool::DeepSeek => "deepseek",
            Tool::LmStudio => "lmstudio",
            Tool::MiniMax => "minimax",
            Tool::Vibe => "vibe",
            Tool::Qwen => "qwen",
            Tool::Cline => "cline",
            Tool::Cursor => "cursor",
            Tool::Pi => "pi",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tool::Claude => "Claude Code",
            Tool::Codex => "Codex",
            Tool::OpenCode => "OpenCode",
            Tool::Gemini => "Gemini CLI",
            Tool::Copilot => "Copilot CLI",
            Tool::Grok => "Grok Build CLI",
            Tool::Kimi => "Kimi",
            Tool::OpenClaw => "OpenClaw",
            Tool::Hermes => "Hermes Agent",
            Tool::Antigravity => "Antigravity",
            Tool::CommandCode => "Command Code",
            Tool::Mimo => "MiMo Code",
            Tool::Muse => "Muse Code",
            Tool::ZCode => "ZCode",
            Tool::DeepSeek => "DeepSeek Harness",
            Tool::LmStudio => "LM Studio",
            Tool::MiniMax => "MiniMax Code",
            Tool::Vibe => "Mistral Vibe",
            Tool::Qwen => "Qwen Code",
            Tool::Cline => "Cline",
            Tool::Cursor => "Cursor",
            Tool::Pi => "Pi",
        }
    }

    /// What people call a provider that OpenCode names like this.
    pub fn provider_title(id: &str) -> &str {
        match id {
            "opencode" => "OpenCode Zen",
            "opencode-go" => "OpenCode Go",
            "commandcode" => "Command Code",
            "anthropic" => "Anthropic",
            "openai" => "OpenAI",
            "google" => "Google",
            "github-copilot" => "GitHub Copilot",
            "openrouter" => "OpenRouter",
            "deepseek" => "DeepSeek",
            "xai" => "xAI",
            other => other,
        }
    }

    /// Folders that may hold this tool's logs. They need not exist.
    pub fn roots(self, env: &Env) -> Vec<PathBuf> {
        let mut roots = self.usual_roots(env);
        roots.extend(env.folders.iter().filter(|(tool, _)| *tool == self).map(|(_, folder)| folder.clone()));
        roots
    }

    pub(crate) fn usual_roots(self, env: &Env) -> Vec<PathBuf> {
        match self {
            Tool::Claude => claude::roots(env),
            Tool::Codex => codex::roots(env),
            Tool::OpenCode => opencode::roots(env),
            Tool::Gemini => gemini::roots(env),
            Tool::Copilot => copilot::roots(env),
            Tool::Grok => grok::roots(env),
            Tool::Kimi => kimi::roots(env),
            Tool::OpenClaw => openclaw::roots(env),
            Tool::Hermes => hermes::roots(env),
            Tool::Antigravity => antigravity::roots(env),
            Tool::CommandCode => command_code::roots(env),
            Tool::Mimo => opencode::mimo_roots(env),
            Tool::Muse => muse::roots(env),
            Tool::ZCode => zcode::roots(env),
            Tool::DeepSeek => deepseek::roots(env),
            Tool::LmStudio => lmstudio::roots(env),
            Tool::MiniMax => minimax::roots(env),
            Tool::Vibe => vibe::roots(env),
            Tool::Qwen => qwen::roots(env),
            Tool::Cline => cline::roots(env),
            Tool::Cursor => cursor::roots(env),
            Tool::Pi => pi::roots(env),
        }
    }

    /// How to read this file, or `None` if it is not one of the tool's logs.
    pub(crate) fn format(self, path: &Path) -> Option<Format> {
        let name = path.file_name()?.to_str()?;
        match self {
            Tool::Claude | Tool::Qwen | Tool::MiniMax | Tool::Pi => name.ends_with(".jsonl").then_some(Format::Lines),
            Tool::Codex | Tool::DeepSeek if name.ends_with(".jsonl") => Some(Format::Lines),
            Tool::Codex => name.ends_with(".jsonl.zst").then_some(Format::ZstdLines),
            Tool::DeepSeek => name.ends_with(".jsonl.zstd").then_some(Format::ZstdLines),
            Tool::Grok => (name == "updates.jsonl").then_some(Format::Lines),
            Tool::Kimi => (name == "wire.jsonl").then_some(Format::Lines),
            Tool::Muse => (name == "session.jsonl").then_some(Format::Lines),
            Tool::CommandCode => command_code::is_log(name).then_some(Format::Lines),
            Tool::LmStudio => name.ends_with(".log").then_some(Format::Lines),
            Tool::OpenClaw if name == "openclaw-agent.sqlite" => Some(Format::Sqlite),
            Tool::OpenClaw if openclaw::is_packed(path, name) => Some(Format::ZstdLines),
            Tool::OpenClaw => openclaw::is_log(name).then_some(Format::Lines),
            Tool::Hermes => (name == "state.db").then_some(Format::Sqlite),
            Tool::ZCode => (name == "db.sqlite").then_some(Format::Sqlite),
            Tool::Antigravity => name.ends_with(".db").then_some(Format::Sqlite),
            Tool::Mimo => (name.starts_with("mimocode") && name.ends_with(".db")).then_some(Format::Sqlite),
            Tool::Vibe => (name == "meta.json").then_some(Format::Whole),
            Tool::Cursor if name.ends_with(".jsonl") => Some(Format::Lines),
            Tool::Cursor => name.ends_with(".csv").then_some(Format::Whole),
            Tool::Copilot => (name == "events.jsonl").then_some(Format::Lines),
            Tool::Gemini if !in_folder(path, "chats") => None,
            Tool::Gemini if name.ends_with(".jsonl") => Some(Format::Lines),
            Tool::Gemini => name.ends_with(".json").then_some(Format::Whole),
            Tool::Cline => {
                (name == "ui_messages.json" || name.ends_with(".messages.json")).then_some(Format::Whole)
            }
            Tool::OpenCode if name.ends_with(".db") => name.starts_with("opencode").then_some(Format::Sqlite),
            Tool::OpenCode => {
                (name.ends_with(".json") && in_folder(path, "message")).then_some(Format::Whole)
            }
        }
    }

    pub(crate) fn filter(self) -> &'static LineFilter {
        static FILTERS: OnceLock<HashMap<Tool, LineFilter>> = OnceLock::new();
        &FILTERS.get_or_init(|| {
            Tool::ALL
                .into_iter()
                .map(|tool| {
                    let words: &[&str] = match tool {
                        Tool::Claude => claude::WORDS,
                        Tool::Codex => codex::WORDS,
                        Tool::Gemini => gemini::WORDS,
                        Tool::Copilot => copilot::WORDS,
                        Tool::Qwen => qwen::WORDS,
                        Tool::Grok => grok::WORDS,
                        Tool::Kimi => kimi::WORDS,
                        Tool::OpenClaw => openclaw::WORDS,
                        Tool::CommandCode => command_code::WORDS,
                        Tool::Muse => muse::WORDS,
                        Tool::DeepSeek => deepseek::WORDS,
                        Tool::LmStudio => lmstudio::WORDS,
                        Tool::MiniMax => minimax::WORDS,
                        Tool::OpenCode | Tool::Mimo | Tool::Cline | Tool::Hermes | Tool::ZCode
                        | Tool::Antigravity | Tool::Vibe => &[],
                        Tool::Cursor => cursor::WORDS,
                        Tool::Pi => pi::WORDS,
                    };
                    (tool, LineFilter::new(words))
                })
                .collect()
        })[&self]
    }
}

fn in_folder(path: &Path, folder: &str) -> bool {
    path.parent()
        .is_some_and(|p| p.components().any(|c| c.as_os_str() == folder))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// One JSON value per line, only ever added to.
    Lines,
    ZstdLines,
    /// One JSON document, rewritten on every change.
    Whole,
    Sqlite,
}

/// What a reader has to remember to go on in the middle of a file.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) enum State {
    #[default]
    Nothing,
    Codex(codex::State),
    Copilot(copilot::State),
    Gemini(gemini::State),
    OpenCode(opencode::State),
    Kimi(kimi::State),
    OpenClaw(openclaw::State),
    DeepSeek(deepseek::State),
    LmStudio(lmstudio::State),
    Pi(pi::State),
}

impl State {
    pub fn new(tool: Tool) -> Self {
        match tool {
            Tool::Codex => State::Codex(Default::default()),
            Tool::Copilot => State::Copilot(Default::default()),
            Tool::Gemini => State::Gemini(Default::default()),
            Tool::OpenCode | Tool::Mimo => State::OpenCode(Default::default()),
            Tool::Kimi => State::Kimi(Default::default()),
            Tool::OpenClaw => State::OpenClaw(Default::default()),
            Tool::DeepSeek => State::DeepSeek(Default::default()),
            Tool::LmStudio => State::LmStudio(Default::default()),
            Tool::Pi => State::Pi(Default::default()),
            _ => State::Nothing,
        }
    }
}

pub(crate) fn line(tool: Tool, state: &mut State, path: &Path, line: &[u8], out: &mut FileData) {
    let ok = match (tool, state) {
        (Tool::Claude, _) => claude::line(path, line, out),
        (Tool::Qwen, _) => qwen::line(line, out),
        (Tool::Codex, State::Codex(s)) => codex::line(s, path, line, out),
        (Tool::Copilot, State::Copilot(s)) => copilot::line(s, path, line, out),
        (Tool::Gemini, State::Gemini(s)) => gemini::line(s, path, line, out),
        (Tool::Cursor, _) => cursor::line(line, out),
        (Tool::Grok, _) => grok::line(line, out),
        (Tool::Kimi, State::Kimi(s)) => kimi::line(s, path, line, out),
        (Tool::OpenClaw, State::OpenClaw(s)) => openclaw::line(s, path, line, out),
        (Tool::CommandCode, _) => command_code::line(path, line, out),
        (Tool::Muse, _) => muse::line(path, line, out),
        (Tool::DeepSeek, State::DeepSeek(s)) => deepseek::line(s, path, line, out),
        (Tool::LmStudio, State::LmStudio(s)) => {
            // Free text: a line that means nothing here is not a damaged one.
            lmstudio::line(s, line, out);
            Some(())
        }
        (Tool::MiniMax, _) => minimax::line(path, line, out),
        (Tool::Pi, State::Pi(s)) => pi::line(s, path, line, out),
        _ => unreachable!("{tool:?} has no line format"),
    };
    if ok.is_none() {
        out.bad_lines += 1;
    }
}

/// Returns whether the document could be read.
pub(crate) fn whole(tool: Tool, path: &Path, text: &[u8], out: &mut FileData) -> bool {
    let ok = match tool {
        Tool::Gemini => gemini::whole(path, text, out),
        Tool::Cline => cline::whole(path, text, out),
        Tool::OpenCode => opencode::whole(text, out),
        Tool::Vibe => vibe::whole(path, text, out),
        Tool::Cursor => cursor::whole(text, out),
        _ => unreachable!("{tool:?} has no document format"),
    };
    if ok.is_none() {
        out.bad_lines += 1;
    }
    ok.is_some()
}

/// Returns whether everything was read. Only OpenCode's databases are known to
/// get so large that reading them has to stop at the deadline.
pub(crate) fn database(
    tool: Tool,
    path: &Path,
    state: &mut State,
    out: &mut FileData,
    file: &OneFile,
    deadline: Instant,
) -> rusqlite::Result<bool> {
    match (tool, state) {
        (Tool::OpenCode | Tool::Mimo, State::OpenCode(s)) => {
            return opencode::database(path, s, out, file, deadline);
        }
        (Tool::OpenClaw, State::OpenClaw(s)) => openclaw::database(path, s, out)?,
        (Tool::Hermes, _) => hermes::database(path, out)?,
        (Tool::ZCode, _) => zcode::database(path, out)?,
        (Tool::Antigravity, _) => antigravity::database(path, out)?,
        _ => unreachable!("{tool:?} has no database"),
    }
    Ok(true)
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for item in std::fs::read_dir(from)? {
        let item = item?;
        let to = to.join(item.file_name());
        if item.file_type()?.is_dir() {
            copy(&item.path(), &to)?;
        } else {
            std::fs::copy(item.path(), to)?;
        }
    }
    Ok(())
}

/// The parts of the environment that decide where logs are.
#[derive(Clone, Debug)]
pub struct Env {
    pub home: PathBuf,
    pub vars: HashMap<String, String>,
    /// Folders the person added, beside the usual ones.
    pub folders: Vec<(Tool, PathBuf)>,
    /// Folders the person took out again. What was in them no longer counts, whether
    /// or not it is still there.
    pub removed: Vec<(Tool, PathBuf)>,
}

impl Env {
    pub fn current() -> Self {
        let vars =
            std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).collect();
        Self { home: std::env::home_dir().unwrap_or_default(), vars, folders: vec![], removed: vec![] }
    }

    fn folders_file(&self) -> PathBuf {
        self.data_dir().join("folders.txt")
    }

    /// Takes in the folders the person added. The window and the command line share
    /// them. Call it after [`move_old_data`](Self::move_old_data).
    pub fn load_folders(&mut self) {
        let text = std::fs::read_to_string(self.folders_file()).unwrap_or_default();
        let folders = |mark: &str| {
            (text.lines())
                .filter_map(|l| l.split_once('='))
                .filter_map(|(key, folder)| {
                    let key = key.strip_prefix(mark)?;
                    Some((Tool::ALL.into_iter().find(|t| t.key() == key)?, folder.into()))
                })
                .collect()
        };
        self.folders = folders("");
        // Versions before 0.11 skip these lines.
        self.removed = folders("-");
    }

    /// Whether this log was in a folder that the person has taken out since.
    pub(crate) fn is_out(&self, tool: Tool, log: &str) -> bool {
        let inside = |folder: &PathBuf| Path::new(log).starts_with(folder);
        self.removed.iter().any(|(t, folder)| *t == tool && inside(folder)) && !tool.roots(self).iter().any(inside)
    }

    /// Also counts what is in this folder, from now on and after the next start. The
    /// error is in words for the person.
    pub fn add_folder(&mut self, tool: Tool, folder: &Path) -> Result<(), String> {
        // A drive or a home folder takes minutes to look through, every time.
        if self.home.starts_with(folder) {
            return Err("choose the folder of the tool itself, not one with everything in it".into());
        }
        if folder.to_str().is_none_or(|f| f.contains(['\n', '\r'])) {
            return Err("the name of this folder cannot be saved".into());
        }
        if tool.roots(self).iter().any(|root| folder.starts_with(root)) {
            return Err("Tokhog already looks there".into());
        }
        let one = (tool, folder.to_owned());
        self.change_folders(|all, removed| {
            removed.retain(|r| *r != one);
            all.push(one);
        })
    }

    /// Takes a folder out again. The logs in it no longer count.
    pub fn remove_folder(&mut self, tool: Tool, folder: &Path) -> Result<(), String> {
        let one = (tool, folder.to_owned());
        self.change_folders(|all, removed| {
            all.retain(|f| *f != one);
            if !removed.contains(&one) {
                removed.push(one);
            }
        })
    }

    fn change_folders(
        &mut self,
        change: impl FnOnce(&mut Vec<(Tool, PathBuf)>, &mut Vec<(Tool, PathBuf)>),
    ) -> Result<(), String> {
        let (mut folders, mut removed) = (self.folders.clone(), self.removed.clone());
        change(&mut folders, &mut removed);
        let line = |mark: &str, (t, f): &(Tool, PathBuf)| format!("{mark}{}={}\n", t.key(), f.display());
        let text: String = folders.iter().map(|f| line("", f)).chain(removed.iter().map(|f| line("-", f))).collect();
        let file = self.folders_file();
        std::fs::create_dir_all(self.data_dir())
            .and_then(|()| std::fs::write(file, text))
            .map_err(|e| e.to_string())?;
        self.folders = folders;
        self.removed = removed;
        Ok(())
    }

    /// Before 2026-12-25 this program had another name. Takes over the folders
    /// from then, so that nothing has to be read or entered again. Call it before
    /// anything creates the new ones.
    pub fn move_old_data(&self) {
        for new in [self.data_dir(), self.cache_dir()] {
            let old = new.with_file_name("toktally");
            // Windows does not move a folder whose files are open.
            if !new.exists() && old.is_dir() && std::fs::rename(&old, &new).is_err() {
                let _ = copy(&old, &new);
            }
        }
    }

    /// Where results are kept that can be made again.
    pub fn cache_dir(&self) -> PathBuf {
        if cfg!(windows) {
            return self.data_dir();
        }
        let base = if cfg!(target_os = "macos") {
            self.home.join("Library/Caches")
        } else {
            self.path("XDG_CACHE_HOME").unwrap_or_else(|| self.home.join(".cache"))
        };
        base.join("tokhog")
    }

    /// Where this program keeps files the person gave it.
    pub fn data_dir(&self) -> PathBuf {
        let base = if cfg!(windows) {
            self.path("LOCALAPPDATA").unwrap_or_else(|| self.home.join("AppData/Local"))
        } else if cfg!(target_os = "macos") {
            self.home.join("Library/Application Support")
        } else {
            self.path("XDG_DATA_HOME").unwrap_or_else(|| self.home.join(".local/share"))
        };
        base.join("tokhog")
    }

    pub(crate) fn path(&self, name: &str) -> Option<PathBuf> {
        self.vars.get(name).filter(|v| !v.is_empty()).map(PathBuf::from)
    }

    /// Like [`path`](Self::path), for a variable that may begin with `~/`.
    pub(crate) fn home_path(&self, name: &str) -> Option<PathBuf> {
        let path = self.path(name)?;
        Some(path.strip_prefix("~").map(|rest| self.home.join(rest)).unwrap_or(path))
    }

    /// Reads a variable that may list several folders with commas.
    pub(crate) fn paths(&self, name: &str) -> Option<Vec<PathBuf>> {
        let list: Vec<PathBuf> = self
            .vars
            .get(name)?
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| match p.strip_prefix("~/") {
                Some(rest) => self.home.join(rest),
                None => PathBuf::from(p),
            })
            .collect();
        (!list.is_empty()).then_some(list)
    }
}

/// All of a file, unless it is larger than `most`, or a pipe or device that may never end.
pub(crate) fn read_small(path: &Path, most: u64) -> Option<Vec<u8>> {
    let is_small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= most);
    is_small.then(|| std::fs::read(path).ok())?
}
