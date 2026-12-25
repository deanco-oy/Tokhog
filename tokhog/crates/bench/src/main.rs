//! `tokhog-bench generate FOLDER SESSIONS` writes made-up Claude Code and
//! Codex logs, half of the sessions each, about 380 KB a session.
//!
//! `tokhog-bench watch FOLDER SECONDS` keeps the library open on them the way
//! a window would, adds one answer every two seconds, and reports the cost.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokhog_core::{Env, Live, Tool};

/// A small random number generator, the same numbers every time.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

const TURNS: u64 = 60;
const FIRST_DAY: i64 = 1_788_000_000; // 2026-08-29

fn time(second: i64) -> String {
    let days = second.div_euclid(86_400);
    let s = second.rem_euclid(86_400);
    // Days since 1970 to a date, after Howard Hinnant's well-known algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", s / 3600, s / 60 % 60, s % 60)
}

fn uuid(r: &mut Random) -> String {
    let (a, b) = (r.below(u64::MAX), r.below(u64::MAX));
    format!("{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}", a >> 32, a >> 16 & 0xffff, a & 0xfff, b >> 52, b & 0xffff_ffff_ffff)
}

fn filler(r: &mut Random, bytes: u64) -> String {
    const WORDS: [&str; 8] = ["let ", "value ", "the \"file\" ", "return\n", "usage ", "0x3f ", "fn main ", "tokens "];
    let mut s = String::new();
    while (s.len() as u64) < bytes {
        s.push_str(WORDS[r.below(8) as usize]);
    }
    s
}

fn claude_answer(r: &mut Random, session: &str, at: i64, text: &str) -> [Value; 2] {
    let models = ["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"];
    let usage = json!({ "input_tokens": r.below(50), "output_tokens": 50 + r.below(3000),
        "cache_read_input_tokens": r.below(200_000), "cache_creation_input_tokens": 0, "service_tier": "standard" });
    let (message, request) = (uuid(r), uuid(r));
    let model = models[r.below(3) as usize];
    [json!({ "type": "text", "text": text }), json!({ "type": "tool_use", "id": "t", "name": "Bash", "input": {} })].map(|block| {
        json!({ "parentUuid": uuid(r), "isSidechain": false, "type": "assistant", "uuid": uuid(r), "sessionId": session,
            "timestamp": time(at), "requestId": format!("req_{request}"), "cwd": "/work/project", "version": "2.1.300",
            "message": { "id": format!("msg_{message}"), "type": "message", "role": "assistant", "model": model,
                "content": [block], "stop_reason": null, "usage": usage } })
    })
}

fn claude(r: &mut Random, home: &Path, n: u64, start: i64) -> std::io::Result<()> {
    let session = uuid(r);
    let dir = home.join(format!(".claude/projects/-work-project-{}", n % 20));
    fs::create_dir_all(&dir)?;
    let mut out = BufWriter::new(File::create(dir.join(format!("{session}.jsonl")))?);
    for turn in 0..TURNS {
        let at = start + turn as i64 * 40;
        let text = filler(r, 4200);
        let user = json!({ "type": "user", "uuid": uuid(r), "sessionId": session, "timestamp": time(at),
            "message": { "role": "user", "content": [{ "type": "tool_result", "content": text }] } });
        writeln!(out, "{user}")?;
        let text = filler(r, 700);
        for line in claude_answer(r, &session, at + 20, &text) {
            writeln!(out, "{line}")?;
        }
    }
    out.flush()
}

fn codex(r: &mut Random, home: &Path, start: i64) -> std::io::Result<()> {
    let session = uuid(r);
    let day = time(start);
    let dir = home.join(".codex/sessions").join(day[..10].replace('-', "/"));
    fs::create_dir_all(&dir)?;
    let name = format!("rollout-{}-{session}.jsonl", day[..19].replace(':', "-"));
    let mut out = BufWriter::new(File::create(dir.join(name))?);
    let mut write = |at: i64, kind: &str, payload: Value| {
        writeln!(out, "{}", json!({ "timestamp": time(at), "type": kind, "payload": payload }))
    };
    write(start, "session_meta", json!({ "id": session, "timestamp": time(start), "cwd": "/work", "originator": "codex_cli_rs",
        "cli_version": "0.150.0", "source": "cli" }))?;
    let (mut input, mut cached, mut output) = (0, 0, 0);
    for turn in 0..TURNS {
        let at = start + turn as i64 * 40;
        write(at, "turn_context", json!({ "cwd": "/work", "model": "gpt-6.2-sol", "effort": "medium" }))?;
        let text = filler(r, 5000);
        write(at, "response_item", json!({ "type": "function_call_output", "call_id": "c", "output": text }))?;
        let (i, o) = (1000 + r.below(150_000), 50 + r.below(3000));
        let c = i * 3 / 4;
        (input, cached, output) = (input + i, cached + c, output + o);
        let usage = |i: u64, c: u64, o: u64| {
            json!({ "input_tokens": i, "cached_input_tokens": c, "output_tokens": o, "reasoning_output_tokens": 0, "total_tokens": i + o })
        };
        write(at + 20, "event_msg", json!({ "type": "token_count", "info": { "total_token_usage": usage(input, cached, output),
            "last_token_usage": usage(i, c, o), "model_context_window": 400_000 }, "rate_limits": null }))?;
    }
    out.flush()
}

fn generate(home: &Path, sessions: u64) -> std::io::Result<()> {
    let mut r = Random(0x2545_f491_4f6c_dd1d);
    for n in 0..sessions {
        let start = FIRST_DAY + (n * 110 * 86_400 / sessions) as i64;
        if n % 2 == 0 { claude(&mut r, home, n, start)? } else { codex(&mut r, home, start)? }
    }
    Ok(())
}

/// Processor time of this process so far, where the system tells it simply.
fn cpu() -> Option<Duration> {
    let text = fs::read_to_string("/proc/self/stat").ok()?;
    let mut fields = text.rsplit_once(')')?.1.split_whitespace().skip(11);
    let ticks: u64 = fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?;
    Some(Duration::from_millis(ticks * 10))
}

fn memory(name: &str) -> String {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    status.lines().find_map(|l| l.strip_prefix(name)).unwrap_or(" unknown").trim().to_owned()
}

fn watch(home: &Path, seconds: u64) -> std::io::Result<()> {
    let env = Env { home: home.to_owned(), vars: Default::default(), folders: vec![], removed: vec![] };
    let data = home.join("tokhog-data");
    let _ = fs::remove_dir_all(&data);
    let tools = vec![Tool::Claude, Tool::Codex, Tool::OpenCode];
    let start = Instant::now();
    let mut live = Live::open_in(env, data, tools.clone());
    let first = live.refresh();
    println!("first import: {:?} for {:.0} MB, peak memory {}", start.elapsed(), first.bytes_read as f64 / 1e6, memory("VmHWM:"));
    drop(live);

    // The same again the way a window does it.
    fs::remove_dir_all(home.join("tokhog-data"))
        .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })?;
    let env = Env { home: home.to_owned(), vars: Default::default(), folders: vec![], removed: vec![] };
    let mut live = Live::open_in(env, home.join("tokhog-data"), tools);
    let start = Instant::now();
    let mut steps = vec![];
    loop {
        let step = Instant::now();
        let p = live.step(Duration::from_millis(200));
        live.snapshot();
        steps.push(step.elapsed());
        if p.finished {
            break;
        }
    }
    println!(
        "in {} steps of 200 ms: {:?}, first numbers after {:?}, longest step {:?}",
        steps.len(), start.elapsed(), steps[0], steps.iter().max().unwrap()
    );
    live.save()?;

    let log: PathBuf = home.join(".claude/projects/-work-project-0/live.jsonl");
    File::create(&log)?;
    let mut r = Random(99);
    let rounds = (seconds / 2).max(1);
    let before = cpu();
    let mut slowest = Duration::ZERO;
    let mut sum = Duration::ZERO;
    let mut reading = Duration::ZERO;
    for _ in 0..rounds {
        let mut out = OpenOptions::new().append(true).open(&log)?;
        writeln!(out, "{}", claude_answer(&mut r, "live", FIRST_DAY, "hello")[0])?;
        let start = Instant::now();
        let stats = live.step_for(std::slice::from_ref(&log), Duration::from_millis(200));
        reading += start.elapsed();
        assert!(stats.changed);
        let shot = live.snapshot();
        assert!(shot.all.total.input > 0);
        live.limits();
        live.sessions(Duration::from_secs(1800));
        slowest = slowest.max(start.elapsed());
        sum += start.elapsed();
        std::thread::sleep(Duration::from_secs(2));
    }
    println!("update after one new line: {:?} on average, {slowest:?} at most, of which reading {:?}", sum / rounds as u32, reading / rounds as u32);
    if let (Some(a), Some(b)) = (before, cpu()) {
        println!("processor use: {:.2}% of one core", (b - a).as_secs_f64() / (rounds * 2) as f64 * 100.0);
    }
    println!("memory while watching: {}", memory("VmRSS:"));
    fs::remove_file(log)
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[1..] {
        ["generate", home, n] => generate(Path::new(home), n.parse().expect("a number of sessions")),
        ["watch", home, n] => watch(Path::new(home), n.parse().expect("a number of seconds")),
        _ => {
            eprintln!("usage: tokhog-bench generate FOLDER SESSIONS | watch FOLDER SECONDS");
            std::process::exit(2);
        }
    }
}
