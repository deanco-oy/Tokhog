use std::collections::HashMap;

use crate::event::{Event, Speed};

const TABLE: &str = include_str!("../data/prices.tsv");
/// Anthropic's price page, 2026-12-24: $10 per 1,000 searches.
const USD_PER_WEB_SEARCH: f64 = 0.01;
const US_ONLY_FACTOR: f64 = 1.1;

#[derive(Clone, Debug)]
struct Rate {
    from_ms: i64,
    above_prompt: u64,
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
    cache_write_1h: f64,
    fast: f64,
    ultrafast: f64,
    flex: f64,
}

/// List prices, by model.
pub struct Prices {
    models: HashMap<&'static str, Vec<Rate>>,
}

impl Default for Prices {
    fn default() -> Self {
        Self::bundled()
    }
}

impl Prices {
    pub fn bundled() -> Self {
        let mut models: HashMap<&'static str, Vec<Rate>> = HashMap::new();
        for line in TABLE.lines().filter(|l| !l.starts_with('#')) {
            let mut cells = line.split('\t');
            let Some(name) = cells.next() else { continue };
            let n: Vec<f64> = cells.map(|c| c.parse().expect("bundled price table")).collect();
            models.entry(name).or_default().push(Rate {
                from_ms: n[0] as i64 * 1000,
                above_prompt: n[1] as u64,
                input: n[2],
                output: n[3],
                cache_read: n[4],
                cache_write: n[5],
                cache_write_1h: n[6],
                fast: n[7],
                ultrafast: n[8],
                flex: n[9],
            });
        }
        Self { models }
    }

    pub(crate) fn models(&self) -> Vec<&'static str> {
        let mut names: Vec<&str> = self.models.keys().copied().filter(|n| !n.starts_with('*')).collect();
        names.sort_unstable();
        names
    }

    pub(crate) fn find(&self, model: &str) -> Option<ModelPrice<'_>> {
        candidates(model)
            .iter()
            .find_map(|name| self.models.get(name.as_str()))
            .map(|rates| ModelPrice(rates))
    }
}

/// Spellings to try, most exact first: tools add a provider in front, a date
/// behind, or write `claude-opus-4.6` for `claude-opus-4-6`.
fn candidates(model: &str) -> Vec<String> {
    let mut name = model.trim().to_ascii_lowercase();
    if let Some((_, last)) = name.rsplit_once('/') {
        name = last.to_owned();
    }
    if let Some(at) = name.find("anthropic.") {
        name = name[at + "anthropic.".len()..].to_owned();
    }
    if let Some(rest) = name.strip_prefix("openai.") {
        name = rest.to_owned();
    }
    let mut out = vec![name.clone()];
    // OpenRouter's and Cursor's ways to say that it thinks.
    if let Some(short) = name.strip_suffix(":thinking").or_else(|| name.strip_suffix("-1m-thinking")) {
        name = short.to_owned();
    }
    for end in ["[1m]", "-1m-internal", "-1m"] {
        if let Some(short) = name.strip_suffix(end) {
            name = short.to_owned();
        }
    }
    if name.starts_with("claude-") {
        name = name.replace('.', "-");
        // Bedrock's and Google's versions of a release.
        for (mark, end) in [('@', "default"), ('@', "latest"), ('-', "v1:0"), ('-', "v1"), ('-', "v2:0")] {
            if let Some(short) = name.strip_suffix(end).and_then(|n| n.strip_suffix(mark)) {
                name = short.to_owned();
                out.push(name.clone());
            }
        }
        if let Some(turned) = version_last(&name) {
            name = turned;
        }
    }
    out.push(name.clone());
    // Kimi Code leaves the maker out: `k3.1-pro`.
    if name.starts_with("k") && name[1..].starts_with(|c: char| c.is_ascii_digit()) {
        out.push(format!("kimi-{name}"));
    }
    // Endings for how hard to think, Grok Build's own and Antigravity's
    // `-tiered-high`. That those cost the same is an assumption.
    const ENDINGS: [&str; 8] = ["-build", "-thinking", "-minimal", "-low", "-medium", "-high", "-xhigh", "-tiered"];
    let mut short = name.as_str();
    // With other makers, and as `-codex-max`, that is a model of its own.
    let max_is_effort = short.starts_with("claude-") || short.starts_with("gpt-") && !short.contains("-codex-max");
    while let Some(rest) = (ENDINGS.iter().find_map(|end| short.strip_suffix(end)))
        .or_else(|| short.strip_suffix("-max").filter(|_| max_is_effort))
    {
        short = rest;
        out.push(short.to_owned());
    }
    if let Some(short) = without_date(short) {
        out.push(short.to_owned());
    }
    if short.starts_with("gemini-") {
        out.push(format!("{short}-preview"));
    }
    if let Some(short) = without_date(&name) {
        out.push(short.to_owned());
    }
    if name.ends_with("-free") || name.ends_with(":free") {
        out.push("*-free".to_owned());
    }
    out
}

/// Cursor writes `claude-4.6-opus` for `claude-opus-4-6`.
fn version_last(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.strip_prefix("claude-")?.split('-').collect();
    let is_number = |p: &&str| p.len() <= 2 && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let numbers = parts.iter().take_while(|p| is_number(p)).count();
    let family = parts.get(numbers).filter(|_| numbers > 0)?;
    let version = parts[..numbers].join("-");
    let rest: String = parts[numbers + 1..].iter().map(|p| format!("-{p}")).collect();
    Some(format!("claude-{family}-{version}{rest}"))
}

/// Cuts `-20251001`, `@20251001` or `-2025-10-01` off the end.
fn without_date(name: &str) -> Option<&str> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some((head, tail)) = name.rsplit_once(['-', '@'])
        && tail.len() == 8
        && tail.starts_with("20")
        && digits(tail)
    {
        return Some(head);
    }
    let at = name.len().checked_sub(11)?;
    let tail = name.get(at..)?;
    let parts: Vec<&str> = tail.strip_prefix('-')?.split('-').collect();
    let ok = parts.len() == 3
        && parts[0].len() == 4
        && parts[0].starts_with("20")
        && parts.iter().all(|p| digits(p));
    ok.then(|| &name[..at])
}

#[derive(Clone, Copy)]
pub(crate) struct ModelPrice<'a>(&'a [Rate]);

impl ModelPrice<'_> {
    /// Estimated cost in USD at the list price on the day of the request.
    pub fn cost(&self, e: &Event) -> f64 {
        let rate = self.rate(e);
        let t = &e.tokens;
        let write_1h = t.cache_write_1h.min(t.cache_write);
        let usd = t.input as f64 * rate.input
            + t.output as f64 * rate.output
            + t.cache_read as f64 * rate.cache_read
            + (t.cache_write - write_1h) as f64 * rate.cache_write
            + write_1h as f64 * rate.cache_write_1h;
        usd / 1e6 * factor(rate, e) + f64::from(e.web_searches) * USD_PER_WEB_SEARCH
    }

    /// How much less that is than without a cache, when everything read from it
    /// or written to it would have been normal input. Less than nothing if
    /// writing cost more than reading saved.
    pub fn saved(&self, e: &Event) -> f64 {
        let rate = self.rate(e);
        let t = &e.tokens;
        let write_1h = t.cache_write_1h.min(t.cache_write);
        let usd = t.cache_read as f64 * (rate.input - rate.cache_read)
            - (t.cache_write - write_1h) as f64 * (rate.cache_write - rate.input)
            - write_1h as f64 * (rate.cache_write_1h - rate.input);
        usd / 1e6 * factor(rate, e)
    }

    fn rate(&self, e: &Event) -> &Rate {
        let since = self
            .0
            .iter()
            .map(|r| r.from_ms)
            .filter(|&f| f <= e.ts)
            .max()
            .unwrap_or(self.0[0].from_ms);
        let prompt = e.tokens.prompt();
        // An event that sums up several requests says nothing about the length
        // of any one prompt, so it gets the normal price.
        let one_request = e.requests <= 1 && !e.many;
        self.0
            .iter()
            .filter(|r| r.from_ms == since)
            .filter(|r| r.above_prompt == 0 || (one_request && prompt > r.above_prompt))
            .max_by_key(|r| r.above_prompt)
            .unwrap_or(&self.0[0])
    }
}

fn factor(rate: &Rate, e: &Event) -> f64 {
    let speed = match e.speed {
        Speed::Standard => 1.0,
        Speed::Fast => rate.fast,
        Speed::Ultrafast => rate.ultrafast,
        Speed::Flex => rate.flex,
    };
    speed * if e.us_only { US_ONLY_FACTOR } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Tokens;

    fn cost(model: &str, ts: &str, tokens: Tokens) -> f64 {
        let e = Event {
            ts: crate::num::time_ms(ts).unwrap(),
            tokens,
            requests: 1,
            ..Event::default()
        };
        Prices::bundled().find(model).unwrap().cost(&e)
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }

    #[test]
    fn matches_the_worked_example_on_anthropics_price_page() {
        let t = Tokens { input: 10_000, cache_read: 40_000, output: 15_000, ..Tokens::default() };
        // $0.04 + $0.008 + $0.30
        near(cost("claude-opus-5-6", "2026-12-24T00:00:00Z", t), 0.348);
    }

    #[test]
    fn charges_one_hour_cache_writes_separately() {
        let t = Tokens { cache_write: 3_000_000, cache_write_1h: 1_000_000, ..Tokens::default() };
        near(cost("claude-opus-5-6", "2026-12-24T00:00:00Z", t), 2.0 * 5.0 + 8.0);
    }

    #[test]
    fn uses_the_long_prompt_price_only_above_the_limit() {
        let t = |input| Tokens { input, ..Tokens::default() };
        near(cost("claude-haiku-5-5", "2026-12-24T00:00:00Z", t(100_000)), 0.01);
        near(cost("claude-haiku-5-5", "2026-12-24T00:00:00Z", t(200_000)), 0.1);
        near(cost("gpt-6.2-sol", "2026-12-24T00:00:00Z", t(1_000_000)), 4.0);
    }

    #[test]
    fn knows_other_spellings() {
        let prices = Prices::bundled();
        for (known, other) in [
            ("claude-sonnet-4-6", "claude-4.6-sonnet-1m-thinking"),
            ("claude-opus-4-6", "anthropic/claude-opus-4.6:thinking"),
            ("gpt-5.4", "openai.gpt-5.4"),
        ] {
            assert!(prices.find(known).is_some(), "{known}");
            assert!(prices.find(other).is_some(), "{other}");
        }
    }

    #[test]
    fn follows_price_changes_by_date() {
        let t = Tokens { input: 1_000_000, ..Tokens::default() };
        near(cost("gemini-3.8-flash", "2026-12-31T12:00:00Z", t), 0.75);
        near(cost("gemini-3.8-flash", "2027-01-02T00:00:00Z", t), 1.5);
        near(cost("gemini-4-argon", "2026-11-01T00:00:00Z", t), 2.0);
    }

    #[test]
    fn finds_models_under_the_names_tools_write() {
        let p = Prices::bundled();
        for name in [
            "claude-haiku-4-5-20251001",
            "claude-opus-4-1-20250805",
            "anthropic/claude-opus-4.6",
            "us.anthropic.claude-sonnet-5-6",
            "claude-opus-4.6-1m",
            "claude-opus-4-6[1m]",
            "openai/gpt-6.2-sol",
            "models/gemini-3.8-flash",
            "gemini-3.8-flash-tiered",
            "gemini-3.1-pro-low",
            "gemini-4-hydrogen-tiered-high",
            "claude-opus-5-6-thinking",
            "anthropic.claude-sonnet-4-5-20250929-v1:0",
            "us.anthropic.claude-sonnet-4-5-20250929-v1:0",
            "global.anthropic.claude-opus-4-6-v1",
            "claude-opus-4-6@default",
            "claude-opus-4-5@20251101",
            "claude-4.5-sonnet-thinking",
            "claude-4.6-opus-high-thinking",
            "claude-4.6-opus-max-thinking",
            "claude-4-sonnet",
            "claude-opus-4-6-max",
            "gpt-6.2-sol-max",
        ] {
            assert!(p.find(name).is_some(), "{name}");
        }
        let e = Event { tokens: Tokens { input: 1_000_000, ..Tokens::default() }, ..Event::default() };
        for free in ["big-pickle", "beam-free", "opencode/deepseek-v4.1-flash-free"] {
            assert_eq!(p.find(free).unwrap().cost(&e), 0.0, "{free}");
        }
        assert!(p.find("my-local-model").is_none());
        assert!(p.find("gpt-6.2-sol-codex-max").is_none());
        assert!(p.find("é-2026-01-0").is_none());
    }
}
