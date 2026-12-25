//! Which project a folder belongs to.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Folders where tools put copies of a project for one task. The name of the
/// project is not part of Claude Code's.
const COPIES: [&str; 2] = ["/.claude/worktrees/", "/.opencode/worktrees/"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Project {
    /// The last part of `folder`; empty when the log does not name a folder.
    pub name: String,
    /// The folder with the project's `.git`, or else the one worked in.
    pub folder: String,
}

/// Remembers the answers, because each needs a look at the disk.
#[derive(Debug, Default)]
pub(crate) struct Projects {
    known: HashMap<String, Project>,
    home: PathBuf,
}

impl Projects {
    pub fn new(home: PathBuf) -> Self {
        Self { known: HashMap::new(), home }
    }

    pub fn find(&mut self, folder: &str) -> &Project {
        if !self.known.contains_key(folder) {
            let project = self.look(folder);
            self.known.insert(folder.to_owned(), project);
        }
        &self.known[folder]
    }

    fn look(&self, folder: &str) -> Project {
        let folder = tidy(folder);
        let root = COPIES
            .iter()
            .find_map(|c| folder.find(c))
            .map(|at| folder[..at].to_owned())
            .or_else(|| self.repository(Path::new(&folder)))
            .unwrap_or(folder);
        let name = root.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        Project { name: if name.is_empty() { root.clone() } else { name.to_owned() }, folder: root }
    }

    fn repository(&self, folder: &Path) -> Option<String> {
        // Asking another computer that is switched off can take half a minute.
        // Windows takes both slashes, in any mix, for the start of such a name, and
        // sends the person's sign-in along when it asks.
        if folder.to_str()?.starts_with(['/', '\\']) && folder.to_str()?[1..].starts_with(['/', '\\']) {
            return None;
        }
        // A home folder kept in git is not the project of all in it.
        let found = folder.ancestors().take_while(|p| *p != self.home).find(|p| p.join(".git").exists())?;
        let git = found.join(".git");
        let root = if git.is_file() { main_copy(&git).unwrap_or_else(|| found.to_owned()) } else { found.to_owned() };
        Some(tidy(root.to_str()?))
    }
}

/// In a second working copy, `.git` is a file that points into the first:
/// `gitdir: /project/.git/worktrees/name`.
fn main_copy(git: &Path) -> Option<PathBuf> {
    // Normally one line, but the path comes from a log.
    let mut text = String::new();
    fs::File::open(git).ok()?.take(4096).read_to_string(&mut text).ok()?;
    let inside = Path::new(text.trim().strip_prefix("gitdir:")?.trim());
    let at = inside.ancestors().find(|p| p.file_name().is_some_and(|n| n == ".git"))?;
    let is_copy = inside.strip_prefix(at).ok()?.components().next() == Some(Component::Normal("worktrees".as_ref()));
    (is_copy && inside.is_absolute()).then(|| at.parent().map(Path::to_owned))?
}

/// The same folder is written in several ways on Windows.
fn tidy(folder: &str) -> String {
    let bytes = folder.as_bytes();
    let windows = folder.starts_with('\\') || (bytes.len() > 1 && bytes[1] == b':');
    let mut path = if windows {
        folder.trim_start_matches(r"\\?\").replace('\\', "/")
    } else {
        folder.to_owned()
    };
    while path.len() > 3 && path.ends_with('/') {
        path.pop();
    }
    if windows && path.as_bytes().get(1) == Some(&b':') {
        path[..1].make_ascii_uppercase();
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_project_of_folders_and_copies() {
        let home = tempfile::tempdir().unwrap();
        let at = |p: &str| home.path().join(p);
        fs::create_dir_all(at("work/app/.git/worktrees/fix")).unwrap();
        fs::create_dir_all(at("work/app/src/ui")).unwrap();
        fs::create_dir_all(at("copies/fix")).unwrap();
        fs::create_dir(at(".git")).unwrap();
        fs::create_dir(at("notes")).unwrap();
        fs::write(at("copies/fix/.git"), format!("gitdir: {}\n", at("work/app/.git/worktrees/fix").display())).unwrap();
        let mut projects = Projects::new(home.path().to_owned());
        let mut name = |p: &str| projects.find(&at(p).to_string_lossy()).name.clone();
        assert_eq!(name("work/app/src/ui"), "app");
        assert_eq!(name("copies/fix"), "app");
        assert_eq!(name("work/gone/.claude/worktrees/x-1/src"), "gone");
        assert_eq!(name("notes"), "notes");
    }

    #[test]
    fn joins_the_spellings_of_a_windows_folder() {
        for folder in [r"c:\Code\App\", r"\\?\C:\Code\App", "C:/Code/App"] {
            assert_eq!(tidy(folder), "C:/Code/App");
        }
        assert_eq!(tidy(r"C:\"), "C:/");
        assert_eq!(tidy(r"/odd\name"), r"/odd\name");
    }
}
