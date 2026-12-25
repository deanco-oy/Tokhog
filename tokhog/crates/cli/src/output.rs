use std::fmt::Write;

use jiff::tz::TimeZone;
use serde_json::{Value, json};
use tokhog_core::{Env, Forecast, GroupBy, Limit, Report, Tool, Totals, Window};

fn name(by: GroupBy) -> &'static str {
    match by {
        GroupBy::Day => "day",
        GroupBy::Month => "month",
        GroupBy::Model => "model",
        GroupBy::Session => "session",
        GroupBy::Tool => "tool",
        GroupBy::Provider => "provider",
        GroupBy::Project => "project",
    }
}

fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// Three or four digits are enough to compare: `417.3M`.
fn short(n: u64) -> String {
    for (size, unit) in [(1e9, "B"), (1e6, "M"), (1e3, "K")] {
        // From where it no longer rounds up to 1000 of the smaller unit.
        if n as f64 >= size * 0.99995 {
            return format!("{:.1}{unit}", n as f64 / size);
        }
    }
    n.to_string()
}

fn money(t: &Totals) -> String {
    match (t.unpriced_tokens, t.tokens.total()) {
        (0, _) => format!("${:.2}", t.cost),
        (unpriced, all) if unpriced == all => "?".to_owned(),
        _ => format!("${:.2}+?", t.cost),
    }
}

pub struct Style {
    pub zone: TimeZone,
    pub width: Option<usize>,
    /// Every digit of every number.
    pub exact: bool,
    /// Show only this many rows from the end, and what all add up to.
    pub last: Option<usize>,
}

pub fn table(by: GroupBy, report: &Report, style: &Style) -> String {
    let Style { zone, width, exact, last } = style;
    let tokens = if *exact { count } else { short };
    if report.rows.is_empty() {
        return "No usage found. `tokhog sources` shows where it looked.\n".to_owned();
    }
    let mut head = vec![capital(name(by))];
    if by == GroupBy::Session {
        head = vec!["Last used".into(), "Tool".into(), "Session".into()];
    }
    let texts = head.len();
    head.extend(
        ["Requests", "Input", "Output", "Cache read", "Cache write", "Total", "Est. cost"].map(String::from),
    );
    let names = match by {
        GroupBy::Model => "Tools",
        _ => "Models",
    };
    head.push(names.to_owned());

    let numbers = |t: &Totals| {
        [
            count(t.requests),
            tokens(t.tokens.input),
            tokens(t.tokens.output),
            tokens(t.tokens.cache_read),
            tokens(t.tokens.cache_write),
            tokens(t.tokens.total()),
            money(t),
        ]
    };
    let mut rows = vec![head];
    let hidden = last.map_or(0, |n| report.rows.len().saturating_sub(n));
    for r in &report.rows[hidden..] {
        let mut row = if by == GroupBy::Session {
            let when = r.last.to_zoned(zone.clone()).strftime("%Y-%m-%d %H:%M").to_string();
            let tool = r.tools.first().map_or("", |t| t.title());
            vec![when, tool.to_owned(), r.key.clone()]
        } else if by == GroupBy::Tool {
            vec![r.tools.first().map_or("", |t| t.title()).to_owned()]
        } else {
            vec![r.key.clone()]
        };
        row.extend(numbers(&r.totals));
        row.push(match by {
            GroupBy::Model => r.tools.iter().map(|t| t.title()).collect::<Vec<_>>().join(", "),
            _ => r.models.join(", "),
        });
        // Names come from logs, which anything can have written to.
        let last = row.len() - 1;
        rows.push(row.iter().enumerate().map(|(i, cell)| shown(cell, if i < last { 300 } else { usize::MAX })).collect());
    }
    let body = rows.len();
    let mut add_total = |label: String, t: &Totals| {
        let mut row = vec![String::new(); texts];
        row[0] = label;
        row.extend(numbers(t));
        row.push(String::new());
        rows.push(row);
    };
    if hidden > 0 {
        let mut shown = Totals::default();
        report.rows[hidden..].iter().for_each(|r| shown.add(&r.totals));
        add_total(format!("These {}", report.rows.len() - hidden), &shown);
        add_total("All time".to_owned(), &report.total);
    } else {
        add_total("Total".to_owned(), &report.total);
    }

    let measure = |rows: &[Vec<String>]| -> (Vec<usize>, usize) {
        let columns = rows[0].len();
        let widths: Vec<usize> = (0..columns)
            .map(|c| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0))
            .collect();
        let numbers_end = widths[..columns - 1].iter().sum::<usize>() + 2 * (columns - 2);
        (widths, numbers_end)
    };
    let (mut widths, mut numbers_end) = measure(&rows);
    if width.is_some_and(|w| w < numbers_end + 12) {
        // In a narrow window the total has to do for its four parts.
        for row in &mut rows {
            row.drain(texts + 1..texts + 5);
        }
        (widths, numbers_end) = measure(&rows);
    }
    if by == GroupBy::Session
        && let Some(w) = width.filter(|&w| w < numbers_end)
    {
        // Then the beginning of a session's id has to do.
        let most = widths[2].saturating_sub(numbers_end - w).max(8);
        rows.iter_mut().for_each(|row| row[2] = row[2].chars().take(most).collect());
        (widths, numbers_end) = measure(&rows);
    }
    let columns = widths.len();
    let rule = "-".repeat(numbers_end);
    // Cut off names of models, but never numbers.
    let width = width.map(|w| w.max(numbers_end));
    let line = |out: &mut String, row: &[String]| {
        let mut text = String::new();
        for (c, cell) in row.iter().enumerate() {
            let gap = if c == 0 { "" } else { "  " };
            let w = widths[c];
            if c == columns - 1 {
                // Can be longer than a padded one may be.
                text += gap;
                text += cell;
            } else if c < texts {
                let _ = write!(text, "{gap}{cell:<w$}");
            } else {
                let _ = write!(text, "{gap}{cell:>w$}");
            }
        }
        let text = text.trim_end();
        match width {
            Some(w) => out.extend(text.chars().take(w)),
            None => out.push_str(text),
        }
        out.push('\n');
    };
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i == 1 || i == body {
            line(&mut out, std::slice::from_ref(&rule));
        }
        line(&mut out, row);
    }
    if hidden > 0 {
        let _ = writeln!(out, "\n{hidden} earlier days are left out. `--all` shows them, `monthly` adds them up.");
    }
    if !report.unpriced_models.is_empty() {
        let _ = writeln!(out, "\n? No price known for: {}", shown(&report.unpriced_models.join(", "), usize::MAX));
    }
    out
}

/// Without what a terminal would take for a command, and not endless.
pub fn shown(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(most).collect()
}

fn window(w: Window) -> String {
    match w {
        Window::FiveHour => "5 hours".to_owned(),
        Window::Week => "week".to_owned(),
        Window::Month => "month".to_owned(),
        Window::Minutes(n) => format!("{n} minutes"),
    }
}

fn instant(ms: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_millisecond(ms).unwrap_or_default()
}

pub fn limits(list: &[Limit], zone: &TimeZone) -> String {
    if list.is_empty() {
        return "No plan limits known. `tokhog limits --ask` asks your tools for them.\n".to_owned();
    }
    let when = |ms: i64| instant(ms).to_zoned(zone.clone()).strftime("%a %b %-d %H:%M").to_string();
    let mut out = String::new();
    for l in list {
        let name = l.name.as_ref().map_or(String::new(), |n| format!(" ({})", shown(n, 60)));
        let _ = write!(out, "{:<28} {:<8} {:>4.0}%", format!("{}{name}", l.tool.title()), window(l.window), l.used_percent);
        let _ = match l.resets_at {
            Some(at) => write!(out, "  resets {}", when(at)),
            None => write!(out, "  not started"),
        };
        let _ = match l.forecast {
            Forecast::RunsOut(at) => write!(out, ", runs out about {}", when(at)),
            Forecast::Lasts => write!(out, ", lasts at this pace"),
            Forecast::UsedUp => write!(out, ", used up"),
            Forecast::Unknown => Ok(()),
        };
        let _ = match l.is_estimate() {
            true => writeln!(out, "  (estimate)"),
            false => writeln!(out, "  (as of {})", when(l.seen_at)),
        };
    }
    out
}

pub fn limits_json(list: &[Limit]) -> String {
    let time = |ms: i64| instant(ms).to_string();
    let rows: Vec<Value> = list
        .iter()
        .map(|l| {
            let (forecast, runs_out) = match l.forecast {
                Forecast::Unknown => ("unknown", None),
                Forecast::Lasts => ("lasts", None),
                Forecast::RunsOut(at) => ("runs_out", Some(at)),
                Forecast::UsedUp => ("used_up", None),
            };
            json!({
                "tool": l.tool.key(), "plan": l.plan, "name": l.name, "window": window(l.window),
                "used_percent": l.used_percent, "resets_at": l.resets_at.map(time), "seen_at": time(l.seen_at),
                "estimate": l.is_estimate(), "forecast": forecast, "runs_out_at": runs_out.map(time),
            })
        })
        .collect();
    pretty(&json!({ "limits": rows }))
}

fn capital(s: &str) -> String {
    s[..1].to_uppercase() + &s[1..]
}

fn totals(t: &Totals) -> Value {
    json!({
        "requests": t.requests,
        "input_tokens": t.tokens.input,
        "output_tokens": t.tokens.output,
        "reasoning_tokens": t.tokens.reasoning,
        "cache_read_tokens": t.tokens.cache_read,
        "cache_write_tokens": t.tokens.cache_write,
        "cache_write_1h_tokens": t.tokens.cache_write_1h,
        "total_tokens": t.tokens.total(),
        "estimated_cost_usd": t.cost,
        "cache_saved_usd": t.cache_saved,
        "unpriced_tokens": t.unpriced_tokens,
    })
}

fn pretty(v: &Value) -> String {
    format!("{v:#}\n")
}

pub fn json(by: GroupBy, report: &Report) -> String {
    let rows: Vec<Value> = report
        .rows
        .iter()
        .map(|r| {
            let mut row = json!({
                name(by): r.key,
                "tools": r.tools.iter().map(|t| t.key()).collect::<Vec<_>>(),
                "models": r.models,
                "first_used": r.first.to_string(),
                "last_used": r.last.to_string(),
            });
            if let (Value::Object(row), Value::Object(t)) = (&mut row, totals(&r.totals)) {
                row.extend(t);
            }
            row
        })
        .collect();
    pretty(&json!({
        "rows": rows,
        "total": totals(&report.total),
        "unpriced_models": report.unpriced_models,
    }))
}

fn requests(report: &Report, tool: Tool) -> u64 {
    report
        .rows
        .iter()
        .find(|r| r.key == tool.key())
        .map_or(0, |r| r.totals.requests)
}

pub fn sources(env: &Env, tools: &[Tool], report: &Report) -> String {
    let mut out = String::new();
    for &tool in tools {
        let _ = writeln!(out, "{}: {} requests", tool.title(), count(requests(report, tool)));
        let roots = tool.roots(env);
        let found: Vec<_> = roots.iter().filter(|p| p.is_dir()).collect();
        for path in &found {
            let _ = writeln!(out, "  {}", path.display());
        }
        if found.is_empty() {
            // Cline alone has a dozen candidates; the first is enough of a hint.
            let _ = writeln!(out, "  not found, for example {}", roots[0].display());
        }
    }
    out
}

pub fn sources_json(env: &Env, tools: &[Tool], report: &Report) -> String {
    let list: Vec<Value> = tools
        .iter()
        .map(|&tool| {
            let folders: Vec<Value> = tool
                .roots(env)
                .iter()
                .map(|p| json!({ "path": p.to_string_lossy(), "exists": p.is_dir() }))
                .collect();
            json!({ "tool": tool.key(), "requests": requests(report, tool), "folders": folders })
        })
        .collect();
    pretty(&json!({ "sources": list }))
}
