#![allow(dead_code)]
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use jiff::tz::TimeZone;
use tokhog_core::*;

/// A made-up home folder with logs in it.
pub struct Home {
    pub dir: tempfile::TempDir,
}

impl Home {
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    pub fn path(&self, path: &str) -> PathBuf {
        let path = self.dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        path
    }

    pub fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        fs::write(self.path(path), text).unwrap();
    }

    pub fn append(&self, path: &str, text: &str) {
        let mut f = OpenOptions::new().append(true).open(self.path(path)).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    pub fn env(&self) -> Env {
        Env {
            home: self.dir.path().to_owned(),
            vars: Default::default(),
            folders: vec![],
            removed: vec![],
        }
    }

    pub fn scanner(&self, tools: &[Tool], cache: bool) -> Scanner {
        Scanner::new(Options {
            env: self.env(),
            tools: tools.to_vec(),
            cache: cache.then(|| self.dir.path().join("cache.bin")),
            kept: cache.then(|| self.dir.path().join("kept.bin")),
            rebuild: false,
        })
    }

    /// Reads the logs of one tool from nothing.
    pub fn read(&self, tool: Tool) -> Report {
        let mut s = self.scanner(&[tool], false);
        let stats = s.refresh();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
        assert_eq!(stats.bad_lines, 0);
        let fresh = report(&s, GroupBy::Model);

        // The same again through the cache, which must hold all of it.
        for expect_reading in [true, false] {
            let mut s = self.scanner(&[tool], true);
            assert_eq!(s.refresh().files_read > 0, expect_reading, "{tool:?}");
            s.save().unwrap();
            assert_eq!(sums(&report(&s, GroupBy::Model)), sums(&fresh));
        }
        std::fs::remove_file(self.dir.path().join("cache.bin")).unwrap();
        fresh
    }
}

pub fn report(s: &Scanner, by: GroupBy) -> Report {
    let filter = Filter {
        since: None,
        until: None,
        zone: TimeZone::UTC,
    };
    build(s, &Prices::bundled(), by, &filter)
}

/// Requests, input, output, cache read, cache write.
pub fn sums(r: &Report) -> [u64; 5] {
    let t = &r.total.tokens;
    [r.total.requests, t.input, t.output, t.cache_read, t.cache_write]
}

pub fn keys(r: &Report) -> Vec<&str> {
    r.rows.iter().map(|r| r.key.as_str()).collect()
}
