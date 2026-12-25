//! Cursor keeps its token counts on its servers. This crate puts them into
//! `folder`, where the counter finds them, in one of two ways:
//!
//! - [`import`] copies a usage file the person exported from the dashboard.
//! - [`sync`] asks Cursor's documented Admin API, with a key that a team admin
//!   made for this purpose. Nothing is asked unless a key was stored.
//!
//! Only this crate and `tokhog-ask` open network connections.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

pub const API: &str = "https://api.cursor.com";
/// For systems without a key store, and for scripts.
pub const KEY_VARIABLE: &str = "CURSOR_ADMIN_API_KEY";

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How far the first sync goes back.
const FIRST_DAYS: i64 = 90;
/// Cursor bills some requests late, so the last days are asked for again.
const AGAIN_DAYS: i64 = 3;
const PAGE: usize = 1000;
/// Cursor allows 60 requests a minute.
const PAUSE: Duration = Duration::from_millis(1100);

#[derive(Debug)]
pub enum Error {
    /// No key was stored.
    NoKey,
    /// Cursor refused the key.
    Refused,
    /// Cursor asked to slow down.
    TooMany,
    NotAnExport,
    /// An export, but without a request that can be read.
    Empty,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::NoKey => write!(f, "no Cursor team key is stored; run `tokhog cursor connect`"),
            Error::Refused => write!(
                f,
                "Cursor refused the key; it must be an Admin API key made by a team admin"
            ),
            Error::TooMany => write!(f, "Cursor asks to wait; try again in an hour"),
            Error::NotAnExport => write!(f, "this is not a usage file exported from Cursor"),
            Error::Empty => write!(f, "this file has no usage that Tokhog can read"),
            Error::Other(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Other(e.to_string())
    }
}

/// Copies an exported usage file into `folder`, without names and addresses.
pub fn import(file: &Path, folder: &Path) -> Result<PathBuf, Error> {
    if fs::metadata(file)?.len() > 256 << 20 {
        return Err(Error::NotAnExport);
    }
    let text = tokhog_core::cursor_export(&fs::read_to_string(file)?).ok_or(Error::NotAnExport)?;
    if !tokhog_core::cursor_has_usage(&text) {
        return Err(Error::Empty);
    }
    fs::create_dir_all(folder)?;
    // Earlier versions kept the names and addresses too.
    for old in fs::read_dir(folder)?.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "csv")) {
        if let Some(less) = fs::read_to_string(&old).ok().and_then(|t| tokhog_core::cursor_export(&t).filter(|l| *l != t)) {
            fs::write(&old, less)?;
        }
    }
    let name = short_name(file);
    // Cursor gives many exports the same name, and each can hold other days.
    for n in 1.. {
        let to = folder.join(if n == 1 { format!("{name}.csv") } else { format!("{name}-{n}.csv") });
        match fs::read_to_string(&to) {
            Ok(old) if old == text => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::write(&to, text)?;
                return Ok(to);
            }
            // Something else has that name.
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::InvalidData || to.exists() => {}
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!("some name is free")
}

/// The file's name without its ending, with room for a number behind it: systems allow
/// 255 bytes or so.
fn short_name(file: &Path) -> String {
    let name = file.file_stem().and_then(|n| n.to_str()).unwrap_or("usage");
    name.chars().take(60).collect()
}

/// Says that the team's file holds what everyone used. Versions before 0.10 also put
/// what was asked for one member in there, so without this it may hold less.
const EVERYONE: &str = "team.everyone";

/// Gets team usage since the last sync; returns how many events came.
/// `email` limits it to one member. Names and addresses are not kept.
///
/// A member has a file of their own, named by a hash. The counter leaves out requests
/// that are in both.
pub fn sync(api: &str, key: &str, email: Option<&str>, folder: &Path) -> Result<usize, Error> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let file = folder.join(match email {
        Some(email) => format!("member-{:016x}.jsonl", hash(&email.trim().to_lowercase())),
        None => "team.jsonl".to_owned(),
    });
    let everyone = folder.join(EVERYONE);
    let old = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let is_whole = email.is_some() || everyone.exists();
    let newest = old.lines().filter_map(time_of).max().filter(|_| is_whole);
    let since = newest.map_or(now - FIRST_DAYS * DAY_MS, |t| t - AGAIN_DAYS * DAY_MS);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .max_redirects(0)
        .http_status_as_error(false)
        .tls_config(tls())
        .build()
        .into();
    let mut lines = vec![];
    for page in 1.. {
        if page > 1 {
            std::thread::sleep(PAUSE);
        }
        let mut ask = json!({ "startDate": since, "endDate": now, "page": page, "pageSize": PAGE });
        if let Some(email) = email {
            ask["email"] = email.into();
        }
        let mut answer = agent
            .post(format!("{api}/teams/filtered-usage-events"))
            .header("Authorization", basic(key))
            .send_json(&ask)
            .map_err(|e| Error::Other(format!("could not reach Cursor: {e}")))?;
        match answer.status().as_u16() {
            200 => {}
            401 | 403 => return Err(Error::Refused),
            429 => return Err(Error::TooMany),
            n => return Err(Error::Other(format!("Cursor answered with error {n}"))),
        }
        let body: Value = answer
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_json()
            .map_err(|e| Error::Other(format!("could not read Cursor's answer: {e}")))?;
        lines.extend(body["usageEvents"].as_array().into_iter().flatten().filter_map(keep));
        if body["pagination"]["hasNextPage"] != true {
            break;
        }
    }

    // Nothing at all is more likely a problem there, or an address with other capitals,
    // than that those days were taken back.
    if lines.is_empty() && !old.is_empty() {
        return Ok(0);
    }
    // Only now that everything arrived, replace the days asked for.
    let mut text: String = old
        .lines()
        .filter(|l| time_of(l).is_some_and(|t| t < since))
        .flat_map(|l| [l, "\n"])
        .collect();
    let count = lines.len();
    lines.sort();
    for (_, line) in lines {
        text.push_str(&line);
        text.push('\n');
    }
    fs::create_dir_all(folder)?;
    let temp = file.with_extension("tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, &file)?;
    if email.is_none() {
        fs::write(&everyone, "")?;
    }
    Ok(count)
}

/// FNV-1a. The names of files must stay the same, so nothing that may change.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Windows and macOS check certificates themselves.
#[cfg(any(windows, target_os = "macos"))]
fn tls() -> ureq::tls::TlsConfig {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::default()
}

fn time_of(line: &str) -> Option<i64> {
    let v: Value = serde_json::from_str(line).ok()?;
    v["timestamp"].as_str()?.parse().ok()
}

/// The part of an event that is needed for counting.
fn keep(event: &Value) -> Option<(i64, String)> {
    let usage = &event["tokenUsage"];
    let time = &event["timestamp"];
    let at: i64 = time.as_str().map_or_else(|| time.as_i64(), |s| s.parse().ok())?;
    usage.is_object().then(|| {
        let line = json!({
            "timestamp": at.to_string(),
            "model": event["model"],
            "conversationId": event["conversationId"],
            "tokenUsage": usage,
        });
        (at, line.to_string())
    })
}

/// The key goes in as the user name, with an empty password.
fn basic(key: &str) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("Basic ");
    for three in format!("{key}:").as_bytes().chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..4 {
            if i <= three.len() {
                out.push(LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The stored key, or the one in [`KEY_VARIABLE`].
pub fn key() -> Result<String, Error> {
    if let Ok(key) = std::env::var(KEY_VARIABLE)
        && !key.trim().is_empty()
    {
        return Ok(key.trim().to_owned());
    }
    store::get()
}

/// Puts the key into Windows Credential Manager or the macOS Keychain.
pub fn store_key(key: &str) -> Result<(), Error> {
    store::set(key.trim())
}

pub fn forget_key() -> Result<(), Error> {
    store::forget()
}

/// Deletes everything imported or fetched.
pub fn forget_usage(folder: &Path) -> Result<(), Error> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod store {
    use super::Error;

    fn entry() -> Result<keyring::Entry, Error> {
        keyring::Entry::new("tokhog", "cursor-admin-key").map_err(other)
    }

    /// Where the key was before this program got its name.
    fn old() -> Result<keyring::Entry, Error> {
        keyring::Entry::new("toktally", "cursor-admin-key").map_err(other)
    }

    fn other(e: keyring::Error) -> Error {
        Error::Other(format!("could not use the system's key store: {e}"))
    }

    pub fn get() -> Result<String, Error> {
        match entry()?.get_password() {
            Err(keyring::Error::NoEntry) => {}
            answer => return answer.map_err(other),
        }
        let key = old()?.get_password().map_err(|e| match e {
            keyring::Error::NoEntry => Error::NoKey,
            e => other(e),
        })?;
        if set(&key).is_ok() {
            let _ = old()?.delete_credential();
        }
        Ok(key)
    }

    pub fn set(key: &str) -> Result<(), Error> {
        entry()?.set_password(key).map_err(other)
    }

    pub fn forget() -> Result<(), Error> {
        for entry in [old()?, entry()?] {
            match entry.delete_credential() {
                Err(keyring::Error::NoEntry) | Ok(()) => {}
                Err(e) => return Err(other(e)),
            }
        }
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod store {
    use super::{Error, KEY_VARIABLE};

    pub fn get() -> Result<String, Error> {
        Err(Error::NoKey)
    }

    pub fn set(_: &str) -> Result<(), Error> {
        Err(Error::Other(format!("no key store on this system; set {KEY_VARIABLE} instead")))
    }

    pub fn forget() -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// Answers each connection with the next of `bodies`; returns the requests.
    fn server(bodies: Vec<(u16, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let run = std::thread::spawn(move || {
            let mut seen = vec![];
            for (status, body) in bodies {
                let (mut s, _) = listener.accept().unwrap();
                let mut got = vec![];
                let mut part = [0; 4096];
                while !got.contains(&b'}') {
                    let n = s.read(&mut part).unwrap();
                    got.extend(&part[..n]);
                }
                write!(
                    s,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                seen.push(String::from_utf8(got).unwrap());
            }
            seen
        });
        (api, run)
    }

    fn event(at: i64, output: u64) -> Value {
        json!({ "timestamp": at.to_string(), "userEmail": "person@example.com", "model": "composer-2",
                "conversationId": "c1", "tokenUsage": { "inputTokens": 5, "outputTokens": output, "totalCents": 1.5 } })
    }

    #[test]
    fn follows_pages_and_replaces_the_last_days() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        let page = |events: Vec<Value>, more: bool| {
            (200, json!({ "usageEvents": events, "pagination": { "hasNextPage": more } }).to_string())
        };
        let (api, run) = server(vec![
            page(vec![event(now - 1000, 7), event(now - 2000, 8)], true),
            page(vec![event(now - 10 * DAY_MS, 9)], false),
        ]);
        assert_eq!(sync(&api, "key", None, dir.path()).unwrap(), 3);
        let asked = run.join().unwrap();
        assert!(asked[0].contains("Basic a2V5Og=="), "{}", asked[0]);

        let (api, run) = server(vec![page(vec![event(now - 1000, 70)], false)]);
        assert_eq!(sync(&api, "key", None, dir.path()).unwrap(), 1);
        run.join().unwrap();
        let text = fs::read_to_string(dir.path().join("team.jsonl")).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("\"outputTokens\":9") && text.contains("\"outputTokens\":70"));
        assert!(!text.contains("person@example.com"));
    }

    #[test]
    fn one_member_and_the_whole_team_do_not_mix() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        let sync_with = |email: Option<&str>, events: Vec<Value>| -> i64 {
            let body = json!({ "usageEvents": events, "pagination": { "hasNextPage": false } }).to_string();
            let (api, run) = server(vec![(200, body)]);
            sync(&api, "key", email, dir.path()).unwrap();
            let asked = run.join().unwrap().remove(0);
            let from = asked.split("\"startDate\":").nth(1).unwrap();
            let from: String = from.trim().chars().take_while(char::is_ascii_digit).collect();
            (now - from.parse::<i64>().unwrap()) / DAY_MS
        };
        let (mine, other) = (event(now - 1000, 7), event(now - 2000, 8));
        // As versions before 0.10 left it after asking for one member.
        fs::write(dir.path().join("team.jsonl"), keep(&mine).unwrap().1 + "\n").unwrap();
        let me = Some("Person@example.com");
        assert!(sync_with(me, vec![mine.clone()]) >= 89);
        // The first time for everyone goes back all the way.
        assert!(sync_with(None, vec![mine.clone(), other.clone()]) >= 89);
        assert!(sync_with(None, vec![mine.clone(), other]) <= 4);
        // One member's leaves the others alone.
        assert!(sync_with(Some("person@example.com "), vec![mine]) <= 4);
        let team = fs::read_to_string(dir.path().join("team.jsonl")).unwrap();
        assert_eq!(team.lines().count(), 2);
        let names: Vec<String> =
            fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(!names.concat().contains("erson"));

        // Counted together, nothing counts twice.
        let home = tempfile::tempdir().unwrap();
        let env = tokhog_core::Env {
            home: home.path().to_owned(),
            vars: Default::default(),
            folders: vec![(tokhog_core::Tool::Cursor, dir.path().to_owned())],
            removed: vec![],
        };
        let tools = vec![tokhog_core::Tool::Cursor];
        let mut live = tokhog_core::Live::open_in(env, home.path().join("data"), tools);
        live.refresh();
        assert_eq!(live.snapshot().all.total.output, 15);
        forget_usage(dir.path()).unwrap();
        assert!(!dir.path().exists());
    }

    #[test]
    fn a_refused_key_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("team.jsonl"), "old").unwrap();
        let (api, run) = server(vec![(401, "{}".to_owned())]);
        assert!(matches!(sync(&api, "bad", None, dir.path()), Err(Error::Refused)));
        run.join().unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("team.jsonl")).unwrap(), "old");
    }

    #[test]
    fn imports_only_cursor_exports() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.csv");
        fs::write(&file, "a,b\n1,2\n").unwrap();
        assert!(matches!(import(&file, &dir.path().join("in")), Err(Error::NotAnExport)));
    }

    #[test]
    fn does_not_claim_to_import_what_it_cannot_read() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("in");
        let file = dir.path().join("x.csv");
        let head = "Date,Model,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Cost\n";
        for rows in ["", "yesterday,gpt-6.2-sol,1,2,3,4,0.5\n"] {
            fs::write(&file, format!("{head}{rows}")).unwrap();
            assert!(matches!(import(&file, &folder), Err(Error::Empty)));
        }
        assert!(!folder.exists());
    }

    #[test]
    fn an_empty_answer_does_not_undo_what_was_fetched() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        for events in [vec![event(now - 1000, 7)], vec![]] {
            let body = json!({ "usageEvents": events, "pagination": { "hasNextPage": false } }).to_string();
            let (api, run) = server(vec![(200, body)]);
            sync(&api, "key", Some("Person@Example.com"), dir.path()).unwrap();
            run.join().unwrap();
        }
        let file = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_to_string(file).unwrap().lines().count(), 1);
    }

    #[test]
    fn keeps_two_exports_of_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("in");
        let file = dir.path().join("usage.csv");
        let head = "Date,Model,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Cost\n";
        for day in ["2026-11-01", "2026-12-01", "2026-11-01"] {
            fs::write(&file, format!("{head}{day},gpt-6.2-sol,1,2,3,4,0.5\n")).unwrap();
            import(&file, &folder).unwrap();
        }
        // The third is the first again.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn a_very_long_name_is_cut() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("in");
        let file = dir.path().join("a".repeat(240) + ".csv");
        for cost in [1, 2] {
            let row = format!("\"2026-12-01T10:00:00.000Z\",\"gpt\",\"1\",\"2\",\"3\",\"4\",\"10\",\"{cost}\"");
            let head = "Date,Model,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Total Tokens,Cost";
            fs::write(&file, format!("{head}\n{row}\n")).unwrap();
            import(&file, &folder).unwrap();
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn keeps_no_names_of_an_import() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("in");
        let file = dir.path().join("x.csv");
        let text = "Date,User,Model,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Cost\n\
                    2026-12-01,\"person@example.com\",\"a \"\"b\"\", c\",1,2,3,4,0.5\n";
        fs::write(&file, text).unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("older.csv"), text).unwrap();
        let to = import(&file, &folder).unwrap();
        for kept in [to, folder.join("older.csv")] {
            let kept = fs::read_to_string(kept).unwrap();
            assert!(!kept.contains("person") && kept.contains(r#""a ""b"", c","1","2","3","4","0.5""#), "{kept}");
        }
    }
}
