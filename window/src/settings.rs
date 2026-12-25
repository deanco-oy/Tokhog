//! The person's choices, in a small text file.

use std::fs::File;
use std::io::Write as _;
use std::path::Path;

use egui::ThemePreference;
use tokhog_core::{CommandCodePlan, Tool};

use crate::look::Skin;

pub const THEMES: [(ThemePreference, &str); 3] = [
    (ThemePreference::System, "Automatic"),
    (ThemePreference::Light, "Light"),
    (ThemePreference::Dark, "Dark"),
];

/// Tools that can be asked for the limits of their plan.
pub const CAN_ASK: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::OpenCode];

pub const MAX_DECIMALS: usize = 6;
/// A day, in seconds.
const MAX_REFRESH: u64 = 24 * 3600;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub skin: Skin,
    pub theme: ThemePreference,
    pub on_top: bool,
    /// Digits after the point in prices.
    pub decimals: usize,
    /// Seconds between updates while logs grow; `None` leaves it to the program.
    pub refresh: Option<u64>,
    /// The most to spend in a day and in a month, in US dollars.
    pub budgets: [Option<f64>; 2],
    /// Tools whose limits are asked for online. None unless the person says so.
    pub ask: Vec<Tool>,
    /// The person's Command Code plan, to estimate its limits.
    pub command_code: Option<CommandCodePlan>,
    /// What the person pays for plans in a month, in US dollars.
    pub pays: Option<f64>,
    /// The model to compare prices with.
    pub what_if: Option<String>,
    /// Trophies the person has seen already. `None` before the first look.
    pub trophies: Option<Vec<String>>,
    /// What the hog wears.
    pub wears: Vec<String>,
    /// The hog above the taskbar.
    pub pet: bool,
    /// Hides money and the names of projects.
    pub private: bool,
    /// Tells when a limit that was full starts afresh.
    pub tell_resets: bool,
    /// The small window instead of the whole one.
    pub mini: bool,
    /// Shows the hidden window when a new warning comes.
    pub pop_up: bool,
    /// Whether to look for new versions; `None` until the person was asked.
    pub updates: Option<bool>,
    /// Every tool and whether it is counted.
    pub tools: Vec<(Tool, bool)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            skin: Skin::Headline,
            theme: ThemePreference::System,
            on_top: true,
            decimals: 4,
            refresh: None,
            budgets: [None; 2],
            ask: vec![],
            command_code: None,
            pays: None,
            what_if: None,
            trophies: None,
            wears: vec![],
            pet: false,
            private: false,
            tell_resets: true,
            mini: false,
            pop_up: false,
            updates: None,
            tools: Tool::ALL.map(|t| (t, true)).to_vec(),
        }
    }
}

impl Settings {
    /// Unknown lines and names are skipped, so other versions can share the file.
    pub fn load(path: &Path) -> Self {
        let mut s = Self::default();
        // One damaged letter must not turn the rest off, above all private mode.
        let text = std::fs::read(path).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match name {
                "on_top" => s.on_top = value != "false",
                "skin" => {
                    let known = Skin::ALL.into_iter().find(|k| k.name() == value);
                    s.skin = known.unwrap_or(s.skin);
                }
                "theme" => {
                    s.theme = match value {
                        "light" => ThemePreference::Light,
                        "dark" => ThemePreference::Dark,
                        _ => ThemePreference::System,
                    }
                }
                "decimals" => {
                    s.decimals = value
                        .parse()
                        .map_or(s.decimals, |n: usize| n.min(MAX_DECIMALS));
                }
                "refresh" => s.refresh = value.parse().ok().map(|n: u64| n.min(MAX_REFRESH)),
                "budgets" => {
                    for (budget, part) in s.budgets.iter_mut().zip(value.split(',')) {
                        *budget = part
                            .parse()
                            .ok()
                            .filter(|b: &f64| b.is_finite() && *b > 0.0);
                    }
                }
                "ask" => {
                    let asked = |t: &Tool| value.split(',').any(|key| key == t.key());
                    s.ask = CAN_ASK.into_iter().filter(asked).collect();
                }
                "command_code" => {
                    let mut known = CommandCodePlan::ALL.into_iter();
                    s.command_code = known.find(|p| p.key() == value);
                }
                "pays" => {
                    let dollars = value.parse().ok();
                    s.pays = dollars.filter(|d: &f64| d.is_finite() && *d > 0.0);
                }
                "what_if" => s.what_if = Some(value.to_owned()).filter(|m| !m.is_empty()),
                "trophies" => {
                    let list = value.split(',').filter(|k| !k.is_empty());
                    s.trophies = Some(list.map(str::to_owned).collect());
                }
                "wears" => {
                    let list = value.split(',').filter(|k| !k.is_empty());
                    s.wears = list.map(str::to_owned).collect();
                }
                "pet" => s.pet = value == "true",
                "private" => s.private = value == "true",
                "tell_resets" => s.tell_resets = value != "false",
                "mini" => s.mini = value == "true",
                "pop_up" => s.pop_up = value == "true",
                "updates" => s.updates = value.parse().ok(),
                "off" => {
                    for (tool, on) in &mut s.tools {
                        *on = !value.split(',').any(|key| key == tool.key());
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// Keeps the tools that are off, so that tools added later start on.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let off: Vec<&str> = self
            .tools
            .iter()
            .filter(|(_, on)| !on)
            .map(|(t, _)| t.key())
            .collect();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = format!(
            "skin={}\ntheme={}\non_top={}\ndecimals={}\nrefresh={}\nbudgets={}\nask={}\ncommand_code={}\npays={}\nwhat_if={}\n{}wears={}\npet={}\nprivate={}\ntell_resets={}\nmini={}\npop_up={}\nupdates={}\noff={}\n",
            self.skin.name(),
            match self.theme {
                ThemePreference::Light => "light",
                ThemePreference::Dark => "dark",
                ThemePreference::System => "system",
            },
            self.on_top,
            self.decimals,
            self.refresh.map_or("auto".into(), |s| s.to_string()),
            self.budgets
                .map(|b| b.map_or(String::new(), |b| b.to_string()))
                .join(","),
            self.ask
                .iter()
                .map(|t| t.key())
                .collect::<Vec<_>>()
                .join(","),
            self.command_code.map_or("", |p| p.key()),
            self.pays.map_or(String::new(), |p| p.to_string()),
            self.what_if.as_deref().unwrap_or_default(),
            (self.trophies.as_ref())
                .map_or(String::new(), |t| format!("trophies={}\n", t.join(","))),
            self.wears.join(","),
            self.pet,
            self.private,
            self.tell_resets,
            self.mini,
            self.pop_up,
            self.updates.map_or(String::new(), |on| on.to_string()),
            off.join(","),
        );
        // A power cut must not leave half a file.
        let new = path.with_extension("new");
        let mut file = File::create(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(new, path)
    }

    pub fn chosen(&self) -> Vec<Tool> {
        self.tools
            .iter()
            .filter(|(_, on)| *on)
            .map(|(t, _)| *t)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/window.txt");
        assert_eq!(Settings::load(&path), Settings::default());
        let mut s = Settings {
            skin: Skin::Board,
            theme: ThemePreference::Dark,
            on_top: false,
            decimals: 6,
            refresh: Some(60),
            budgets: [None, Some(120.5)],
            ask: vec![Tool::Codex],
            command_code: Some(CommandCodePlan::Goat),
            pays: Some(40.0),
            what_if: Some("gpt-6.2-sol".into()),
            trophies: Some(vec!["million".into(), "taster".into()]),
            wears: vec!["cap".into(), "scarf".into()],
            pet: true,
            private: true,
            tell_resets: false,
            mini: true,
            pop_up: true,
            updates: Some(false),
            ..Default::default()
        };
        s.tools[1].1 = false;
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        assert_eq!(s.chosen().len(), Tool::ALL.len() - 1);
        std::fs::write(&path, "decimals=900\nrefresh=auto\n").unwrap();
        assert_eq!(Settings::load(&path).decimals, MAX_DECIMALS);
        assert_eq!(Settings::load(&path).refresh, None);
        let odd = b"private=true\nwhat_if=\xff\nrefresh=18446744073709551615\n";
        std::fs::write(&path, odd).unwrap();
        assert!(Settings::load(&path).private);
        assert_eq!(Settings::load(&path).refresh, Some(MAX_REFRESH));
    }
}
