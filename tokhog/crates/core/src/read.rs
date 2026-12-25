//! Reads log files piece by piece, handing over only lines that can matter.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use aho_corasick::{AhoCorasick, MatchKind};
use memchr::{memchr, memrchr};

const CHUNK: usize = 1 << 20;
const MARK: usize = 1024;
/// No line with usage is nearly this long. Without a limit, a damaged file, or a
/// small packed one made for it, could fill the memory.
const LONGEST: usize = 256 << 20;

/// Finds the lines that contain any of a few words. Most lines of a log are
/// long messages without usage, and skipping them unparsed is most of the speed.
pub(crate) struct LineFilter(AhoCorasick);

impl LineFilter {
    pub fn new(words: &[&str]) -> Self {
        let ac = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostFirst)
            .build(words)
            .expect("a handful of short words");
        Self(ac)
    }

    fn each<'a>(&self, block: &'a [u8], on_line: &mut impl FnMut(&'a [u8])) {
        let mut from = 0;
        while let Some(hit) = self.0.find(&block[from..]) {
            let at = from + hit.start();
            let start = memrchr(b'\n', &block[from..at]).map_or(from, |i| from + i + 1);
            let end = memchr(b'\n', &block[at..]).map_or(block.len(), |i| at + i);
            on_line(&block[start..end]);
            from = (end + 1).min(block.len());
        }
    }
}

/// Feeds the matching lines of `src` to `on_line` and returns how many bytes
/// were used up. A last line that is still being written is left for next time.
/// `to_end` says that nothing follows `src`, so its last line may be whole even
/// without a newline. When `src` cannot be read to its end, the bytes are those of
/// the lines handed over until then, so that reading can go on behind them.
pub(crate) fn lines(
    mut src: impl Read,
    filter: &LineFilter,
    to_end: bool,
    mut on_line: impl FnMut(&[u8]),
) -> (u64, io::Result<()>) {
    let mut buf = Vec::with_capacity(CHUNK);
    let mut used = 0u64;
    // Up to the end of the last line that is done with.
    let mut done = 0u64;
    let mut skipping = false;
    loop {
        let before = buf.len();
        let got = match src.by_ref().take(CHUNK as u64).read_to_end(&mut buf) {
            Ok(got) => got,
            Err(e) => return (done, Err(e)),
        };
        if got == 0 {
            break;
        }
        // Only the new part can hold a newline we have not seen.
        if let Some(i) = memrchr(b'\n', &buf[before..]) {
            let end = before + i + 1;
            let start = if std::mem::take(&mut skipping) {
                memchr(b'\n', &buf[..end]).map_or(end, |i| i + 1)
            } else {
                0
            };
            filter.each(&buf[start..end], &mut on_line);
            used += end as u64;
            done = used;
            buf.drain(..end);
        }
        if buf.len() > LONGEST || skipping {
            used += buf.len() as u64;
            buf = Vec::with_capacity(CHUNK);
            skipping = true;
        }
    }
    // The file may simply lack a final newline. Take the rest if it is whole.
    if to_end && !buf.is_empty() && serde_json::from_slice::<serde::de::IgnoredAny>(&buf).is_ok() {
        filter.each(&buf, &mut on_line);
        used += buf.len() as u64;
    }
    (used, Ok(()))
}

/// Unpacks a file of several zstd frames, one after the other. Tools add a
/// frame with every write, and the last one may still be incomplete.
pub(crate) struct Unzstd<R: io::BufRead> {
    decoder: Option<ruzstd::decoding::FrameDecoder>,
    src: R,
    /// Whether something at the end could not be unpacked.
    pub cut: bool,
}

impl<R: io::BufRead> Unzstd<R> {
    pub fn new(src: R) -> Self {
        Self { decoder: None, src, cut: false }
    }
}

impl<R: io::BufRead> Read for Unzstd<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
        loop {
            let Some(d) = &mut self.decoder else {
                if self.src.fill_buf()?.is_empty() {
                    return Ok(0);
                }
                let mut d = FrameDecoder::new();
                if d.init(&mut self.src).is_err() {
                    self.cut = true;
                    return Ok(0);
                }
                self.decoder = Some(d);
                continue;
            };
            while d.can_collect() == 0 && !d.is_finished() {
                if d.decode_blocks(&mut self.src, BlockDecodingStrategy::UptoBlocks(1)).is_err() {
                    // Cut off in the middle: what came before still counts.
                    self.cut = true;
                    return Ok(0);
                }
            }
            let got = d.read(buf)?;
            if got > 0 {
                return Ok(got);
            }
            self.decoder = None;
        }
    }
}

/// A hash of the start of the file and of the bytes just before `offset`.
/// If it still matches after the file grew, the file was only added to.
pub(crate) fn mark(file: &mut File, offset: u64) -> io::Result<u64> {
    let mut head = vec![0; MARK.min(offset as usize)];
    let mut tail = head.clone();
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut head)?;
    file.seek(SeekFrom::Start(offset - tail.len() as u64))?;
    file.read_exact(&mut tail)?;
    Ok(crate::event::hash(&[&head, &tail]))
}

/// Opens a file at an offset.
pub(crate) fn open_at(path: &Path, offset: u64) -> io::Result<File> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> (Vec<String>, u64) {
        let mut seen = vec![];
        let used = lines(text.as_bytes(), &LineFilter::new(&["usage", "model"]), true, |l| {
            seen.push(String::from_utf8(l.to_vec()).unwrap())
        });
        used.1.unwrap();
        (seen, used.0)
    }

    #[test]
    fn hands_over_each_matching_line_once() {
        let (seen, used) = run("a\nusage model usage\n\nb\nmodel\n");
        assert_eq!(seen, ["usage model usage", "model"]);
        assert_eq!(used, 29);
    }

    #[test]
    fn leaves_a_half_written_last_line() {
        let (seen, used) = run("{\"usage\":1}\n{\"usage\":");
        assert_eq!(seen, ["{\"usage\":1}"]);
        assert_eq!(used, 12);
    }

    #[test]
    fn takes_a_whole_last_line_without_newline() {
        let (seen, _) = run("{\"usage\":1}\n{\"usage\":2}");
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn copes_with_lines_longer_than_a_chunk() {
        let long = format!("{{\"usage\":\"{}\"}}\nmodel\n", "x".repeat(3 * CHUNK));
        let (seen, used) = run(&long);
        assert_eq!(seen.len(), 2);
        assert_eq!(used, long.len() as u64);
    }

    #[test]
    fn a_line_without_end_is_passed_over() {
        struct Long(u64);
        impl Read for Long {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = buf.len().min(self.0 as usize);
                buf[..n].fill(b'x');
                self.0 -= n as u64;
                Ok(n)
            }
        }
        let long = LONGEST as u64 + 5 * CHUNK as u64;
        let src = b"model 1\nusage".chain(Long(long)).chain(&b"usage\nmodel 2\n"[..]);
        let mut seen = vec![];
        let used = lines(src, &LineFilter::new(&["usage", "model"]), true, |l| {
            seen.push(String::from_utf8(l.to_vec()).unwrap());
        });
        assert_eq!(seen, ["model 1", "model 2"]);
        assert_eq!(used.0, long + 8 + 5 + 6 + 8);
    }

    #[test]
    fn after_an_error_it_can_go_on_behind_the_last_line() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("bad block"))
            }
        }
        let text = format!("usage 1\n{}\nusage 2\nusage 3\n", "x".repeat(CHUNK));
        let filter = LineFilter::new(&["usage"]);
        for cut in [0, 5, 9, CHUNK + 12, CHUNK + 20, text.len()] {
            let mut seen = vec![];
            let mut take = |l: &[u8]| seen.push(String::from_utf8(l.to_vec()).unwrap());
            let (used, result) = lines(text[..cut].as_bytes().chain(Broken), &filter, true, &mut take);
            assert!(result.is_err());
            lines(&text.as_bytes()[used as usize..], &filter, true, &mut take).1.unwrap();
            assert_eq!(seen, ["usage 1", "usage 2", "usage 3"], "{cut}");
        }
    }
}
