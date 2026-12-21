//! A background command's output: its log file (`<session>/spill/b1.txt`), the counters
//! frontends show, the tail kept in memory, and where the model's reads have got to.
//!
//! Text arrives with escape sequences already taken out (the pump's `Strip`). Each stream
//! (stdout, stderr) is cut into lines on its own, so a line one stream had not finished is
//! not broken by the other's; a line redrawn with `\r` (a progress bar) is kept as its last
//! state. Only whole lines go to the file; a line longer than [`LONG_LINE`] goes as it is.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The most of a process's output kept in its log file (plan-windows-shell 2.3).
pub const LOG_CAP: u64 = 32 * 1024 * 1024;
/// The tail of a process's output kept in memory, for frontends.
pub const TAIL: usize = 256 * 1024;
/// The most new output one `bash_output` call gives the model: past it, the tail.
pub const READ_CAP: u64 = 32 * 1024;
/// A line not finished after this many bytes is written as it is.
const LONG_LINE: usize = 16 * 1024;

pub(crate) struct Log {
    path: PathBuf,
    file: std::fs::File,
    cap: u64,
    /// Bytes and lines in the file.
    written: u64,
    file_lines: u64,
    /// Output past [`Self::cap`] was printed and not kept.
    capped: bool,
    /// The model was told so.
    cap_told: bool,
    /// What each stream has printed of a line it has not finished.
    partial: [String; 2],
    /// Everything printed (also past the cap): lines and bytes, as the counters show.
    pub lines: u64,
    pub bytes: u64,
    /// The last lines, at most about [`TAIL`] bytes.
    tail: String,
    /// The model's reads: the file's offset and line count where unread output starts.
    read_at: (u64, u64),
}

/// New output for the model ([`Log::take`]).
pub(crate) struct Taken {
    pub text: String,
    /// Lines between the last read and `text`, not shown because there were too many.
    pub skipped: u64,
    /// Output was printed past the cap and not kept (said once).
    pub capped: bool,
}

/// How a log is opened: read and appended to through one handle, which every read goes
/// through, so a file put at its path later is never read. A symbolic link at the path is
/// not followed (Unix): the session's folder may be written by sandboxed commands.
fn options() -> std::fs::OpenOptions {
    let mut o = std::fs::OpenOptions::new();
    o.read(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    o
}

impl Log {
    /// A new, empty log at `path` (its folder is made). What is at the path is removed
    /// first, never written through.
    pub fn create(path: &Path, cap: u64) -> std::io::Result<Log> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let file = options().create_new(true).open(path)?;
        Ok(Log {
            path: path.to_path_buf(),
            file,
            cap,
            written: 0,
            file_lines: 0,
            capped: false,
            cap_told: false,
            partial: [String::new(), String::new()],
            lines: 0,
            bytes: 0,
            tail: String::new(),
            read_at: (0, 0),
        })
    }

    /// The log of a command from an earlier open of the session (it outlived a crash), as
    /// it is: all of it counts as read; `lines` is what its node counted.
    pub fn reopen(path: &Path, cap: u64, lines: u64) -> std::io::Result<Log> {
        let file = options().open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(std::io::Error::other("not a file"));
        }
        let written = meta.len();
        Ok(Log {
            path: path.to_path_buf(),
            file,
            cap,
            written,
            file_lines: lines,
            capped: false,
            cap_told: true,
            partial: [String::new(), String::new()],
            lines,
            bytes: written,
            tail: String::new(),
            read_at: (written, lines),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Text one stream printed. The lines it finished, for `until` patterns.
    pub fn push(&mut self, stream: usize, text: &str) -> Vec<String> {
        let mut done = Vec::new();
        let p = &mut self.partial[stream.min(1)];
        p.push_str(text);
        while let Some(i) = p.find('\n') {
            let line: String = p.drain(..=i).collect();
            done.push(last_state(&line[..i]).to_string());
        }
        if p.len() > LONG_LINE {
            done.push(last_state(&std::mem::take(p)).to_string());
        }
        self.write_lines(&done);
        done
    }

    /// The streams ended: the lines they had not finished. Those lines, for `until`.
    pub fn finish(&mut self) -> Vec<String> {
        let done: Vec<String> = self
            .partial
            .iter_mut()
            .map(std::mem::take)
            .filter(|p| !p.is_empty())
            .map(|p| last_state(&p).to_string())
            .collect();
        self.write_lines(&done);
        done
    }

    /// What a command printed in the foreground before it moved to the background
    /// (already cleaned), shown to the model with the call's result: it counts as read.
    pub fn seed(&mut self, text: &str) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.write_lines(&lines);
        self.read_at = (self.written, self.file_lines);
    }

    fn write_lines(&mut self, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        let mut out = String::new();
        for l in lines {
            let n = l.len() as u64 + 1;
            self.lines += 1;
            self.bytes += n;
            self.tail.push_str(l);
            self.tail.push('\n');
            if self.capped || self.written + out.len() as u64 + n > self.cap {
                self.capped = true;
                continue;
            }
            out.push_str(l);
            out.push('\n');
            self.file_lines += 1;
        }
        if !out.is_empty() {
            match self.file.write_all(out.as_bytes()) {
                Ok(()) => self.written += out.len() as u64,
                Err(e) => {
                    tracing::debug!("a background command's log stopped: {e}");
                    self.capped = true;
                }
            }
        }
        if self.tail.len() > TAIL + TAIL / 4 {
            let mut from = self.tail.len() - TAIL;
            while !self.tail.is_char_boundary(from) {
                from += 1;
            }
            let cut = self.tail[from..].find('\n').map_or(from, |i| from + i + 1);
            self.tail.drain(..cut);
        }
    }

    /// The last lines printed (about [`TAIL`] bytes at most).
    pub fn tail(&self) -> &str {
        &self.tail
    }

    /// Whether lines the model has not read match `re`: the first match.
    pub fn unread_match(&self, re: &regex::Regex) -> Option<String> {
        let text = self.read_range(self.read_at.0, self.written).ok()?;
        text.lines()
            .find_map(|l| re.find(l).map(|m| m.as_str().to_string()))
    }

    /// The output the model has not read, and it is read now. Past [`READ_CAP`], its tail.
    pub fn take(&mut self) -> Taken {
        let (from, from_lines) = self.read_at;
        let end = self.written;
        let mut skipped = 0;
        let text = if end - from <= READ_CAP {
            self.read_range(from, end).unwrap_or_default()
        } else {
            let start = end - READ_CAP;
            let raw = self.read_range(start - 1, end).unwrap_or_default();
            // Whole lines only: the first may have begun before `start`.
            let text = match raw.find('\n') {
                Some(i) => raw[i + 1..].to_string(),
                None => String::new(),
            };
            let shown = text.matches('\n').count() as u64;
            skipped = (self.file_lines - from_lines).saturating_sub(shown);
            text
        };
        self.read_at = (end, self.file_lines);
        let capped = self.capped && !self.cap_told;
        if capped {
            self.cap_told = true;
        }
        Taken {
            text,
            skipped,
            capped,
        }
    }

    /// Everything kept, from the start (a command that ended at once), at most `limit`
    /// bytes from the end.
    pub fn all(&self, limit: u64) -> String {
        self.read_range(self.written.saturating_sub(limit), self.written)
            .unwrap_or_default()
    }

    fn read_range(&self, from: u64, to: u64) -> std::io::Result<String> {
        if to <= from {
            return Ok(String::new());
        }
        // Writes append whatever the position, so reading moves nothing they need.
        let mut f = &self.file;
        f.seek(SeekFrom::Start(from))?;
        let mut buf = Vec::with_capacity((to - from) as usize);
        f.take(to - from).read_to_end(&mut buf)?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }
}

/// A line redrawn with `\r` as it was last drawn.
fn last_state(line: &str) -> &str {
    let line = line.trim_end_matches('\r');
    line.rsplit('\r').next().unwrap_or(line)
}

/// Read part of a background command's log, for a frontend's "Show output"
/// (`session.process_output`): at most `limit` bytes ending at `before` (the end when
/// `None`), cut to whole lines where it can. `(text, start, end, total)`.
pub fn read_log(
    path: &Path,
    before: Option<u64>,
    limit: u64,
) -> std::io::Result<(String, u64, u64, u64)> {
    let mut f = std::fs::File::open(path)?;
    let total = f.metadata()?.len();
    let end = before.unwrap_or(total).min(total);
    let mut start = end.saturating_sub(limit);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity((end - start) as usize);
    (&mut f).take(end - start).read_to_end(&mut buf)?;
    if start > 0
        && let Some(i) = buf.iter().position(|b| *b == b'\n')
        && i + 1 < buf.len()
    {
        buf.drain(..=i);
        start += i as u64 + 1;
    }
    Ok((
        String::from_utf8_lossy(&buf).into_owned(),
        start,
        end,
        total,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(name: &str, cap: u64) -> Log {
        let d = std::env::temp_dir().join(format!(
            "low-proclog-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        Log::create(&d.join("b1.txt"), cap).unwrap()
    }

    #[test]
    fn lines_are_cut_per_stream_and_redraws_keep_their_last_state() {
        let mut l = log("lines", LOG_CAP);
        assert!(l.push(0, "out one\nout ").len() == 1);
        assert_eq!(l.push(1, "err\n"), ["err"]);
        assert_eq!(l.push(0, "two\n 10%\r100%\n"), ["out two", "100%"]);
        assert_eq!(l.push(0, "no end"), Vec::<String>::new());
        assert_eq!(l.finish(), ["no end"]);
        let t = l.take();
        assert_eq!(t.text, "out one\nerr\nout two\n100%\nno end\n");
        assert_eq!((l.lines, t.skipped, t.capped), (5, 0, false));
        assert_eq!(l.take().text, "", "read once");
    }

    /// A sandboxed command can write the session's folder: a link put where a log is, or
    /// will be, is never read or written through.
    #[cfg(unix)]
    #[test]
    fn a_link_at_the_log_s_path_is_never_followed() {
        let d = std::env::temp_dir().join(format!("low-proclog-link-{}", fastrand::u32(..)));
        std::fs::create_dir_all(&d).unwrap();
        let secret = d.join("secret.txt");
        std::fs::write(&secret, "SECRET LINE\n").unwrap();
        let path = d.join("b1.txt");
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        let mut l = Log::create(&path, LOG_CAP).unwrap();
        l.push(0, "mine\n");
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "SECRET LINE\n");
        // Swapped for a link after it was made: reads stay with the log's own file.
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        assert_eq!(l.take().text, "mine\n");
        assert_eq!(l.all(1024), "mine\n");
        assert!(
            Log::reopen(&path, LOG_CAP, 0).is_err(),
            "reopened through a link"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn past_the_cap_nothing_more_is_kept_and_a_long_read_gives_its_tail() {
        let mut l = log("cap", 100);
        for i in 0..30 {
            l.push(0, &format!("line {i}\n"));
        }
        assert_eq!(l.lines, 30);
        let t = l.take();
        assert!(t.capped && t.text.ends_with("line 12\n"), "{}", t.text);
        assert!(!l.take().capped, "said once");
        assert!(l.tail().ends_with("line 29\n"));

        let mut l = log("tail", LOG_CAP);
        let line = "x".repeat(99);
        for _ in 0..1000 {
            l.push(0, &format!("{line}\n"));
        }
        let t = l.take();
        let shown = t.text.lines().count() as u64;
        assert!(t.text.len() as u64 <= READ_CAP);
        assert_eq!(shown + t.skipped, 1000);
    }

    #[test]
    fn a_seed_counts_as_read() {
        let mut l = log("seed", LOG_CAP);
        l.seed("before\nthe move\n");
        l.push(1, "after\n");
        assert_eq!(l.take().text, "after\n");
        assert_eq!(l.all(1024), "before\nthe move\nafter\n");
        let (text, start, end, total) = read_log(l.path(), None, 12).unwrap();
        assert_eq!((text.as_str(), end, total), ("after\n", total, 22));
        assert_eq!(start, 16);
    }
}
