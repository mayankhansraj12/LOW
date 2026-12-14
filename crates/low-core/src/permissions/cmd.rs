//! The cmd dialect (plan-windows-shell 2.1): `&`, `&&`, `||`, `|`, parentheses and `^`;
//! `%VAR%` as the program; `call`, `start`, `cmd /c`, `for … do` and `if … ( … )` looked
//! through; cmd's read-only programs and its risks.
//!
//! Also the Windows programs every shell can start (`reg`, `vssadmin`, `takeown`, …):
//! [`external`] classifies them for cmd, PowerShell and Git Bash alike.

use super::norm;
use super::winpaths::{WinCx, WinEnv, is_null};
use super::{Classification, Dialect, MAX_DEPTH, Segment, TOO_DEEP, UNPARSEABLE};
use base64::Engine as _;
use low_view::words;
use std::ffi::OsString;
use std::path::Path;

// The risks the apps say too are `low_view::words`' (`RISK_*`): one text for both.
pub(super) const ADMIN: &str = "runs as administrator";
pub(super) const CANNOT_TELL: &str = "cannot tell which program runs";
pub(super) const OUT_OF_SIGHT: &str = "starts a program out of LOW's sight";
pub(super) const REGISTRY: &str = words::RISK_REGISTRY;
pub(super) const SETTINGS: &str = words::RISK_WINDOWS_SETTINGS;
pub(super) const TASKS: &str = words::RISK_TASK_OR_SERVICE;
pub(super) const PERMS: &str = "changes file ownership or permissions";
pub(super) const PASSWORDS: &str = words::RISK_SAVED_PASSWORDS;
pub(super) const ENCODED: &str = words::RISK_ENCODED_SCRIPT;
pub(super) const BROAD: &str = "deletes broadly (* or ..)";
pub(super) const REC_OUTSIDE: &str = "recursively deletes outside the workspace";
pub(super) const MIRROR: &str = "deletes broadly (robocopy /MIR or /PURGE)";
pub(super) const DOWNLOAD_TOOL: &str = "downloads with a system tool";
pub(super) const WEB_SCRIPT: &str = "runs a script from the web";
pub(super) const LINK_OUT: &str = "makes a link that points outside the workspace";
pub(super) const WHOLE_DISK: &str =
    "searches the whole disk; search inside the workspace with glob or grep instead";
pub(super) const FORCE_PUSH: &str = "force-pushes git history";
pub(super) const ERASES: &str = "erases a disk's root, your home folder or a Windows folder";
pub(super) const BACKUPS: &str = words::RISK_BACKUPS;
pub(super) const WIPES: &str = "`cipher /w` wipes deleted files for good";
pub(super) const BOOT: &str = words::RISK_BOOT;
pub(super) const SHUTDOWN: &str = words::RISK_SHUTDOWN;
pub(super) const HIVE: &str = "deletes a whole registry hive";
pub(super) const SYSTEM_PERMS: &str = "changes ownership or permissions of system files";

/// "reads a credential store (Chrome's saved passwords)".
pub(super) fn store_risk(what: &str) -> String {
    words::fill(words::RISK_CREDENTIAL_STORE, &[("store", what)])
}

/// Classify a cmd command line.
pub(super) fn classify(
    cmd: &str,
    workspace: &Path,
    cwd: Option<&Path>,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Classification {
    let wenv = WinEnv::new(std::env::home_dir().as_deref(), env);
    let mut cx = WinCx::new(&wenv, workspace, cwd);
    let mut out = Classification {
        read_only: true,
        ..Default::default()
    };
    script(cmd, 0, &mut cx, &mut out);
    super::finish(&mut out);
    out
}

/// Classify a cmd script: a command line, or `cmd /c`'s argument at `depth`.
pub(super) fn script(s: &str, depth: u8, cx: &mut WinCx<'_>, out: &mut Classification) {
    if depth > MAX_DEPTH {
        out.risk(TOO_DEEP);
        return;
    }
    match scan(s) {
        Ok(raws) => {
            for r in raws {
                one(r, depth, cx, out);
            }
        }
        Err(why) => {
            out.risk(why);
            out.read_only = false;
        }
    }
}

// ---- The scanner ----

/// One word of a cmd command.
#[derive(Clone, Debug, Default)]
struct Word {
    /// What the program receives: quotes and escape carets off.
    val: String,
    /// As written, without the escape carets: what an inner `cmd /c` reads.
    arg: String,
    /// It starts with a quote (`start "title"`).
    quoted: bool,
}

/// One simple command as the scanner found it.
#[derive(Debug, Default)]
struct Raw {
    text: String,
    words: Vec<Word>,
    /// Where `>` and `>>` write.
    writes: Vec<String>,
    /// What `<` reads.
    reads: Vec<String>,
    /// `for /f … in ('command')`: commands it runs.
    scripts: Vec<String>,
    /// An `if` condition or a `for … do` header: syntax and data.
    header: bool,
}

struct Scan {
    out: Vec<Raw>,
    cur: Raw,
    word: Option<Word>,
    parens: u32,
}

impl Scan {
    fn word(&mut self) -> &mut Word {
        self.word.get_or_insert_with(Word::default)
    }

    fn head(&self) -> String {
        self.cur
            .words
            .first()
            .map(|w| w.val.to_ascii_lowercase())
            .unwrap_or_default()
    }

    /// Ends the word in progress. `else` and `do` starting a command are only syntax; an
    /// `if` condition or a `for … do` header that is complete is a part of its own.
    fn end_word(&mut self) {
        let Some(w) = self.word.take() else {
            return;
        };
        let lower = w.val.to_ascii_lowercase();
        if self.cur.words.is_empty() && !w.quoted && (lower == "else" || lower == "do") {
            self.cur.text.clear();
            return;
        }
        self.cur.words.push(w);
        let head = self.head();
        let done = (head == "if" && if_header(&self.cur.words) == Some(self.cur.words.len()))
            || (head == "for" && lower == "do" && self.cur.words.len() > 1);
        if done {
            let mut r = std::mem::take(&mut self.cur);
            r.header = true;
            r.text = r.text.trim().to_string();
            self.out.push(r);
        }
    }

    fn end_cmd(&mut self) {
        self.end_word();
        let mut r = std::mem::take(&mut self.cur);
        r.text = r.text.trim().to_string();
        if !r.words.is_empty() || !r.writes.is_empty() || !r.reads.is_empty() {
            self.out.push(r);
        }
    }
}

/// How many words an `if` condition takes (`if [/i] [not] exist x`, `if a==b`,
/// `if %e% neq 0`); `usize::MAX` when it is not one cmd reads.
fn if_header(w: &[Word]) -> Option<usize> {
    let low = |k: usize| w.get(k).map(|x| x.val.to_ascii_lowercase());
    let mut k = 1;
    if low(k).as_deref() == Some("/i") {
        k += 1;
    }
    if low(k).as_deref() == Some("not") {
        k += 1;
    }
    let first = low(k)?;
    match first.as_str() {
        "exist" | "defined" | "errorlevel" | "cmdextversion" => Some(k + 2),
        f if f.contains("==") => Some(if f.ends_with("==") { k + 2 } else { k + 1 }),
        _ => {
            let op = low(k + 1)?;
            if op == "==" || matches!(op.as_str(), "equ" | "neq" | "lss" | "leq" | "gtr" | "geq") {
                Some(k + 3)
            } else if op.starts_with("==") {
                Some(k + 2)
            } else {
                Some(usize::MAX)
            }
        }
    }
}

/// `s` without cmd's escape carets outside quotes.
fn uncaret(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut q = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                q = !q;
                out.push(c);
            }
            '^' if !q => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Split a cmd line into simple commands.
fn scan(line: &str) -> Result<Vec<Raw>, &'static str> {
    let c: Vec<char> = line.chars().collect();
    let mut s = Scan {
        out: Vec::new(),
        cur: Raw::default(),
        word: None,
        parens: 0,
    };
    let mut quote = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if quote {
            match ch {
                '"' => {
                    quote = false;
                    s.word().arg.push('"');
                    s.cur.text.push('"');
                }
                // A quote ends with its line.
                '\n' => {
                    quote = false;
                    s.end_cmd();
                }
                _ => {
                    let w = s.word();
                    w.val.push(ch);
                    w.arg.push(ch);
                    s.cur.text.push(ch);
                }
            }
            i += 1;
            continue;
        }
        match ch {
            '"' => {
                let fresh = s.word.is_none();
                let w = s.word();
                w.quoted |= fresh;
                w.arg.push('"');
                s.cur.text.push('"');
                quote = true;
                i += 1;
            }
            '^' => {
                match c.get(i + 1) {
                    // A caret at the end of a line joins the next one.
                    Some('\n') => {
                        s.cur.text.push(' ');
                        i += 2;
                    }
                    Some('\r') if c.get(i + 2) == Some(&'\n') => {
                        s.cur.text.push(' ');
                        i += 3;
                    }
                    Some(&n) => {
                        let w = s.word();
                        w.val.push(n);
                        w.arg.push(n);
                        s.cur.text.push('^');
                        s.cur.text.push(n);
                        i += 2;
                    }
                    None => i += 1,
                }
            }
            '@' if s.word.is_none() && s.cur.words.is_empty() => i += 1,
            ' ' | '\t' | '\u{b}' | '\u{c}' => {
                s.end_word();
                if !s.cur.words.is_empty() {
                    s.cur.text.push(ch);
                }
                i += 1;
            }
            '\r' => i += 1,
            '\n' => {
                s.end_cmd();
                i += 1;
            }
            '&' | '|' => {
                s.end_cmd();
                i += 1;
                if c.get(i) == Some(&ch) {
                    i += 1;
                }
            }
            '>' | '<' => {
                // `2>`: the word before is the stream.
                if s.word.as_ref().is_some_and(|w| {
                    !w.quoted && w.val.len() == 1 && w.val.chars().all(|d| d.is_ascii_digit())
                }) {
                    s.word = None;
                } else {
                    s.end_word();
                }
                let start = i;
                let write = ch == '>';
                i += 1;
                if write && c.get(i) == Some(&'>') {
                    i += 1;
                }
                let mut dup = false;
                if c.get(i) == Some(&'&') {
                    dup = true;
                    i += 1;
                    while c.get(i).is_some_and(|d| d.is_ascii_digit()) {
                        i += 1;
                    }
                }
                let mut target = String::new();
                if !dup {
                    while c.get(i).is_some_and(|x| *x == ' ' || *x == '\t') {
                        i += 1;
                    }
                    let mut q = false;
                    while let Some(&x) = c.get(i) {
                        if x == '\n' {
                            break;
                        }
                        if x == '"' {
                            q = !q;
                        } else if x == '^' && !q {
                            if let Some(&n) = c.get(i + 1) {
                                target.push(n);
                                i += 1;
                            }
                        } else if !q && (x.is_whitespace() || "&|<>()".contains(x)) {
                            break;
                        } else {
                            target.push(x);
                        }
                        i += 1;
                    }
                }
                s.cur.text.push_str(&c[start..i].iter().collect::<String>());
                s.cur.text.push(' ');
                if !target.is_empty() {
                    if write {
                        s.cur.writes.push(target);
                    } else {
                        s.cur.reads.push(target);
                    }
                }
            }
            '(' if s.word.is_none()
                && s.head() == "for"
                && s.cur
                    .words
                    .last()
                    .is_some_and(|w| w.val.eq_ignore_ascii_case("in")) =>
            {
                // `for … in (set) do`: the set is data, or with `/f` a command to run.
                let mut j = i + 1;
                let mut depth = 1u32;
                let mut q: Option<char> = None;
                while let Some(&x) = c.get(j) {
                    match (q, x) {
                        (Some(o), x) if x == o => q = None,
                        (Some(_), _) => {}
                        (None, '"' | '\'' | '`') => q = Some(x),
                        (None, '(') => depth += 1,
                        (None, ')') => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if j >= c.len() {
                    return Err(UNPARSEABLE);
                }
                let set: String = c[i + 1..j].iter().collect();
                let t = set.trim();
                let f = s.cur.words.iter().any(|w| w.val.eq_ignore_ascii_case("/f"));
                if f && t.len() >= 2 {
                    for q in ['\'', '`'] {
                        if t.starts_with(q) && t.ends_with(q) {
                            s.cur.scripts.push(uncaret(&t[1..t.len() - 1]));
                        }
                    }
                }
                s.cur.text.push_str(&c[i..=j].iter().collect::<String>());
                s.cur.words.push(Word {
                    val: set.clone(),
                    arg: set,
                    quoted: false,
                });
                i = j + 1;
            }
            '(' if s.word.is_none() && s.cur.words.is_empty() => {
                s.end_cmd();
                s.parens += 1;
                i += 1;
            }
            ')' if s.parens > 0 => {
                s.end_cmd();
                s.parens -= 1;
                i += 1;
            }
            _ => {
                let w = s.word();
                w.val.push(ch);
                w.arg.push(ch);
                s.cur.text.push(ch);
                i += 1;
            }
        }
    }
    if s.parens > 0 {
        return Err(UNPARSEABLE);
    }
    s.end_cmd();
    Ok(s.out)
}

// ---- Classifying a part ----

/// A program word's name as cmd finds it, lower case: `C:\x\Git.EXE` is `git`, and
/// `echo.` is `echo`.
pub(super) fn key(word: &str) -> String {
    let k = norm::win_program(word).to_ascii_lowercase();
    if k.len() > 4 && k.starts_with("echo") && k[4..].starts_with(['.', ':', '(', ';', ',', '/']) {
        return "echo".into();
    }
    k
}

/// A program named by a variable: `%X%`, `!X!`, `%%i`.
fn dynamic(word: &str) -> bool {
    word.contains('%') || (word.matches('!').count() >= 2)
}

/// A variable whose value changes which program runs.
fn steering(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_uppercase().as_str(),
        "PATH" | "PATHEXT" | "COMSPEC"
    )
}

/// What [`external`] and the dialects' own tables found about a program.
#[derive(Default)]
pub(super) struct Found {
    pub(super) read_only: bool,
    /// Needs no rule though it is not read-only (`cd` inside the workspace).
    pub(super) neutral: bool,
    /// A shell given a script, which was classified: needs no rule of its own.
    pub(super) shell: bool,
    /// An interpreter given an inline script: its rule is `bash(python *)`.
    pub(super) inline: bool,
}

impl Found {
    fn ro() -> Self {
        Found {
            read_only: true,
            ..Default::default()
        }
    }

    fn neutral(n: bool) -> Self {
        Found {
            neutral: n,
            ..Default::default()
        }
    }
}

fn one(raw: Raw, depth: u8, cx: &mut WinCx<'_>, out: &mut Classification) {
    for s in &raw.scripts {
        script(s, depth + 1, &mut cx.clone(), out);
    }
    let mut seg = Segment {
        text: raw.text.clone(),
        ..Default::default()
    };
    let mut read_only = true;
    for r in &raw.writes {
        if is_null(r) {
            continue;
        }
        read_only = false;
        written(r, cx, out);
    }
    for r in &raw.reads {
        paths(std::slice::from_ref(r), cx, out);
    }
    let vals: Vec<String> = raw.words.iter().map(|w| w.val.clone()).collect();
    if raw.header {
        paths(&vals[1..], cx, out);
        seg.norm = vals.join(" ");
        seg.neutral = true;
        out.segments.push(seg);
        return;
    }
    if vals.is_empty() {
        seg.read_only = read_only;
        out.segments.push(seg);
        return;
    }
    if vals[0].eq_ignore_ascii_case("if") {
        // A condition cmd would not read.
        out.risk(UNPARSEABLE);
    }
    // Wrappers: what they start is the command.
    let mut k = 0;
    let mut forms = Vec::new();
    while let Some(head) = vals.get(k) {
        let j = k;
        match key(head).as_str() {
            "call" if vals.get(k + 1).is_some_and(|a| a.starts_with(':')) => {
                // A label in the same script.
                seg.norm = vals.join(" ");
                seg.neutral = forms.is_empty();
                out.segments.push(seg);
                return;
            }
            "call" => k += 1,
            "start" => {
                out.risk(OUT_OF_SIGHT);
                k += 1;
                if raw.words.get(k).is_some_and(|w| w.quoted) {
                    // The window's title.
                    k += 1;
                }
                while let Some(a) = vals.get(k) {
                    if !a.starts_with('/') {
                        break;
                    }
                    let l = a.to_ascii_lowercase();
                    k += if matches!(l.as_str(), "/d" | "/node" | "/affinity") {
                        2
                    } else {
                        1
                    };
                }
            }
            "sudo" | "gsudo" => {
                out.risk(ADMIN);
                k += 1;
                while let Some(a) = vals.get(k) {
                    if a == "--" {
                        k += 1;
                        break;
                    }
                    if !a.starts_with('-') {
                        break;
                    }
                    let l = a.to_ascii_lowercase();
                    k += if matches!(
                        l.as_str(),
                        "-d" | "--chdir" | "-u" | "--user" | "-i" | "--integrity"
                    ) {
                        2
                    } else {
                        1
                    };
                }
            }
            _ => break,
        }
        // Each wrapper's own line, read as its own command.
        forms.push(norm::win_join(norm::win_program(&vals[j]), &vals[j + 1..]));
    }
    let wrapped = !forms.is_empty();
    seg.wrapped = forms;
    let core = &vals[k.min(vals.len())..];
    let Some(prog) = core.first() else {
        seg.norm = vals.join(" ");
        seg.rule = super::rule_for_in(&seg.text, false, true);
        out.segments.push(seg);
        return;
    };
    seg.norm = norm::win_join(norm::win_program(prog), &core[1..]);
    if dynamic(prog) {
        out.risk(CANNOT_TELL);
        out.segments.push(seg);
        return;
    }
    let key = key(prog);
    let args = &core[1..];
    let tail: Vec<String> = raw.words[k + 1..].iter().map(|w| w.arg.clone()).collect();
    let found = match builtin(&key, args, cx, out) {
        Some(f) => f,
        None => external(&key, args, Some(&tail), depth, cx, out),
    };
    if !found.shell {
        paths(
            &args
                .iter()
                .filter(|a| !a.starts_with('/'))
                .cloned()
                .collect::<Vec<_>>(),
            cx,
            out,
        );
    }
    seg.read_only = read_only && found.read_only;
    seg.neutral = (found.neutral || found.shell) && !wrapped && raw.writes.is_empty();
    if !seg.free() {
        seg.rule = super::rule_for_in(&seg.text, found.inline, true)
            .or_else(|| super::rule_for_in(&seg.norm, found.inline, true));
    }
    out.segments.push(seg);
}

/// A redirection's target: flagged when it is a credential store or outside.
pub(super) fn written(r: &str, cx: &WinCx<'_>, out: &mut Classification) {
    if let Some(what) = cx.store(r) {
        out.risk(store_risk(what));
    } else if cx.outside(r) {
        out.risk(format!("writes outside the workspace ({r})"));
    }
}

/// The path arguments of a part: a credential store, or a path outside the workspace
/// (once per command line).
pub(super) fn paths(args: &[String], cx: &WinCx<'_>, out: &mut Classification) {
    for a in args {
        if let Some(what) = cx.store(a) {
            out.risk(store_risk(what));
        }
    }
    if out
        .risks
        .iter()
        .any(|r| r.contains("outside the workspace") || r.starts_with("searches the whole disk"))
    {
        return;
    }
    if let Some(a) = args.iter().find(|a| looks_like_path(a) && cx.outside(a)) {
        out.risk(format!("touches paths outside the workspace ({a})"));
    }
}

/// Worth reading as a path: it names a folder (`\`, `/`, a drive, a variable, `~`, `..`).
fn looks_like_path(a: &str) -> bool {
    !a.starts_with('-')
        && (a.contains(['\\', '/', ':', '%', '$']) || a.starts_with('~') || a.starts_with(".."))
}

/// The switches of a Windows program, lower case without the `/` or `-`: `/s/q` is `s`
/// and `q`, `/grant:r` is `grant:r`.
fn switches(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        if let Some(rest) = a.strip_prefix('/') {
            out.extend(
                rest.split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_ascii_lowercase),
            );
        } else if let Some(rest) = a.strip_prefix('-')
            && !rest.starts_with('-')
        {
            out.push(rest.to_ascii_lowercase());
        }
    }
    out
}

fn has(sw: &[String], name: &str) -> bool {
    sw.iter()
        .any(|s| s == name || s.split(':').next() == Some(name))
}

/// A delete's targets: everything in a critical folder cannot be undone; `*` and `..`
/// are broad; a recursive one outside the workspace is flagged.
pub(super) fn delete(
    targets: &[String],
    recursive: bool,
    cx: &WinCx<'_>,
    out: &mut Classification,
) {
    let broad = |t: &str| {
        matches!(
            t,
            "*" | "*.*"
                | "."
                | ".."
                | ".\\"
                | "..\\"
                | "./"
                | "../"
                | ".\\*"
                | "..\\*"
                | "./*"
                | "../*"
        )
    };
    if targets.iter().any(|t| cx.erases(t)) {
        out.irreversible(ERASES);
    } else if targets.iter().any(|t| broad(t)) {
        out.risk(BROAD);
    } else if recursive && targets.iter().any(|t| cx.outside(t)) {
        out.risk(REC_OUTSIDE);
    }
}

/// cmd's own commands. `None`: not one of them.
fn builtin(
    key: &str,
    args: &[String],
    cx: &mut WinCx<'_>,
    out: &mut Classification,
) -> Option<Found> {
    let sw = switches(args);
    let plain: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with('/'))
        .flat_map(|a| a.split([',', ';']).map(str::to_string).collect::<Vec<_>>())
        .filter(|a| !a.is_empty())
        .collect();
    Some(match key {
        "cd" | "chdir" => {
            let rest: Vec<&str> = args
                .iter()
                .map(String::as_str)
                .filter(|a| !a.eq_ignore_ascii_case("/d"))
                .collect();
            if rest.is_empty() || rest == ["/?"] {
                Found::ro()
            } else {
                Found::neutral(cx.cd(Some(&rest.join(" "))))
            }
        }
        "pushd" => match args.first() {
            None => Found::ro(),
            Some(_) => Found::neutral(cx.push(Some(&args.join(" ")))),
        },
        "popd" => Found::neutral(cx.pop()),
        "set" => {
            let s = args.join(" ");
            let l = s.to_ascii_lowercase();
            let body = l
                .strip_prefix("/a")
                .or_else(|| l.strip_prefix("/p"))
                .unwrap_or(&l)
                .trim();
            match body.split_once('=') {
                _ if args.is_empty() => Found::ro(),
                None => Found::ro(),
                Some((name, _)) => Found::neutral(!steering(name.trim_matches(['"', ' ']))),
            }
        }
        "path" => {
            if args.is_empty() {
                Found::ro()
            } else {
                Found::default()
            }
        }
        "setlocal" | "endlocal" | "rem" | "title" | "cls" | "goto" | "exit" | "shift" | "pause"
        | "chcp" | "color" | "verify" | "break" => Found::neutral(true),
        "echo" | "ver" | "vol" | "type" => Found::ro(),
        "dir" => {
            if has(&sw, "s") && plain.iter().any(|a| cx.whole_disk(a)) {
                out.risk(WHOLE_DISK);
            }
            Found::ro()
        }
        "del" | "erase" => {
            delete(&plain, has(&sw, "s"), cx, out);
            Found::default()
        }
        "rd" | "rmdir" => {
            delete(&plain, has(&sw, "s"), cx, out);
            Found::default()
        }
        "mklink" => {
            if plain
                .last()
                .is_some_and(|t| cx.outside(t) || cx.path(t).is_none())
            {
                out.risk(LINK_OUT);
            }
            Found::default()
        }
        "assoc" | "ftype" => {
            if args.iter().any(|a| a.contains('=')) {
                out.risk(SETTINGS);
                Found::default()
            } else {
                Found::ro()
            }
        }
        "date" | "time" => {
            if args.iter().all(|a| a.eq_ignore_ascii_case("/t")) && !args.is_empty() {
                Found::ro()
            } else {
                out.risk(SETTINGS);
                Found::default()
            }
        }
        "md" | "mkdir" | "copy" | "move" | "ren" | "rename" => Found::default(),
        _ => return None,
    })
}

/// What a cmd or PowerShell started with these arguments runs.
pub(super) enum Inner {
    Script(Dialect, String),
    /// `-EncodedCommand` that did not decode.
    Undecodable,
    /// No script on its line (`pwsh -File x.ps1`, an interactive shell).
    None,
}

/// The script `cmd /c …`, `powershell -Command …`, `pwsh -c …` or `-EncodedCommand …`
/// runs. `tail` is cmd's own reading of the arguments (quotes kept), for `cmd /c`.
pub(super) fn inner(key: &str, args: &[String], tail: Option<&[String]>) -> Inner {
    match key {
        "cmd" => {
            let words = tail.unwrap_or(args);
            for (j, a) in words.iter().enumerate() {
                let l = a.to_ascii_lowercase();
                let rest = ["//c", "//k", "/c", "/k"]
                    .iter()
                    .find_map(|p| l.strip_prefix(p).map(|r| &a[a.len() - r.len()..]));
                let Some(rest) = rest else {
                    if a.starts_with('/') {
                        continue;
                    }
                    return Inner::None;
                };
                let mut s = rest.to_string();
                for w in &words[j + 1..] {
                    if !s.is_empty() {
                        s.push(' ');
                    }
                    s.push_str(w);
                }
                let t = s.trim();
                let t = if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
                    &t[1..t.len() - 1]
                } else {
                    t
                };
                return Inner::Script(Dialect::Cmd, t.to_string());
            }
            Inner::None
        }
        "powershell" | "pwsh" => {
            const VALUED: &[&str] = &[
                "executionpolicy",
                "windowstyle",
                "inputformat",
                "outputformat",
                "workingdirectory",
                "configurationname",
                "configurationfile",
                "version",
                "psconsolefile",
                "custompipename",
                "settingsfile",
                "encodedarguments",
            ];
            let mut j = 0;
            while let Some(a) = args.get(j) {
                let l = a.to_ascii_lowercase();
                let Some(name) = l.strip_prefix('-').or_else(|| l.strip_prefix('/')) else {
                    // A bare word: Windows PowerShell's `-Command`, PowerShell 7's `-File`.
                    return if key == "powershell" {
                        Inner::Script(Dialect::PowerShell, args[j..].join(" "))
                    } else {
                        Inner::None
                    };
                };
                let name = name.trim_start_matches('-');
                if name.is_empty() {
                    return Inner::None;
                }
                if (name.starts_with('c') && "command".starts_with(name)) || name == "co" {
                    let s = args[j + 1..].join(" ");
                    return if s.trim().is_empty() || s.trim() == "-" {
                        Inner::None
                    } else {
                        Inner::Script(Dialect::PowerShell, s)
                    };
                }
                if name == "ec" || (name.starts_with('e') && "encodedcommand".starts_with(name)) {
                    return match args.get(j + 1).and_then(|b| decode(b)) {
                        Some(s) => Inner::Script(Dialect::PowerShell, s),
                        None => Inner::Undecodable,
                    };
                }
                if name.starts_with('f') && "file".starts_with(name) {
                    return Inner::None;
                }
                let valued = matches!(
                    name,
                    "ep" | "ex" | "w" | "if" | "of" | "o" | "wd" | "ea" | "v"
                ) || VALUED
                    .iter()
                    .any(|v| v.starts_with(name) && name.len() >= 2);
                j += if valued { 2 } else { 1 };
            }
            Inner::None
        }
        _ => Inner::None,
    }
}

/// `-EncodedCommand`'s argument: base64 of UTF-16LE text.
fn decode(b64: &str) -> Option<String> {
    let t = b64.trim().trim_matches(['"', '\'']);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(t)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(t))
        .ok()?;
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes(*p))
        .collect();
    String::from_utf16(&units).ok()
}

/// Classify what a cmd or PowerShell started with these arguments runs; `true` when it
/// was a script (or an encoded one).
pub(super) fn shell(
    key: &str,
    args: &[String],
    tail: Option<&[String]>,
    depth: u8,
    cx: &WinCx<'_>,
    out: &mut Classification,
) -> bool {
    match inner(key, args, tail) {
        Inner::Script(Dialect::PowerShell, s) => {
            super::pwsh::script(&s, depth + 1, &mut cx.clone(), out);
            true
        }
        Inner::Script(_, s) => {
            script(&s, depth + 1, &mut cx.clone(), out);
            true
        }
        Inner::Undecodable => {
            out.risk(ENCODED);
            true
        }
        Inner::None => false,
    }
}

/// `git`: its read-only commands, and `push --force`.
pub(super) fn git(args: &[String], out: &mut Classification) -> bool {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    if a.first() == Some(&"push") && a.iter().any(|w| *w == "--force" || *w == "-f") {
        out.risk(FORCE_PUSH);
    }
    a.first().is_some_and(|s| super::GIT_READ_ONLY.contains(s))
        || (a.first() == Some(&"branch")
            && !a
                .iter()
                .any(|w| w.starts_with("-d") || w.starts_with("-D") || *w == "-m"))
        || (a.first() == Some(&"remote") && a.get(1).is_none_or(|w| *w == "-v"))
}

/// Windows programs every shell can start, by name as [`key`] gives it.
pub(super) const TOOLS: &[&str] = &[
    "format",
    "diskpart",
    "cipher",
    "vssadmin",
    "wmic",
    "wbadmin",
    "bcdedit",
    "bootrec",
    "reagentc",
    "logoff",
    "reg",
    "takeown",
    "icacls",
    "robocopy",
    "setx",
    "netsh",
    "wevtutil",
    "schtasks",
    "runas",
    "gsudo",
    "certutil",
    "bitsadmin",
    "mshta",
    "cmdkey",
    "vaultcmd",
    "rundll32",
    "security",
    "secret-tool",
];

/// A registry key as `reg` and the item cmdlets write it, short and lower case:
/// `HKEY_LOCAL_MACHINE\Software\` is `hklm\software`, `HKLM:\SYSTEM` is `hklm\system`.
pub(super) fn reg_key(k: &str) -> String {
    let mut l = k.trim().to_ascii_lowercase().replace('/', "\\");
    if let Some(r) = l.strip_prefix("registry::") {
        l = r.to_string();
    }
    if let Some(r) = l.strip_prefix(r"\\")
        && let Some((_, rest)) = r.split_once('\\')
    {
        l = rest.to_string();
    }
    for (long, short) in [
        ("hkey_local_machine", "hklm"),
        ("hkey_current_user", "hkcu"),
        ("hkey_classes_root", "hkcr"),
        ("hkey_users", "hku"),
        ("hkey_current_config", "hkcc"),
    ] {
        if let Some(r) = l.strip_prefix(long) {
            l = format!("{short}{r}");
        }
    }
    let l = l.replacen(":\\", "\\", 1);
    let l = l.strip_suffix(':').map(str::to_string).unwrap_or(l);
    l.trim_end_matches('\\').to_string()
}

/// Deleting this registry key loses a hive, or Windows' own settings.
pub(super) fn hive(k: &str) -> bool {
    matches!(
        reg_key(k).as_str(),
        "hklm"
            | "hkcu"
            | "hkcr"
            | "hku"
            | "hkcc"
            | r"hklm\system"
            | r"hklm\software"
            | r"hklm\sam"
            | r"hklm\security"
    )
}

/// Windows programs, as every dialect starts them (`key` as [`key`] gives it). Returns
/// what was found; risks go to `out`.
pub(super) fn external(
    key: &str,
    args: &[String],
    tail: Option<&[String]>,
    depth: u8,
    cx: &mut WinCx<'_>,
    out: &mut Classification,
) -> Found {
    let la: Vec<String> = args.iter().map(|a| a.to_ascii_lowercase()).collect();
    let sw = switches(args);
    let first = la.first().map(String::as_str).unwrap_or("");
    let help = !la.is_empty() && la.iter().all(|a| a == "/?" || a == "-?" || a == "/help");
    let plain: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with(['/', '-']))
        .cloned()
        .collect();
    let mut f = Found::default();
    match key {
        "git" => f.read_only = git(args, out),
        "findstr" | "where" | "whoami" | "hostname" | "tree" | "fc" | "more" | "find" | "comp" => {
            let recursive = match key {
                "findstr" => has(&sw, "s"),
                "where" => has(&sw, "r"),
                "tree" => true,
                _ => false,
            };
            let roots: Vec<String> = if key == "where" {
                args.iter()
                    .position(|a| a.eq_ignore_ascii_case("/r"))
                    .and_then(|p| args.get(p + 1))
                    .cloned()
                    .into_iter()
                    .collect()
            } else {
                plain.clone()
            };
            if recursive
                && roots.iter().any(|a| {
                    let base = a.strip_suffix(r"\*").or_else(|| a.strip_suffix("/*"));
                    cx.whole_disk(base.unwrap_or(a))
                })
            {
                out.risk(WHOLE_DISK);
            }
            f.read_only = true;
        }
        "rm" => {
            let recursive = args.iter().any(|w| {
                w.starts_with('-') && !w.starts_with("--") && (w.contains('r') || w.contains('R'))
            }) || la.iter().any(|a| a == "--recursive");
            let targets: Vec<String> = args
                .iter()
                .filter(|a| !a.starts_with('-'))
                .cloned()
                .collect();
            delete(&targets, recursive, cx, out);
        }
        "format" if !help => out.irreversible("`format` erases a disk"),
        "diskpart" if !help => out.irreversible("`diskpart` can erase a disk"),
        "cipher" if has(&sw, "w") => out.irreversible(WIPES),
        "vssadmin" if matches!(first, "delete" | "resize") => out.irreversible(BACKUPS),
        "wmic" => {
            if la.iter().any(|a| a == "shadowcopy") && la.iter().any(|a| a == "delete") {
                out.irreversible(BACKUPS);
            } else if la.iter().any(|a| a == "call") && la.iter().any(|a| a == "create") {
                out.risk(OUT_OF_SIGHT);
            }
        }
        "wbadmin" if first.starts_with("delete") => out.irreversible(BACKUPS),
        "bcdedit" if !(la.is_empty() || help || matches!(first, "/enum" | "/v")) => {
            out.irreversible(BOOT)
        }
        "bootrec" if !help => out.irreversible(BOOT),
        "reagentc" if has(&sw, "disable") => out.irreversible(BOOT),
        "shutdown" if !(la.is_empty() || help || has(&sw, "a")) => out.irreversible(SHUTDOWN),
        "logoff" if !help => out.irreversible(SHUTDOWN),
        "reg" => match first {
            "query" => f.read_only = true,
            "delete" if la.get(1).is_some_and(|k| hive(k)) => out.irreversible(HIVE),
            "add" | "delete" | "import" | "restore" | "load" | "unload" | "copy" => {
                out.risk(REGISTRY)
            }
            "save" | "export"
                if la.get(1).is_some_and(|k| {
                    matches!(
                        reg_key(k).as_str(),
                        r"hklm\sam" | r"hklm\security" | r"hklm\system"
                    )
                }) =>
            {
                out.risk(PASSWORDS)
            }
            _ => {}
        },
        "takeown" => {
            out.risk(PERMS);
            let target = args
                .iter()
                .position(|a| a.eq_ignore_ascii_case("/f"))
                .and_then(|p| args.get(p + 1));
            if has(&sw, "r") && target.is_some_and(|t| cx.system(t)) {
                out.irreversible(SYSTEM_PERMS);
            }
        }
        "icacls" => {
            let changes = [
                "grant",
                "deny",
                "reset",
                "setowner",
                "t",
                "remove",
                "restore",
                "setintegritylevel",
                "inheritance",
            ]
            .iter()
            .any(|s| has(&sw, s));
            if changes {
                out.risk(PERMS);
                if has(&sw, "t") && plain.first().is_some_and(|t| cx.system(t)) {
                    out.irreversible(SYSTEM_PERMS);
                }
            } else {
                f.read_only = true;
            }
        }
        "attrib" => {
            if has(&sw, "s") {
                out.risk(PERMS);
            } else if !args.iter().any(|a| a.starts_with(['+', '-'])) {
                f.read_only = true;
            }
        }
        "robocopy" if has(&sw, "mir") || has(&sw, "purge") => out.risk(MIRROR),
        "setx" if !help => out.risk(SETTINGS),
        "netsh" => {
            if la.iter().any(|a| a == "advfirewall" || a == "firewall") {
                out.risk(SETTINGS);
            }
            if la.iter().any(|a| a == "wlan") && la.iter().any(|a| a == "key=clear") {
                out.risk(PASSWORDS);
            }
        }
        "net" if matches!(first, "user" | "users" | "localgroup" | "group") => {
            let changes = la.len() > 2
                || la.iter().any(|a| {
                    a.starts_with("/add") || a.starts_with("/del") || a.starts_with("/active")
                });
            if changes {
                out.risk(SETTINGS);
            } else {
                f.read_only = true;
            }
        }
        "wevtutil" if matches!(first, "cl" | "clear-log") => out.risk(SETTINGS),
        "schtasks" if has(&sw, "create") || has(&sw, "change") || has(&sw, "delete") => {
            out.risk(TASKS)
        }
        "sc" if matches!(first, "create" | "config" | "delete" | "failure" | "sdset") => {
            out.risk(TASKS)
        }
        "runas" => {
            out.risk(ADMIN);
            if let Some(p) = plain.last() {
                script(p, depth + 1, &mut cx.clone(), out);
            }
        }
        "sudo" | "gsudo" => out.risk(ADMIN),
        "certutil" => {
            if la
                .iter()
                .any(|a| a.ends_with("urlcache") || a.ends_with("verifyctl"))
            {
                out.risk(DOWNLOAD_TOOL);
            }
            if la.iter().any(|a| a.ends_with("exportpfx")) {
                out.risk(PASSWORDS);
            }
        }
        "bitsadmin" if has(&sw, "transfer") || has(&sw, "addfile") => out.risk(DOWNLOAD_TOOL),
        "mshta"
            if la.iter().any(|a| {
                a.starts_with("http:")
                    || a.starts_with("https:")
                    || a.starts_with("javascript:")
                    || a.starts_with("vbscript:")
            }) =>
        {
            out.risk(WEB_SCRIPT)
        }
        "cmdkey" | "vaultcmd" => out.risk(PASSWORDS),
        "rundll32" if la.iter().any(|a| a.contains("keymgr")) => out.risk(PASSWORDS),
        // macOS's keychain tool: only its harmless commands pass.
        "security"
            if !matches!(
                first,
                "list-keychains"
                    | "default-keychain"
                    | "login-keychain"
                    | "show-keychain-info"
                    | "find-certificate"
                    | "find-identity"
                    | "verify-cert"
                    | "help"
                    | "-h"
                    | "error"
            ) =>
        {
            out.risk(PASSWORDS)
        }
        "secret-tool" => out.risk(PASSWORDS),
        "cmd" | "powershell" | "pwsh" => {
            f.shell = shell(key, args, tail, depth, cx, out);
        }
        k if super::interpreter(k) => {
            f.inline = la
                .iter()
                .any(|a| matches!(a.as_str(), "-c" | "-e" | "--eval" | "-r"));
        }
        _ => {}
    }
    f
}
