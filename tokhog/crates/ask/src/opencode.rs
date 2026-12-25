//! OpenCode's paid plan Go has limits, which its service tells to whoever has a
//! key for it: <https://opencode.ai/docs/go/>

use std::time::Duration;

use serde_json::Value;
use tokhog_core::{Answer, Tool};

use crate::{Error, time};

const ADDRESS: &str = "https://opencode.ai/inference/go/v1/usage";
/// For systems without a key store, and for scripts.
pub const KEY_VARIABLE: &str = "OPENCODE_GO_API_KEY";

/// Asks with the stored key.
pub fn opencode_go() -> Result<Vec<Answer>, Error> {
    let key = std::env::var(KEY_VARIABLE).ok().filter(|k| !k.trim().is_empty());
    ask(ADDRESS, key.map_or_else(store::get, Ok)?.trim())
}

/// Puts the key into Windows Credential Manager or the macOS Keychain.
pub fn store_key(key: &str) -> Result<(), Error> {
    store::set(key.trim())
}

pub fn forget_key() -> Result<(), Error> {
    store::forget()
}

fn ask(address: &str, key: &str) -> Result<Vec<Answer>, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        // The key must not go anywhere else.
        .max_redirects(0)
        .http_status_as_error(false)
        .tls_config(tls())
        .build()
        .into();
    let mut answer = agent
        .get(address)
        .header("Authorization", format!("Bearer {key}"))
        .call()
        .map_err(|e| Error::Other(format!("could not reach OpenCode: {e}")))?;
    match answer.status().as_u16() {
        200 => {}
        401 => return Err(Error::WrongKey),
        403 => return Err(Error::NoPlan),
        n => return Err(Error::Other(format!("OpenCode answered with error {n}"))),
    }
    let body: Value =
        answer.body_mut().read_json().map_err(|e| Error::Other(format!("could not read OpenCode's answer: {e}")))?;
    let list: Vec<Answer> = [("rolling", 300), ("weekly", 7 * 24 * 60), ("monthly", 30 * 24 * 60)]
        .into_iter()
        .filter_map(|(id, minutes)| {
            let meter = &body["usage"][id];
            let used_percent = meter["percent"].as_f64()?;
            // An unused 5-hour window has not begun; its reset time is made up.
            let begun = id != "rolling" || used_percent > 0.0;
            Some(Answer {
                tool: Tool::OpenCode,
                id: id.to_owned(),
                name: None,
                plan: Some("go".to_owned()),
                minutes,
                used_percent,
                resets_at: time(meter["resetsAt"].as_str()).filter(|_| begun),
            })
        })
        .collect();
    if list.is_empty() { Err(Error::Other("OpenCode's answer has no limits".to_owned())) } else { Ok(list) }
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

#[cfg(any(windows, target_os = "macos"))]
mod store {
    use super::Error;

    fn entry() -> Result<keyring::Entry, Error> {
        keyring::Entry::new("tokhog", "opencode-go-key").map_err(other)
    }

    /// Where the key was before this program got its name.
    fn old() -> Result<keyring::Entry, Error> {
        keyring::Entry::new("toktally", "opencode-go-key").map_err(other)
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

    fn answer(status: u16, body: &str) -> (Result<Vec<Answer>, Error>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/usage", listener.local_addr().unwrap());
        let text = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let run = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = [0; 4096];
            let n = s.read(&mut got).unwrap();
            s.write_all(text.as_bytes()).unwrap();
            String::from_utf8_lossy(&got[..n]).to_lowercase()
        });
        (ask(&address, "Key"), run.join().unwrap())
    }

    #[test]
    fn reads_the_three_meters_and_tells_errors_apart() {
        let body = r#"{"usage": {
            "rolling": {"status": "ok", "percent": 0, "resetsAt": "2026-12-24T20:00:00.000Z"},
            "weekly": {"status": "rate-limited", "percent": 100, "resetsAt": "2026-12-28T00:00:00.000Z"},
            "monthly": {"status": "ok", "percent": 50, "resetsAt": "2027-01-10T08:00:00.000Z"}}}"#;
        let (list, request) = answer(200, body);
        assert!(request.contains("authorization: bearer key"));
        let list: Vec<_> = list.unwrap().iter().map(|a| (a.minutes, a.used_percent, a.resets_at.is_some())).collect();
        assert_eq!(list, [(300, 0.0, false), (10_080, 100.0, true), (43_200, 50.0, true)]);
        assert!(matches!(answer(401, "{}").0, Err(Error::WrongKey)));
        assert!(matches!(answer(403, "{}").0, Err(Error::NoPlan)));
    }
}
