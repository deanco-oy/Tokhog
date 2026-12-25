//! Plan limits that were asked for rather than found in a log.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cache;
use crate::sources::Tool;

const VERSION: &[u8] = b"tokhog-limits-2\n";
/// Two reset times this close, in milliseconds, mean the same window.
pub(crate) const SAME_WINDOW: i64 = 10 * 60_000;

/// One limit, as a tool or its service answered. The crate `tokhog-ask` gets
/// these; give them to [`Live::tell`](crate::Live::tell).
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub tool: Tool,
    /// Tells limits of the same tool apart; the same every time.
    pub id: String,
    /// Set for limits other than the normal ones.
    pub name: Option<String>,
    pub plan: Option<String>,
    /// How long the window is.
    pub minutes: u32,
    pub used_percent: f64,
    /// Unix time in milliseconds; `None` while no window is running.
    pub resets_at: Option<i64>,
}

/// The current window of one limit, and how its use has grown.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub tool: Tool,
    pub id: String,
    pub name: Option<String>,
    pub plan: Option<String>,
    pub minutes: u32,
    pub resets_at: i64,
    pub seen_at: i64,
    /// When the used share grew, and to how many percent.
    pub used: Vec<(i64, f64)>,
}

#[derive(Default)]
pub(crate) struct Told {
    pub limits: Vec<Kept>,
    file: PathBuf,
}

impl Told {
    pub fn load(file: PathBuf) -> Self {
        Self { limits: cache::load_from(&file, VERSION).unwrap_or_default(), file }
    }

    /// Takes the answers of one tool, which are all the limits it has.
    pub fn add(&mut self, answers: &[Answer], now: i64) -> io::Result<()> {
        let Some(tool) = answers.first().map(|a| a.tool) else { return Ok(()) };
        self.limits.retain(|k| {
            k.tool != tool || answers.iter().any(|a| (&a.id, a.minutes) == (&k.id, k.minutes))
        });
        for a in answers.iter().filter(|a| a.tool == tool) {
            // Without a window there is nothing to use up yet, as after a reset.
            let resets_at = a.resets_at.unwrap_or(now);
            let place = self.limits.iter().position(|k| (k.tool, &k.id, k.minutes) == (tool, &a.id, a.minutes));
            let old = place.map(|i| self.limits.swap_remove(i));
            let mut used = old.filter(|k| (k.resets_at - resets_at).abs() < SAME_WINDOW).map_or(vec![], |k| k.used);
            // A company can also hand back some of what was used.
            if used.last().is_some_and(|u| u.1 > a.used_percent) {
                used.clear();
            }
            if used.last().is_none_or(|u| u.1 < a.used_percent) {
                used.push((now, a.used_percent));
            }
            self.limits.push(Kept {
                tool,
                id: a.id.clone(),
                name: a.name.clone(),
                plan: a.plan.clone(),
                minutes: a.minutes,
                resets_at,
                seen_at: now,
                used,
            });
        }
        self.save()
    }

    /// Forgets what a tool answered.
    pub fn forget(&mut self, tool: Tool) -> io::Result<()> {
        self.limits.retain(|k| k.tool != tool);
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        if self.file == Path::new("") {
            return Ok(());
        }
        cache::save_to(&self.file, VERSION, &self.limits)
    }
}
