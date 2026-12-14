//! What a session changed on disk.
//!
//! Before `edit` or `write` touches a file, its content is saved in the session's snapshot
//! store (one copy per content, named by its sha256) and a [`FileChange`] is recorded. A revert
//! by the user is recorded the same way, with `revert` set and the content it replaced saved,
//! so a rewind past it undoes it like any other change. Everything here is derived from that
//! list: the files changed now, their line counts and diffs, and what a rewind would restore.

use crate::tools::{FileChange, display, hex};
use low_types::FileChangeSummary;
use sha2::{Digest, Sha256};
use similar::{DiffTag, TextDiff};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Diffs of large, very different files give up after this and approximate.
const DIFF_TIMEOUT: Duration = Duration::from_secs(1);

/// A file the session changed and has not reverted since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub path: PathBuf,
    /// sha256 of its content before the session first changed it (`None`: it did not exist).
    pub base: Option<String>,
    /// The mode it had then, when known ([`FileChange::mode`]).
    pub mode: Option<u32>,
    /// Tool changes since then.
    pub edits: u32,
}

/// Files changed and not reverted, in the order the session first changed them. A file
/// changed again after a revert counts from the content it had at that point.
pub fn changed_files(changes: &[FileChange]) -> Vec<Changed> {
    let mut out: Vec<Changed> = Vec::new();
    for c in changes {
        let i = out.iter().position(|f| f.path == c.path);
        match (i, c.revert) {
            (Some(i), true) => {
                out.remove(i);
            }
            (None, true) => {}
            (Some(i), false) => out[i].edits += 1,
            (None, false) => out.push(Changed {
                path: c.path.clone(),
                base: c.pre.clone(),
                mode: c.mode,
                edits: 1,
            }),
        }
    }
    out
}

/// [`changed_files`] with line counts from each file's content before the session changed
/// it to its content now. Paths are shown relative to `cwd` when inside it.
pub fn summaries(changes: &[FileChange], store: &Path, cwd: &Path) -> Vec<FileChangeSummary> {
    changed_files(changes)
        .iter()
        .map(|f| summarize(f, store, cwd))
        .collect()
}

/// The summary for one file, if the session counts it as changed.
pub fn summary(
    changes: &[FileChange],
    path: &Path,
    store: &Path,
    cwd: &Path,
) -> Option<FileChangeSummary> {
    changed_files(changes)
        .iter()
        .find(|f| f.path == path)
        .map(|f| summarize(f, store, cwd))
}

fn summarize(f: &Changed, store: &Path, cwd: &Path) -> FileChangeSummary {
    // A lost saved copy counts as empty, so the row still shows.
    let before = stored(store, f.base.as_deref()).ok().flatten();
    let now = current(&f.path);
    let before = before.or_else(|| f.base.as_ref().map(|_| Vec::new()));
    let mut s = measure(before.as_deref(), now.as_deref());
    s.path = display(&f.path, cwd);
    s.edits = f.edits;
    s
}

/// A summary's measures of the change from `old` to `new` (`None`: no file): whether it
/// was created or deleted, its line counts, its hunks as [`unified_diff`] makes them, and
/// whether it is binary. The path and the edits are left to the caller.
pub fn measure(old: Option<&[u8]>, new: Option<&[u8]>) -> FileChangeSummary {
    let (a, b) = (old.unwrap_or_default(), new.unwrap_or_default());
    let (added, removed) = line_counts(a, b);
    let binary = is_binary(a) || is_binary(b);
    FileChangeSummary {
        created: old.is_none(),
        deleted: old.is_some() && new.is_none(),
        added,
        removed,
        hunks: Some(if binary { 0 } else { hunk_count(a, b) }),
        binary,
        ..FileChangeSummary::default()
    }
}

/// The `@@` hunks of [`unified_diff`] from `old` to `new`.
fn hunk_count(old: &[u8], new: &[u8]) -> u32 {
    if old == new {
        return 0;
    }
    let (a, b) = (String::from_utf8_lossy(old), String::from_utf8_lossy(new));
    let diff = TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(a.as_ref(), b.as_ref());
    u32::try_from(diff.grouped_ops(3).len()).unwrap_or(u32::MAX)
}

/// A file a rewind changes, with what it puts back (`None`: the file did not exist then, so
/// the rewind deletes it) and what is there now.
#[derive(Debug)]
pub struct Restore {
    pub path: PathBuf,
    pub then: Option<Vec<u8>>,
    /// The mode it had then, when known: a file the rewind creates again gets it back.
    pub mode: Option<u32>,
    pub now: Option<Vec<u8>>,
    /// Tool changes being undone.
    pub edits: u32,
}

/// What rewinding every change after the first `keep` does: the files whose content it
/// changes, and the files it cannot put back because their saved copy is unreadable.
///
/// Undoing the later changes newest first leaves each file as it was before its earliest
/// later change, so that is the one content restored per file.
pub fn rewind_plan(
    changes: &[FileChange],
    keep: usize,
    store: &Path,
) -> (Vec<Restore>, Vec<(PathBuf, io::Error)>) {
    let mut since: Vec<Changed> = Vec::new();
    for c in changes.get(keep..).unwrap_or_default() {
        let edits = u32::from(!c.revert);
        match since.iter_mut().find(|f| f.path == c.path) {
            Some(f) => f.edits += edits,
            None => since.push(Changed {
                path: c.path.clone(),
                base: c.pre.clone(),
                mode: c.mode,
                edits,
            }),
        }
    }
    let mut restores = Vec::new();
    let mut failed = Vec::new();
    for f in since {
        match stored(store, f.base.as_deref()) {
            Ok(then) => {
                let now = current(&f.path);
                if then != now {
                    restores.push(Restore {
                        path: f.path,
                        then,
                        mode: f.mode,
                        now,
                        edits: f.edits,
                    });
                }
            }
            Err(e) => failed.push((f.path, e)),
        }
    }
    (restores, failed)
}

/// The files [`rewind_plan`] would change, measured from their content at that point to now.
pub fn rewind_preview(
    changes: &[FileChange],
    keep: usize,
    store: &Path,
    cwd: &Path,
) -> Vec<FileChangeSummary> {
    rewind_plan(changes, keep, store)
        .0
        .iter()
        .map(|r| {
            let mut s = measure(r.then.as_deref(), r.now.as_deref());
            s.path = display(&r.path, cwd);
            s.edits = r.edits;
            s
        })
        .collect()
}

/// What `Event::Diff::rev` calls a file's content: the first 16 hex digits of its sha256,
/// or `absent` when there is no file. `Op::RevertHunks` reverts nothing unless the file is
/// still at the rev its diff was made from.
pub fn rev(content: Option<&[u8]>) -> String {
    match content {
        None => "absent".into(),
        Some(bytes) => hex(&Sha256::digest(bytes))[..16].to_string(),
    }
}

/// Save a file's current content in the store and return its sha256 (`None`: the file does
/// not exist).
pub fn save(store: &Path, path: &Path) -> io::Result<Option<String>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let hash = hex(&Sha256::digest(&bytes));
    let dest = store.join(&hash);
    if !dest.exists() {
        std::fs::create_dir_all(store)?;
        // Write then rename, so a crash never leaves a partial copy under the real name.
        let part = store.join(format!("{hash}.part"));
        std::fs::write(&part, &bytes)?;
        std::fs::rename(&part, &dest)?;
    }
    Ok(Some(hash))
}

/// Content saved under `hash` (`None`: the file did not exist). The content is checked
/// against its hash, so a damaged copy is never written back.
pub fn stored(store: &Path, hash: Option<&str>) -> io::Result<Option<Vec<u8>>> {
    let Some(hash) = hash else {
        return Ok(None);
    };
    let bytes = std::fs::read(store.join(hash))?;
    if hex(&Sha256::digest(&bytes)) != hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "its saved copy is damaged",
        ));
    }
    Ok(Some(bytes))
}

/// A file's content now (`None`: it does not exist or cannot be read).
pub fn current(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// A file's permission bits (Unix), recorded with a change so a file a rewind or a revert
/// creates again gets them back. `None` on Windows and when the file does not exist.
pub fn mode_of(path: &Path) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .ok()
            .map(|m| m.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// How often, and how long apart, [`put_back`] tries again a file another program has open
/// without sharing (Windows): about a second in all.
const IN_USE_TRIES: u32 = 10;
const IN_USE_WAIT: Duration = Duration::from_millis(100);

/// Put content back into a file (`None`: delete it).
///
/// - Writing in place keeps the file's permissions, unlike copying the saved file over it.
///   A file that is not there is created, in its folder created again if need be, with
///   `mode` when one is known (an executable script stays executable).
/// - A symbolic link at `path` is never followed or removed: the content would land in
///   whatever the link points at. It is an error, and the file is left as it is.
/// - A file another program holds open (a sharing violation on Windows) is tried again for
///   about a second, then reported as in use.
pub fn put_back(path: &Path, content: Option<&[u8]>, mode: Option<u32>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match put_back_once(path, content, mode) {
            Err(e) if in_use(&e) && tries < IN_USE_TRIES => {
                tries += 1;
                std::thread::sleep(IN_USE_WAIT);
            }
            Err(e) if in_use(&e) => {
                return Err(io::Error::new(e.kind(), "in use by another program"));
            }
            done => return done,
        }
    }
}

fn put_back_once(path: &Path, content: Option<&[u8]>, mode: Option<u32>) -> io::Result<()> {
    let exists = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(io::Error::other(
                "it is a symbolic link now, and a restore does not write through links",
            ));
        }
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    match content {
        Some(bytes) => {
            if !exists && let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, bytes)?;
            if !exists {
                set_mode(path, mode)?;
            }
            Ok(())
        }
        None if !exists => Ok(()),
        None => match std::fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    }
}

fn set_mode(path: &Path, mode: Option<u32>) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// Another program has the file open without sharing it (Windows' sharing and lock
/// violations); never on other systems.
fn in_use(e: &io::Error) -> bool {
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION.
        matches!(e.raw_os_error(), Some(32 | 33))
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        false
    }
}

/// Lines added and removed going from `old` to `new`.
pub fn line_counts(old: &[u8], new: &[u8]) -> (u32, u32) {
    let (old, new) = (String::from_utf8_lossy(old), String::from_utf8_lossy(new));
    let diff = TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(old.as_ref(), new.as_ref());
    let (mut added, mut removed) = (0usize, 0usize);
    for op in diff.ops() {
        let (tag, o, n) = op.as_tag_tuple();
        match tag {
            DiffTag::Insert => added += n.len(),
            DiffTag::Delete => removed += o.len(),
            DiffTag::Replace => {
                added += n.len();
                removed += o.len();
            }
            DiffTag::Equal => {}
        }
    }
    let clamp = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    (clamp(added), clamp(removed))
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|&b| b == 0)
}

/// A unified diff from `old` to `new` with three lines of context and `a/`, `b/` headers like
/// git (`/dev/null` for a side where the file does not exist). Empty when nothing changed.
pub fn unified_diff(name: &str, old: Option<&[u8]>, new: Option<&[u8]>) -> String {
    let old_name = match old {
        Some(_) => format!("a/{name}"),
        None => "/dev/null".to_string(),
    };
    let new_name = match new {
        Some(_) => format!("b/{name}"),
        None => "/dev/null".to_string(),
    };
    let (a, b) = (old.unwrap_or_default(), new.unwrap_or_default());
    if a == b {
        return String::new();
    }
    if is_binary(a) || is_binary(b) {
        return format!("Binary files {old_name} and {new_name} differ\n");
    }
    let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
    TextDiff::configure()
        .timeout(DIFF_TIMEOUT)
        .diff_lines(a.as_ref(), b.as_ref())
        .unified_diff()
        .context_radius(3)
        .header(&old_name, &new_name)
        .to_string()
}

/// What reverting some hunks of a diff leaves: the file's content, and the lines it put
/// back, by their numbers in the file before the revert (where it added lines), else in
/// the file after it (where it had only removed some). 1-based, both ends included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HunkRevert {
    pub content: Vec<u8>,
    pub lines: Vec<(u32, u32)>,
}

/// Undo the hunks at `hunks` (0-based positions among the `@@` hunks of
/// [`unified_diff`]`(old, new)`) of the change from `old` to `new`, keeping the rest. An
/// error, in words, when the file is binary or not UTF-8, or a hunk is not there.
pub fn revert_hunks(
    old: Option<&[u8]>,
    new: Option<&[u8]>,
    hunks: &[u32],
) -> Result<HunkRevert, String> {
    let (a, b) = (old.unwrap_or_default(), new.unwrap_or_default());
    if is_binary(a) || is_binary(b) {
        return Err("it is a binary file".into());
    }
    let (Ok(a), Ok(b)) = (std::str::from_utf8(a), std::str::from_utf8(b)) else {
        return Err("it is not UTF-8 text".into());
    };
    let diff = TextDiff::configure().timeout(DIFF_TIMEOUT).diff_lines(a, b);
    let groups = diff.grouped_ops(3);
    if let Some(n) = hunks.iter().find(|&&n| n as usize >= groups.len()) {
        return Err(format!("its diff has no hunk {}", n + 1));
    }
    let chosen: Vec<_> = hunks
        .iter()
        .flat_map(|&n| groups[n as usize].iter())
        .filter(|op| op.tag() != DiffTag::Equal)
        .collect();
    let mut out = String::with_capacity(b.len());
    // Where each reverted change landed in the result: (its op, first line, end).
    let mut put: Vec<(&similar::DiffOp, usize, usize)> = Vec::new();
    let mut at = 0usize;
    for op in diff.ops() {
        if op.tag() != DiffTag::Equal && chosen.contains(&op) {
            let start = at;
            for i in op.old_range() {
                out.push_str(diff.old_slice(i).unwrap_or_default());
            }
            at += op.old_range().len();
            put.push((op, start, at));
        } else {
            for i in op.new_range() {
                out.push_str(diff.new_slice(i).unwrap_or_default());
            }
            at += op.new_range().len();
        }
    }
    let line = |i: usize| u32::try_from(i).unwrap_or(u32::MAX);
    let landed = |op: &similar::DiffOp| put.iter().find(|(o, ..)| *o == op).map(|p| (p.1, p.2));
    let mut order: Vec<u32> = hunks.to_vec();
    order.sort_unstable();
    order.dedup();
    let mut lines = Vec::new();
    for n in order {
        let ops: Vec<_> = groups[n as usize]
            .iter()
            .filter(|op| op.tag() != DiffTag::Equal)
            .collect();
        let (Some(first), Some(last)) = (ops.first(), ops.last()) else {
            continue;
        };
        let (from, to) = (first.new_range().start, last.new_range().end);
        if to > from {
            lines.push((line(from + 1), line(to)));
        } else if let (Some((from, _)), Some((_, to))) = (landed(first), landed(last))
            && to > from
        {
            lines.push((line(from + 1), line(to)));
        }
    }
    Ok(HunkRevert {
        content: out.into_bytes(),
        lines,
    })
}

/// "line 43", "lines 60–62", "lines 43 and 60–62".
pub fn lines_words(lines: &[(u32, u32)]) -> String {
    let one = |&(a, b): &(u32, u32)| {
        if a == b {
            a.to_string()
        } else {
            format!("{a}\u{2013}{b}")
        }
    };
    let parts: Vec<String> = lines.iter().map(one).collect();
    let plural = lines.len() > 1 || lines.first().is_some_and(|(a, b)| a != b);
    let list = match parts.as_slice() {
        [] => return "lines".into(),
        [one] => one.clone(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    };
    format!("{} {list}", if plural { "lines" } else { "line" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testutil::tempdir;

    fn change(path: &str, pre: Option<&str>, revert: bool) -> FileChange {
        FileChange {
            link: None,
            unkept: None,
            path: PathBuf::from(path),
            pre: pre.map(str::to_string),
            call_id: "c".into(),
            revert,
            mode: None,
        }
    }

    #[test]
    fn a_rev_names_the_content() {
        assert_eq!(rev(None), "absent");
        assert_eq!(rev(Some(b"")), "e3b0c44298fc1c14");
        assert_eq!(rev(Some(b"a\n")), rev(Some(b"a\n")));
        assert_ne!(rev(Some(b"a\n")), rev(Some(b"b\n")));
    }

    #[test]
    fn reverted_files_drop_out_and_edits_are_counted() {
        let changes = [
            change("/p/a", Some("a0"), false),
            change("/p/n", None, false),
            change("/p/a", Some("a1"), false),
            change("/p/b", Some("b0"), false),
            change("/p/a", Some("a2"), true),
            change("/p/b", Some("b1"), false),
            // Changed again after the revert: counts from that point.
            change("/p/a", Some("a0"), false),
        ];
        let files = changed_files(&changes);
        let rows: Vec<(&str, Option<&str>, u32)> = files
            .iter()
            .map(|f| (f.path.to_str().unwrap(), f.base.as_deref(), f.edits))
            .collect();
        assert_eq!(
            rows,
            vec![
                ("/p/n", None, 1),
                ("/p/b", Some("b0"), 2),
                ("/p/a", Some("a0"), 1)
            ]
        );
    }

    #[test]
    fn unified_diff_matches_the_fixture() {
        let old: String = (1..=12).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l2\n", "L2\n").replace("l11\n", "L11\n");
        let expected = "\
--- a/src/x.txt
+++ b/src/x.txt
@@ -1,5 +1,5 @@
 l1
-l2
+L2
 l3
 l4
 l5
@@ -8,5 +8,5 @@
 l8
 l9
 l10
-l11
+L11
 l12
";
        assert_eq!(
            unified_diff("src/x.txt", Some(old.as_bytes()), Some(new.as_bytes())),
            expected
        );
        assert_eq!(
            unified_diff("n.txt", None, Some(b"hi\n".as_slice())),
            "--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1 @@\n+hi\n"
        );
        assert_eq!(
            unified_diff("n.txt", Some(b"hi".as_slice()), None),
            "--- a/n.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-hi\n\\ No newline at end of file\n"
        );
        assert_eq!(
            unified_diff("same", Some(b"x\n".as_slice()), Some(b"x\n".as_slice())),
            ""
        );
        assert_eq!(
            unified_diff(
                "img.png",
                Some(b"\x89PNG\0\x01".as_slice()),
                Some(b"\x89PNG\0\x02".as_slice())
            ),
            "Binary files a/img.png and b/img.png differ\n"
        );
        assert_eq!(line_counts(old.as_bytes(), new.as_bytes()), (2, 2));
        assert_eq!(line_counts(b"", b"a\nb\n"), (2, 0));
    }

    #[test]
    fn hunks_revert_one_at_a_time_and_name_their_lines() {
        let old: String = (1..=30).map(|i| format!("l{i}\n")).collect();
        // Hunk 0 changes line 2; hunk 1 adds three lines after 12; hunk 2 drops line 27.
        let new = old
            .replace("l2\n", "L2\n")
            .replace("l12\n", "l12\na\nb\nc\n")
            .replace("l27\n", "");
        let (o, n) = (Some(old.as_bytes()), Some(new.as_bytes()));
        let diff = unified_diff("x", o, n);
        assert_eq!(diff.matches("\n@@").count(), 3, "{diff}");

        let one = revert_hunks(o, n, &[1]).unwrap();
        let want = old.replace("l2\n", "L2\n").replace("l27\n", "");
        assert_eq!(String::from_utf8(one.content).unwrap(), want);
        assert_eq!(one.lines, [(13, 15)]);
        assert_eq!(lines_words(&one.lines), "lines 13\u{2013}15");

        // A removal is named where it is put back.
        let gone = revert_hunks(o, n, &[2]).unwrap();
        assert_eq!(gone.lines, [(30, 30)]);
        assert_eq!(lines_words(&gone.lines), "line 30");

        let all = revert_hunks(o, n, &[2, 0, 1]).unwrap();
        assert_eq!(all.content, old.as_bytes());
        assert_eq!(all.lines, [(2, 2), (13, 15), (27, 27)]);
        assert_eq!(lines_words(&all.lines), "lines 2, 13\u{2013}15 and 27");

        // A created file: its one hunk takes it back to empty.
        let made = revert_hunks(None, Some(b"hi\n".as_slice()), &[0]).unwrap();
        assert!(made.content.is_empty());
        assert_eq!(made.lines, [(1, 1)]);

        assert_eq!(
            revert_hunks(o, n, &[3]).unwrap_err(),
            "its diff has no hunk 4"
        );
        assert!(revert_hunks(Some(b"a\0".as_slice()), Some(b"b\0".as_slice()), &[0]).is_err());
        // No newline at the end is kept as it was.
        let tail = revert_hunks(Some(b"a\nb".as_slice()), Some(b"a\nc".as_slice()), &[0]).unwrap();
        assert_eq!(tail.content, b"a\nb");
    }

    #[test]
    fn saved_copies_round_trip_and_damage_is_caught() {
        let d = tempdir("store");
        let store = d.join("snapshots");
        let f = d.join("f.bin");
        let bytes = b"\xef\xbb\xbfline one\r\nline two\0no newline".to_vec();
        std::fs::write(&f, &bytes).unwrap();
        let hash = save(&store, &f).unwrap().unwrap();
        assert_eq!(save(&store, &f).unwrap().as_deref(), Some(hash.as_str()));
        assert_eq!(save(&store, &d.join("missing")).unwrap(), None);
        assert_eq!(stored(&store, Some(&hash)).unwrap(), Some(bytes.clone()));
        assert_eq!(stored(&store, None).unwrap(), None);

        std::fs::write(&f, "changed").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        put_back(&f, Some(bytes.as_slice()), None).unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&f).unwrap().permissions().mode();
            assert_eq!(
                mode & 0o777,
                0o755,
                "a restore keeps the file's permissions"
            );
        }
        put_back(&f, None, None).unwrap();
        assert!(!f.exists());
        put_back(&f, None, None).unwrap();
        put_back(&d.join("gone/deeper/f.txt"), Some(b"back".as_slice()), None).unwrap();
        assert_eq!(std::fs::read(d.join("gone/deeper/f.txt")).unwrap(), b"back");

        std::fs::write(store.join(&hash), "tampered").unwrap();
        let err = stored(&store, Some(&hash)).unwrap_err();
        assert!(err.to_string().contains("damaged"), "{err}");
    }

    /// A file put back where none is gets the mode it had; a link is never written through
    /// or removed.
    #[cfg(unix)]
    #[test]
    fn a_recreated_file_gets_its_mode_and_links_are_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempdir("modes");
        let f = d.join("run.sh");
        std::fs::write(&f, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o750)).unwrap();
        assert_eq!(mode_of(&f), Some(0o750));
        assert_eq!(mode_of(&d.join("missing")), None);
        std::fs::remove_file(&f).unwrap();
        put_back(&f, Some(b"#!/bin/sh\n".as_slice()), Some(0o750)).unwrap();
        assert_eq!(mode_of(&f), Some(0o750));

        let target = d.join("target.txt");
        let link = d.join("link.txt");
        std::fs::write(&target, "target").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let err = put_back(&link, Some(b"over".as_slice()), None).unwrap_err();
        assert!(err.to_string().contains("symbolic link"), "{err}");
        put_back(&link, None, None).unwrap_err();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "target");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    /// `hunks` is the count of `@@` hunks `unified_diff` makes; a file gone now is
    /// `deleted`; a NUL byte makes it `binary`, with no hunks.
    #[test]
    fn summaries_count_hunks_and_say_deleted_and_binary() {
        let old: String = (1..=30).map(|i| format!("line {i}\n")).collect();
        let new = old
            .replace("line 2\n", "line two\n")
            .replace("line 28\n", "line twenty-eight\n");
        let s = measure(Some(old.as_bytes()), Some(new.as_bytes()));
        let diff = unified_diff("a", Some(old.as_bytes()), Some(new.as_bytes()));
        assert_eq!(
            diff.matches("\n@@ ").count() + usize::from(diff.starts_with("@@")),
            2
        );
        assert_eq!((s.hunks, s.added, s.removed), (Some(2), 2, 2));
        assert!(!s.created && !s.deleted && !s.binary);

        let gone = measure(Some(b"a\nb\n"), None);
        assert_eq!((gone.deleted, gone.created, gone.removed), (true, false, 2));
        assert_eq!(gone.hunks, Some(1));
        let made = measure(None, Some(b"a\n"));
        assert_eq!(
            (made.created, made.deleted, made.hunks),
            (true, false, Some(1))
        );

        let bin = measure(Some(b"\x00\x01"), Some(b"\x00\x02"));
        assert_eq!((bin.binary, bin.hunks), (true, Some(0)));
        assert_eq!(measure(Some(b"same"), Some(b"same")).hunks, Some(0));
    }
}
