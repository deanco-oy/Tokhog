//! `tokhog update` and `tokhog changelog`.

use std::path::Path;
use std::process::Command;

use tokhog_update::{CHANGELOG, Program, Release, VERSION};

const NOT_HERE: &str =
    "This build does not know where releases are, so it cannot update itself. Official releases can.";

/// Looks online for a newer version, and installs it unless `only_look`.
pub fn update(only_look: bool) -> Result<String, String> {
    if !tokhog_update::possible() {
        return Err(NOT_HERE.to_owned());
    }
    let Some(release) = tokhog_update::look().map_err(|e| e.to_string())? else {
        return Ok(format!("Tokhog {VERSION} is the latest version."));
    };
    // Someone else wrote the notes, as far as this program can tell.
    let notes: String = release.notes.chars().filter(|&c| c == '\n' || !c.is_control()).collect();
    println!("Tokhog {} is out, and you have {VERSION}.\n\n{}\n", release.version, notes.trim());
    if only_look {
        return Ok("`tokhog update` installs it.".to_owned());
    }
    if !release.has(Program::Command) {
        return Ok(format!("It cannot be installed from here on this computer. See {}", release.page));
    }
    // A link to the program must stay a link.
    let program = std::env::current_exe().and_then(|p| p.canonicalize());
    install(&release, &program.map_err(|e| format!("could not find this program: {e}"))?)?;
    Ok(format!("Tokhog {} is installed.", release.version))
}

fn install(release: &Release, program: &Path) -> Result<(), String> {
    println!("Downloading ...");
    let bytes = tokhog_update::download(release, Program::Command).map_err(|e| e.to_string())?;
    let swapped = tokhog_update::swap(program, &bytes).map_err(|e| e.to_string())?;
    if says_version(swapped.program(), &release.version) {
        tokhog_update::forget_old(program);
        return Ok(());
    }
    Err(match swapped.back() {
        Ok(()) => format!("the new version does not start here, so {VERSION} stays"),
        Err(e) => format!("the new version does not start, and the old one could not be put back: {e}"),
    })
}

fn says_version(program: &Path, version: &str) -> bool {
    let answer = Command::new(program).arg("--version").output();
    answer.is_ok_and(|a| {
        a.status.success() && String::from_utf8_lossy(&a.stdout).split_whitespace().any(|word| word == version)
    })
}

/// Windows cannot delete the old version while it still runs.
pub fn clean_up() {
    if let Ok(program) = std::env::current_exe().and_then(|p| p.canonicalize()) {
        tokhog_update::forget_old(&program);
    }
}

pub fn changelog() -> &'static str {
    CHANGELOG.trim_start_matches("# Changelog").trim()
}
