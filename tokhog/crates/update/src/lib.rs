//! Looks for a newer Tokhog on GitHub and puts it in the old one's place.
//!
//! One request asks GitHub's public address for the latest release. It names the
//! program and nothing else. Each download must be signed with the key whose
//! public half is built in; the private half never belongs in the repository.
//! Nothing here runs by itself: the window and the command call it only when the
//! person asked for it.

use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

/// Such as "owner/tokhog". Without it and the key there is nothing to look for.
const REPOSITORY: Option<&str> = option_env!("TOKHOG_REPOSITORY");
/// The second line of the public key file that minisign makes.
const KEY: Option<&str> = option_env!("TOKHOG_KEY");
/// Another address is only for trying this out.
const API: &str = match option_env!("TOKHOG_API") {
    Some(address) => address,
    None => "https://api.github.com",
};

/// The version of the window and the command, which are released together.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What changed, the newest version first: `## 1.2.3` and `- ` lines.
pub const CHANGELOG: &str = include_str!("../CHANGELOG.md");
/// Far more than a program needs.
const LARGEST: u64 = 100 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Program {
    Window,
    Command,
}

impl Program {
    /// What a release calls it for this system. The window on a Mac is a folder,
    /// which cannot be replaced like this, so there people get the release page.
    fn file(self) -> Option<&'static str> {
        let arm = cfg!(target_arch = "aarch64");
        Some(match self {
            Program::Window if cfg!(windows) => "tokhog-window-windows-x64.exe",
            Program::Window if cfg!(target_os = "linux") => "tokhog-window-linux-x64",
            Program::Command if cfg!(windows) => "tokhog-command-windows-x64.exe",
            Program::Command if cfg!(target_os = "macos") && arm => "tokhog-command-macos-arm64",
            Program::Command if cfg!(target_os = "macos") => "tokhog-command-macos-x64",
            Program::Command if cfg!(target_os = "linux") => "tokhog-command-linux-x64",
            _ => return None,
        })
    }
}

/// Whether this build knows where releases are and who signs them.
pub fn possible() -> bool {
    REPOSITORY.is_some() && KEY.is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// In the words of the changelog.
    pub notes: String,
    /// For people, when it cannot be installed from here.
    pub page: String,
    /// Name and address of every file in it.
    files: Vec<(String, String)>,
}

impl Release {
    fn address(&self, name: &str) -> Option<&str> {
        self.files.iter().find(|(n, _)| n == name).map(|(_, address)| address.as_str())
    }

    /// Whether `program` can be installed from here on this system.
    pub fn has(&self, program: Program) -> bool {
        program.file().is_some_and(|f| {
            self.address(f).is_some() && self.address(&format!("{f}.minisig")).is_some()
        })
    }
}

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn agent(limit: Duration) -> ureq::Agent {
    let settings = ureq::Agent::config_builder()
        .timeout_global(Some(limit))
        .http_status_as_error(false)
        .https_only(API.as_bytes()[4] == b's');
    // Windows and macOS check certificates themselves.
    #[cfg(any(windows, target_os = "macos"))]
    let settings = settings.tls_config(
        ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build(),
    );
    settings.build().into()
}

fn because<E: fmt::Display>(what: &'static str) -> impl Fn(E) -> Error {
    move |e| Error(format!("{what}: {e}"))
}

/// "0.10.2" as something that sorts after "0.9.5".
pub fn number(version: &str) -> Vec<u32> {
    let version = version.trim().trim_start_matches('v');
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// The latest release if it is newer than this program.
pub fn look() -> Result<Option<Release>, Error> {
    let Some(repository) = REPOSITORY else {
        return Ok(None);
    };
    let address = format!("{API}/repos/{repository}/releases/latest");
    let mut answer = agent(Duration::from_secs(30))
        .get(&address)
        .header("User-Agent", "Tokhog")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(because("GitHub could not be reached"))?;
    match answer.status().as_u16() {
        200 => {}
        // Nothing was released yet.
        404 => return Ok(None),
        403 | 429 => return Err(Error("GitHub is busy, try again in an hour".into())),
        n => return Err(Error(format!("GitHub answered with error {n}"))),
    }
    let body = answer
        .body_mut()
        .read_json()
        .map_err(because("GitHub's answer could not be read"))?;
    Ok(newer(&body, VERSION))
}

fn newer(body: &Value, than: &str) -> Option<Release> {
    let version = body["tag_name"].as_str()?.trim_start_matches('v');
    if number(version) <= number(than) {
        return None;
    }
    let text = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
    let file = |a: &Value| {
        let part = |name: &str| Some(a[name].as_str()?.to_owned());
        Some((part("name")?, part("browser_download_url")?))
    };
    Some(Release {
        version: version.to_owned(),
        notes: text("body"),
        page: page(text("html_url")),
        files: body["assets"].as_array().into_iter().flatten().filter_map(file).collect(),
    })
}

/// The browser opens this, so it must not be a file or another program's link.
fn page(address: String) -> String {
    if address.starts_with("https://") {
        return address;
    }
    format!("https://github.com/{}/releases/latest", REPOSITORY.unwrap_or_default())
}

/// Downloads a program and checks who signed it. `swap` puts it in place.
pub fn download(release: &Release, program: Program) -> Result<Vec<u8>, Error> {
    let missing = || Error("this release has no file for this computer".into());
    let (Some(name), Some(key)) = (program.file(), KEY) else {
        return Err(missing());
    };
    let bytes = fetch(release.address(name).ok_or_else(missing)?, LARGEST)?;
    let signature = release.address(&format!("{name}.minisig")).ok_or_else(missing)?;
    let signature = fetch(signature, 1 << 16)?;
    check(&bytes, &String::from_utf8_lossy(&signature), key, name, &release.version)?;
    Ok(bytes)
}

fn fetch(address: &str, largest: u64) -> Result<Vec<u8>, Error> {
    if !address.starts_with("https://") && API.starts_with("https://") {
        return Err(Error("the download address is not safe".into()));
    }
    let mut answer = agent(Duration::from_secs(600))
        .get(address)
        .header("User-Agent", "Tokhog")
        .call()
        .map_err(because("the download failed"))?;
    if answer.status().as_u16() != 200 {
        let n = answer.status().as_u16();
        return Err(Error(format!("the download failed with error {n}")));
    }
    let mut bytes = vec![];
    answer
        .body_mut()
        .as_reader()
        .take(largest)
        .read_to_end(&mut bytes)
        .map_err(because("the download stopped"))?;
    Ok(bytes)
}

/// The signed comment names file and version, so that an old or different file
/// with a good signature cannot be passed off as this one.
fn check(bytes: &[u8], signature: &str, key: &str, name: &str, version: &str) -> Result<(), Error> {
    let wrong = |_| Error("the download is not signed by Tokhog, so it was not installed".into());
    let key = minisign_verify::PublicKey::from_base64(key).map_err(wrong)?;
    let signature = minisign_verify::Signature::decode(signature).map_err(wrong)?;
    key.verify(bytes, &signature, false).map_err(wrong)?;
    if signature.trusted_comment() != format!("{name} {version}") {
        return Err(Error(
            "the download is for another version, so it was not installed".into(),
        ));
    }
    Ok(())
}

/// The new program is in place, and the old one is still beside it.
#[derive(Debug)]
pub struct Swapped {
    program: PathBuf,
    old: PathBuf,
}

/// Puts `bytes` in the place of `program`, which may be running.
pub fn swap(program: &Path, bytes: &[u8]) -> Result<Swapped, Error> {
    let (new, old) = (beside(program, "new"), beside(program, "old"));
    write_program(&new, bytes).map_err(because("the new version could not be saved"))?;
    let _ = fs::remove_file(&old);
    // Windows lets a running program be renamed, though not replaced.
    fs::rename(program, &old).map_err(because("the program could not be replaced"))?;
    let swapped = Swapped { program: program.to_owned(), old };
    if let Err(e) = fs::rename(&new, program) {
        let _ = swapped.back();
        return Err(because("the program could not be replaced")(e));
    }
    Ok(swapped)
}

impl Swapped {
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Puts the old program back. The new one must not be running.
    pub fn back(&self) -> io::Result<()> {
        let _ = fs::remove_file(&self.program);
        fs::rename(&self.old, &self.program)
    }
}

/// Deletes the version before, once the new one has proved itself.
pub fn forget_old(program: &Path) {
    let _ = fs::remove_file(beside(program, "old"));
}

/// "Tokhog.exe" is kept as "Tokhog.old.exe".
fn beside(program: &Path, word: &str) -> PathBuf {
    match program.extension() {
        Some(end) => program.with_extension(format!("{word}.{}", end.to_string_lossy())),
        None => program.with_extension(word),
    }
}

fn write_program(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made for this test only: `rsign generate`, then `rsign sign`.
    const KEY: &str = "RWRaOH0rbteRkOmxeZ09TalA130zpvWOJ8UTsYB+xbmofygyTGo8aKTF";
    const SIGNATURE: &str = "untrusted comment: signature from rsign secret key\nRURaOH0rbteRkMwkKLTSKTL1H8K8OS8FhyPgQHXQIyugoa53AWE3aQJWbk4mJCY5D/IccWLv4n87BUqH0x7MfzIPzyGDr1+TlgY=\ntrusted comment: a.exe 0.3.0\nhqXch5dWdn+r/9PxmRVhQSKPSF7NcmSFRjnf1RvI5ip/tkhZh2A4VF9EFYQlDRIKx0DkHgIAW0HmrnG3JkPkCw==\n";

    #[test]
    fn only_newer_releases_count() {
        let body = serde_json::json!({
            "tag_name": "v0.10.0", "body": "- Better", "html_url": "https://example.com/r",
            "assets": [{ "name": "a.exe", "browser_download_url": "https://example.com/a.exe" }],
        });
        let found = newer(&body, "0.9.5").unwrap();
        assert_eq!(found.version, "0.10.0");
        assert_eq!(found.address("a.exe"), Some("https://example.com/a.exe"));
        assert!(!found.has(Program::Window));
        for same_or_later in ["0.10.0", "0.10.1", "1.0.0"] {
            assert_eq!(newer(&body, same_or_later), None);
        }
        assert_eq!(newer(&serde_json::json!({}), "0.1.0"), None);
    }

    #[test]
    fn only_the_signed_file_and_version_are_taken() {
        let good =
            |bytes: &[u8], name, version| check(bytes, SIGNATURE, KEY, name, version).is_ok();
        assert!(good(b"the program\n", "a.exe", "0.3.0"));
        assert!(!good(b"another program\n", "a.exe", "0.3.0"));
        assert!(!good(b"the program\n", "a.exe", "0.4.0"));
        assert!(!good(b"the program\n", "b.exe", "0.3.0"));
        assert!(check(b"the program\n", "", KEY, "a.exe", "0.3.0").is_err());
    }

    #[test]
    fn the_old_program_can_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("Tokhog.exe");
        fs::write(&program, "old").unwrap();
        let swapped = swap(&program, b"new").unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "new");
        assert_eq!(fs::read_to_string(dir.path().join("Tokhog.old.exe")).unwrap(), "old");
        swapped.back().unwrap();
        assert_eq!(fs::read_to_string(&program).unwrap(), "old");
        swap(&program, b"new").unwrap();
        forget_old(&program);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_changelog_begins_with_this_version() {
        let first = CHANGELOG.lines().find_map(|l| l.strip_prefix("## "));
        assert_eq!(first, Some(VERSION));
    }
}
