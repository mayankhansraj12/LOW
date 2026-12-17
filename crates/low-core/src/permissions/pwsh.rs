//! The PowerShell dialect (plan-windows-shell 2.1): a tokenizer for both string kinds,
//! here-strings, the backtick, comments and nested `$( )`, `@( )`, `( )` and `{ }`;
//! aliases to cmdlets; parameters by prefix; `-Command` and `-EncodedCommand` read as
//! scripts. The same for PowerShell 7 and Windows PowerShell 5.1.

use super::cmd::{self, Found};
use super::norm;
use super::winpaths::{WinCx, WinEnv, is_null};
use super::{Classification, MAX_DEPTH, SUBST, Segment, TOO_DEEP, UNPARSEABLE};
use std::ffi::OsString;
use std::path::Path;

/// How deep blocks and parentheses nest before the line is flagged (`$( )` and scripts
/// count towards [`MAX_DEPTH`] as well).
const MAX_NEST: u8 = 16;
const TOO_NESTED: &str = "nests blocks more than 16 deep";
pub(super) const IEX: &str = "runs code built at run time (Invoke-Expression)";
const DOWNLOAD: &str = "pipes a download into a shell";

/// Classify a PowerShell command line.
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

/// Classify a PowerShell script (a command line, `-Command`'s argument, a literal given
/// to `Invoke-Expression`) at `depth`.
pub(super) fn script(s: &str, depth: u8, cx: &mut WinCx<'_>, out: &mut Classification) {
    if depth > MAX_DEPTH {
        out.risk(TOO_DEEP);
        return;
    }
    let c: Vec<char> = s.chars().collect();
    let mut sc = Sc { c: &c, i: 0 };
    let before = out.segments.len();
    match statements(&mut sc, depth, 0, None) {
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
    // `iwr … | iex`, `iex (irm …)`, `(New-Object Net.WebClient).DownloadString(…) | iex`.
    let lower = s.to_lowercase();
    let downloads = [
        "invoke-webrequest",
        "invoke-restmethod",
        "iwr",
        "irm",
        "downloadstring",
        "downloaddata",
        "downloadfile",
        "net.webclient",
        "start-bitstransfer",
        "curl",
        "wget",
    ]
    .iter()
    .any(|d| lower.contains(d));
    if downloads
        && out.segments[before.min(out.segments.len())..]
            .iter()
            .any(|s| {
                let p = s.norm.split(' ').next().unwrap_or("").to_ascii_lowercase();
                matches!(
                    p.as_str(),
                    "invoke-expression" | "iex" | "powershell" | "pwsh" | "cmd" | "sh" | "bash"
                )
            })
    {
        out.risk(DOWNLOAD);
    }
}

// ---- The tokenizer ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A word: a command's name, a parameter, a bare argument.
    Bare,
    /// A quoted string.
    Str,
    /// `$x`, `$env:PATH`.
    Var,
    /// `( )`, `$( )`, `@( )`, `@{ }`: its commands were read.
    Group,
    /// `{ }`: a script block, its commands read.
    Block,
    /// `[IO.File]`.
    Type,
}

#[derive(Clone, Debug)]
struct Tok {
    /// Its value, quotes and escapes off; a group or a subexpression is [`SUBST`].
    val: String,
    kind: Kind,
    /// Holds a variable or a subexpression: its value is known only when it runs.
    dynamic: bool,
    /// The elements of `a,b,'c d'`.
    elems: Vec<String>,
}

impl Tok {
    fn new(val: String, kind: Kind, dynamic: bool) -> Self {
        Tok {
            elems: vec![val.clone()],
            val,
            kind,
            dynamic,
        }
    }
}

/// One pipeline element as the tokenizer found it.
#[derive(Debug, Default)]
struct Raw {
    text: String,
    toks: Vec<Tok>,
    /// Where `>`, `>>`, `2>`, `*>` write.
    writes: Vec<String>,
    /// The statements of its groups, subexpressions and blocks: they run first.
    nested: Vec<Raw>,
    /// Starts with `&` or `.`: the next token is what runs.
    call_op: bool,
    /// Methods it calls, lower case: `[io.file]::delete`, `.downloadstring`.
    calls: Vec<String>,
    /// The string literals passed to those methods.
    call_args: Vec<String>,
}

struct Sc<'a> {
    c: &'a [char],
    i: usize,
}

impl Sc<'_> {
    fn at(&self, k: usize) -> Option<char> {
        self.c.get(self.i + k).copied()
    }
}

fn quote1(ch: char) -> bool {
    matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}')
}

fn quote2(ch: char) -> bool {
    matches!(ch, '"' | '\u{201c}' | '\u{201d}' | '\u{201e}')
}

fn ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// A character that ends a bare word.
fn stops(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '(' | ')' | '{' | '}' | '>')
}

fn end(out: &mut Vec<Raw>, cur: &mut Raw, start: &mut Option<usize>, sc: &Sc<'_>) {
    let mut r = std::mem::take(cur);
    if let Some(s) = start.take() {
        let e = sc.i.min(sc.c.len());
        r.text = sc.c[s.min(e)..e]
            .iter()
            .collect::<String>()
            .trim()
            .to_string();
    }
    if !r.toks.is_empty() || !r.writes.is_empty() || !r.nested.is_empty() || r.call_op {
        out.push(r);
    }
}

/// The statements until `close` (`)` or `}`), or to the end.
fn statements(
    sc: &mut Sc<'_>,
    depth: u8,
    nest: u8,
    close: Option<char>,
) -> Result<Vec<Raw>, &'static str> {
    if nest > MAX_NEST {
        return Err(TOO_NESTED);
    }
    let mut out = Vec::new();
    let mut cur = Raw::default();
    let mut start: Option<usize> = None;
    loop {
        let Some(ch) = sc.at(0) else {
            if close.is_some() {
                return Err(UNPARSEABLE);
            }
            end(&mut out, &mut cur, &mut start, sc);
            return Ok(out);
        };
        match ch {
            '\n' | ';' => {
                end(&mut out, &mut cur, &mut start, sc);
                sc.i += 1;
            }
            c if c.is_whitespace() || c == '\u{feff}' => sc.i += 1,
            '#' => {
                while sc.at(0).is_some_and(|x| x != '\n') {
                    sc.i += 1;
                }
            }
            '<' if sc.at(1) == Some('#') => {
                sc.i += 2;
                loop {
                    match (sc.at(0), sc.at(1)) {
                        (Some('#'), Some('>')) => {
                            sc.i += 2;
                            break;
                        }
                        (Some(_), _) => sc.i += 1,
                        (None, _) => return Err(UNPARSEABLE),
                    }
                }
            }
            // A backtick at the end of a line joins the next one.
            '`' if sc.at(1) == Some('\n') => sc.i += 2,
            '`' if sc.at(1) == Some('\r') && sc.at(2) == Some('\n') => sc.i += 3,
            '|' => {
                end(&mut out, &mut cur, &mut start, sc);
                sc.i += 1;
                if sc.at(0) == Some('|') {
                    sc.i += 1;
                }
            }
            '&' => {
                if sc.at(1) == Some('&') {
                    end(&mut out, &mut cur, &mut start, sc);
                    sc.i += 2;
                } else if cur.toks.is_empty() && !cur.call_op {
                    start.get_or_insert(sc.i);
                    cur.call_op = true;
                    sc.i += 1;
                } else {
                    // `cmd &`: a background job; what follows is another command.
                    end(&mut out, &mut cur, &mut start, sc);
                    sc.i += 1;
                }
            }
            '.' if cur.toks.is_empty()
                && !cur.call_op
                && sc.at(1).is_some_and(|x| x == ' ' || x == '\t') =>
            {
                start.get_or_insert(sc.i);
                cur.call_op = true;
                sc.i += 1;
            }
            ')' | '}' => {
                if Some(ch) == close {
                    end(&mut out, &mut cur, &mut start, sc);
                    sc.i += 1;
                    return Ok(out);
                }
                return Err(UNPARSEABLE);
            }
            '>' => {
                start.get_or_insert(sc.i);
                redirect(sc, depth, nest, &mut cur)?;
            }
            '0'..='9' | '*' if sc.at(1) == Some('>') => {
                start.get_or_insert(sc.i);
                sc.i += 1;
                redirect(sc, depth, nest, &mut cur)?;
            }
            _ => {
                start.get_or_insert(sc.i);
                let tok = token(sc, depth, nest, &mut cur)?;
                let stop = tok.kind == Kind::Bare && tok.val == "--%";
                cur.toks.push(tok);
                if stop {
                    // `--%`: the rest of the line goes to the program as it is.
                    let mut rest = String::new();
                    while let Some(x) = sc.at(0).filter(|x| *x != '\n') {
                        rest.push(x);
                        sc.i += 1;
                    }
                    for w in rest.split_whitespace() {
                        cur.toks.push(Tok::new(w.to_string(), Kind::Bare, false));
                    }
                }
            }
        }
    }
}

/// A redirection at `>`: its target, unless it is a stream (`2>&1`).
fn redirect(sc: &mut Sc<'_>, depth: u8, nest: u8, cur: &mut Raw) -> Result<(), &'static str> {
    sc.i += 1;
    if sc.at(0) == Some('>') {
        sc.i += 1;
    }
    if sc.at(0) == Some('&') {
        sc.i += 1;
        while sc.at(0).is_some_and(|d| d.is_ascii_digit()) {
            sc.i += 1;
        }
        return Ok(());
    }
    while sc.at(0).is_some_and(|x| x == ' ' || x == '\t') {
        sc.i += 1;
    }
    match sc.at(0) {
        Some(x) if !stops(x) && x != '\n' => {
            let t = token(sc, depth, nest, cur)?;
            cur.writes.push(t.val);
        }
        _ => {}
    }
    Ok(())
}

/// The statements inside a group or a block, at `sc.i` after its opening.
fn inner(sc: &mut Sc<'_>, depth: u8, nest: u8, close: char) -> Result<Vec<Raw>, &'static str> {
    statements(sc, depth, nest + 1, Some(close))
}

/// One token at `sc.i`, with what follows it without a space (`.Member`, `::Method`,
/// `[index]`, `(arguments)`).
fn token(sc: &mut Sc<'_>, depth: u8, nest: u8, cur: &mut Raw) -> Result<Tok, &'static str> {
    let ch = sc.at(0).unwrap_or(' ');
    let mut tok = match (ch, sc.at(1)) {
        ('(', _) => {
            sc.i += 1;
            let r = inner(sc, depth, nest, ')')?;
            cur.nested.extend(r);
            Tok::new(SUBST.into(), Kind::Group, true)
        }
        ('$' | '@', Some('(')) => {
            if depth >= MAX_DEPTH {
                return Err(TOO_DEEP);
            }
            sc.i += 2;
            let r = inner(sc, depth + 1, nest, ')')?;
            cur.nested.extend(r);
            Tok::new(SUBST.into(), Kind::Group, true)
        }
        ('@', Some('{')) => {
            // A hashtable: its keys and values are data, but its groups run.
            sc.i += 2;
            for r in inner(sc, depth, nest, '}')? {
                cur.nested.extend(r.nested);
            }
            Tok::new(SUBST.into(), Kind::Group, true)
        }
        ('@', Some(q)) if (quote1(q) || quote2(q)) && here_start(sc) => here(sc, depth, nest, cur)?,
        ('{', _) => {
            sc.i += 1;
            let r = inner(sc, depth, nest, '}')?;
            cur.nested.extend(r);
            Tok::new(SUBST.into(), Kind::Block, true)
        }
        ('[', _) if cur.toks.is_empty() => {
            let mut val = String::new();
            let mut open = 0u32;
            while let Some(x) = sc.at(0) {
                val.push(x);
                sc.i += 1;
                match x {
                    '[' => open += 1,
                    ']' => {
                        open -= 1;
                        if open == 0 {
                            break;
                        }
                    }
                    '\n' => return Err(UNPARSEABLE),
                    _ => {}
                }
            }
            if open > 0 {
                return Err(UNPARSEABLE);
            }
            Tok::new(val, Kind::Type, false)
        }
        _ => word(sc, depth, nest, cur)?,
    };
    // Members, indexes and method calls.
    loop {
        match (sc.at(0), sc.at(1)) {
            (Some('.'), Some(n)) if ident(n) && tok.kind != Kind::Bare => {
                sc.i += 1;
                tok.val.push('.');
                while let Some(x) = sc.at(0).filter(|x| ident(*x)) {
                    tok.val.push(x);
                    sc.i += 1;
                }
            }
            (Some(':'), Some(':')) => {
                sc.i += 2;
                tok.val.push_str("::");
                while let Some(x) = sc.at(0).filter(|x| ident(*x)) {
                    tok.val.push(x);
                    sc.i += 1;
                }
            }
            (Some('['), _) if matches!(tok.kind, Kind::Var | Kind::Group | Kind::Str) => {
                let mut open = 0u32;
                while let Some(x) = sc.at(0) {
                    tok.val.push(x);
                    sc.i += 1;
                    match x {
                        '[' => open += 1,
                        ']' => {
                            open -= 1;
                            if open == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                if open > 0 {
                    return Err(UNPARSEABLE);
                }
            }
            (Some('('), _) if member(&tok.val).is_some() => {
                let name = if tok.kind == Kind::Type {
                    tok.val.to_lowercase()
                } else {
                    format!(".{}", member(&tok.val).unwrap_or("").to_lowercase())
                };
                sc.i += 1;
                let r = inner(sc, depth, nest, ')')?;
                for s in &r {
                    for t in &s.toks {
                        if t.kind == Kind::Str && !t.dynamic {
                            cur.call_args.extend(t.elems.iter().cloned());
                        }
                    }
                }
                cur.nested.extend(r);
                cur.calls.push(name);
                tok.val.push_str("()");
                tok.dynamic = true;
            }
            _ => break,
        }
    }
    Ok(tok)
}

/// The member a token ends with (`$x.Delete`, `[IO.File]::Delete`): its name.
fn member(val: &str) -> Option<&str> {
    let cut = val.rfind(['.', ':'])?;
    let name = &val[cut + 1..];
    (cut > 0
        && !name.is_empty()
        && name.chars().all(ident)
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
        && (val[..cut].ends_with(':') || val.as_bytes()[cut] == b'.'))
        .then_some(name)
}

/// `@'` or `@"` with nothing but spaces after it on its line.
fn here_start(sc: &Sc<'_>) -> bool {
    let mut k = 2;
    loop {
        match sc.at(k) {
            Some(' ' | '\t' | '\r') => k += 1,
            Some('\n') => return true,
            _ => return false,
        }
    }
}

/// A here-string: `@'` … `'@` (literal) or `@"` … `"@` (its `$( )` run).
fn here(sc: &mut Sc<'_>, depth: u8, nest: u8, cur: &mut Raw) -> Result<Tok, &'static str> {
    let expand = sc.at(1).is_some_and(quote2);
    while sc.at(0).is_some_and(|x| x != '\n') {
        sc.i += 1;
    }
    sc.i += 1;
    let mut val = String::new();
    let mut dynamic = false;
    let mut line_start = true;
    loop {
        let Some(x) = sc.at(0) else {
            return Err(UNPARSEABLE);
        };
        if line_start && sc.at(1) == Some('@') && ((expand && quote2(x)) || (!expand && quote1(x)))
        {
            sc.i += 2;
            break;
        }
        line_start = x == '\n';
        if expand && x == '$' && sc.at(1) == Some('(') {
            if depth >= MAX_DEPTH {
                return Err(TOO_DEEP);
            }
            sc.i += 2;
            let r = inner(sc, depth + 1, nest, ')')?;
            cur.nested.extend(r);
            val.push_str(SUBST);
            dynamic = true;
            continue;
        }
        if expand && x == '`' {
            if let Some(n) = sc.at(1) {
                val.push(n);
            }
            sc.i += 2;
            continue;
        }
        if expand && x == '$' && sc.at(1).is_some_and(|n| ident(n) || n == '{') {
            dynamic = true;
        }
        val.push(x);
        sc.i += 1;
    }
    if val.ends_with('\n') {
        val.pop();
    }
    Ok(Tok::new(val, Kind::Str, dynamic))
}

/// A literal string at its opening quote: its value.
fn literal(sc: &mut Sc<'_>) -> Result<String, &'static str> {
    sc.i += 1;
    let mut val = String::new();
    loop {
        match sc.at(0) {
            None => return Err(UNPARSEABLE),
            Some(x) if quote1(x) => {
                if sc.at(1).is_some_and(quote1) {
                    val.push('\'');
                    sc.i += 2;
                } else {
                    sc.i += 1;
                    return Ok(val);
                }
            }
            Some(x) => {
                val.push(x);
                sc.i += 1;
            }
        }
    }
}

/// An expandable string at its opening quote: its value, and whether it holds a variable
/// or a subexpression.
fn expandable(
    sc: &mut Sc<'_>,
    depth: u8,
    nest: u8,
    cur: &mut Raw,
) -> Result<(String, bool), &'static str> {
    sc.i += 1;
    let mut val = String::new();
    let mut dynamic = false;
    loop {
        match sc.at(0) {
            None => return Err(UNPARSEABLE),
            Some('`') => {
                if let Some(n) = sc.at(1) {
                    val.push(n);
                }
                sc.i += 2;
            }
            Some(x) if quote2(x) => {
                if sc.at(1).is_some_and(quote2) {
                    val.push('"');
                    sc.i += 2;
                } else {
                    sc.i += 1;
                    return Ok((val, dynamic));
                }
            }
            Some('$') if sc.at(1) == Some('(') => {
                if depth >= MAX_DEPTH {
                    return Err(TOO_DEEP);
                }
                sc.i += 2;
                let r = inner(sc, depth + 1, nest, ')')?;
                cur.nested.extend(r);
                val.push_str(SUBST);
                dynamic = true;
            }
            Some(x) => {
                if x == '$' && sc.at(1).is_some_and(|n| ident(n) || n == '{' || n == ':') {
                    dynamic = true;
                }
                val.push(x);
                sc.i += 1;
            }
        }
    }
}

/// A word: a bare word, a variable, a string, or several of them run together
/// (`"a"b`, `'a','b'`).
fn word(sc: &mut Sc<'_>, depth: u8, nest: u8, cur: &mut Raw) -> Result<Tok, &'static str> {
    let first = sc.at(0).unwrap_or(' ');
    if first == '$' {
        // A variable: `$x`, `$env:PATH`, `${a b}`, `$?`, `$_`.
        let mut val = String::from("$");
        sc.i += 1;
        if sc.at(0) == Some('{') {
            while let Some(x) = sc.at(0) {
                val.push(x);
                sc.i += 1;
                if x == '}' {
                    break;
                }
            }
        } else if sc.at(0).is_some_and(|x| matches!(x, '?' | '$' | '^')) {
            val.push(sc.at(0).unwrap_or('?'));
            sc.i += 1;
        } else {
            while let Some(x) = sc.at(0).filter(|x| ident(*x) || *x == ':') {
                if x == ':' && sc.at(1) == Some(':') {
                    break;
                }
                val.push(x);
                sc.i += 1;
            }
        }
        // `$env:TEMP\x.txt`: a variable run on into a word is one argument.
        if sc
            .at(0)
            .is_none_or(|n| stops(n) || matches!(n, '.' | '[' | '(' | ':' | ','))
        {
            return Ok(Tok::new(val, Kind::Var, true));
        }
        return rest(sc, depth, nest, cur, Kind::Bare, val, true);
    }
    let kind = if quote1(first) || quote2(first) {
        Kind::Str
    } else {
        Kind::Bare
    };
    rest(sc, depth, nest, cur, kind, String::new(), false)
}

/// The rest of a word, after `val`.
fn rest(
    sc: &mut Sc<'_>,
    depth: u8,
    nest: u8,
    cur: &mut Raw,
    kind: Kind,
    mut val: String,
    mut dynamic: bool,
) -> Result<Tok, &'static str> {
    let mut elems = vec![val.clone()];
    fn push(val: &mut String, elems: &mut [String], s: &str) {
        val.push_str(s);
        if let Some(e) = elems.last_mut() {
            e.push_str(s);
        }
    }
    while let Some(x) = sc.at(0) {
        if stops(x) {
            break;
        }
        match x {
            '`' => match sc.at(1) {
                Some('\n') => break,
                None => {
                    sc.i += 1;
                    break;
                }
                Some(n) => {
                    push(&mut val, &mut elems, &n.to_string());
                    sc.i += 2;
                }
            },
            q if quote1(q) => {
                let s = literal(sc)?;
                push(&mut val, &mut elems, &s);
            }
            q if quote2(q) => {
                let (s, d) = expandable(sc, depth, nest, cur)?;
                dynamic |= d;
                push(&mut val, &mut elems, &s);
            }
            '$' if sc.at(1) == Some('(') => {
                if depth >= MAX_DEPTH {
                    return Err(TOO_DEEP);
                }
                sc.i += 2;
                let r = inner(sc, depth + 1, nest, ')')?;
                cur.nested.extend(r);
                push(&mut val, &mut elems, SUBST);
                dynamic = true;
            }
            ',' => {
                val.push(',');
                elems.push(String::new());
                sc.i += 1;
            }
            _ => {
                if x == '$' && sc.at(1).is_some_and(|n| ident(n) || n == '{') {
                    dynamic = true;
                }
                push(&mut val, &mut elems, &x.to_string());
                sc.i += 1;
            }
        }
        // A string ends its word unless an array goes on (`'a','b'`) or another part is
        // run on directly.
        if kind == Kind::Str
            && sc
                .at(0)
                .is_none_or(|n| n == '.' || n == '[' || n == ':' || stops(n))
        {
            break;
        }
    }
    elems.retain(|e| !e.is_empty());
    Ok(Tok {
        val,
        kind,
        dynamic,
        elems,
    })
}

// ---- Classifying ----

/// Words that start a statement that is only syntax: its groups and blocks were read.
const KEYWORDS: &[&str] = &[
    "if",
    "elseif",
    "else",
    "switch",
    "foreach",
    "for",
    "while",
    "do",
    "until",
    "try",
    "catch",
    "finally",
    "trap",
    "function",
    "filter",
    "workflow",
    "param",
    "begin",
    "process",
    "end",
    "dynamicparam",
    "return",
    "throw",
    "exit",
    "break",
    "continue",
    "class",
    "enum",
    "using",
    "data",
];

/// The default aliases, to the cmdlet each names.
const ALIASES: &[(&str, &str)] = &[
    ("%", "ForEach-Object"),
    ("?", "Where-Object"),
    ("ac", "Add-Content"),
    ("cat", "Get-Content"),
    ("cd", "Set-Location"),
    ("chdir", "Set-Location"),
    ("clc", "Clear-Content"),
    ("clear", "Clear-Host"),
    ("cli", "Clear-Item"),
    ("clp", "Clear-ItemProperty"),
    ("cls", "Clear-Host"),
    ("compare", "Compare-Object"),
    ("copy", "Copy-Item"),
    ("cp", "Copy-Item"),
    ("cpi", "Copy-Item"),
    ("cpp", "Copy-ItemProperty"),
    ("curl", "Invoke-WebRequest"),
    ("del", "Remove-Item"),
    ("diff", "Compare-Object"),
    ("dir", "Get-ChildItem"),
    ("echo", "Write-Output"),
    ("epcsv", "Export-Csv"),
    ("erase", "Remove-Item"),
    ("fl", "Format-List"),
    ("foreach", "ForEach-Object"),
    ("ft", "Format-Table"),
    ("fw", "Format-Wide"),
    ("gal", "Get-Alias"),
    ("gc", "Get-Content"),
    ("gci", "Get-ChildItem"),
    ("gcm", "Get-Command"),
    ("gdr", "Get-PSDrive"),
    ("gi", "Get-Item"),
    ("gl", "Get-Location"),
    ("gm", "Get-Member"),
    ("gp", "Get-ItemProperty"),
    ("gps", "Get-Process"),
    ("group", "Group-Object"),
    ("gsv", "Get-Service"),
    ("gu", "Get-Unique"),
    ("gv", "Get-Variable"),
    ("h", "Get-History"),
    ("history", "Get-History"),
    ("icm", "Invoke-Command"),
    ("iex", "Invoke-Expression"),
    ("ihy", "Invoke-History"),
    ("ii", "Invoke-Item"),
    ("ipcsv", "Import-Csv"),
    ("ipmo", "Import-Module"),
    ("irm", "Invoke-RestMethod"),
    ("iwmi", "Invoke-WmiMethod"),
    ("iwr", "Invoke-WebRequest"),
    ("kill", "Stop-Process"),
    ("ls", "Get-ChildItem"),
    ("measure", "Measure-Object"),
    ("mi", "Move-Item"),
    ("move", "Move-Item"),
    ("mv", "Move-Item"),
    ("ni", "New-Item"),
    ("nv", "New-Variable"),
    ("popd", "Pop-Location"),
    ("ps", "Get-Process"),
    ("pushd", "Push-Location"),
    ("pwd", "Get-Location"),
    ("r", "Invoke-History"),
    ("rd", "Remove-Item"),
    ("ren", "Rename-Item"),
    ("ri", "Remove-Item"),
    ("rm", "Remove-Item"),
    ("rmdir", "Remove-Item"),
    ("rni", "Rename-Item"),
    ("rnp", "Rename-ItemProperty"),
    ("rp", "Remove-ItemProperty"),
    ("rv", "Remove-Variable"),
    ("rvpa", "Resolve-Path"),
    ("sajb", "Start-Job"),
    ("saps", "Start-Process"),
    ("select", "Select-Object"),
    ("set", "Set-Variable"),
    ("si", "Set-Item"),
    ("sl", "Set-Location"),
    ("sleep", "Start-Sleep"),
    ("sls", "Select-String"),
    ("sort", "Sort-Object"),
    ("sp", "Set-ItemProperty"),
    ("spps", "Stop-Process"),
    ("start", "Start-Process"),
    ("sv", "Set-Variable"),
    ("tee", "Tee-Object"),
    ("type", "Get-Content"),
    ("wget", "Invoke-WebRequest"),
    ("where", "Where-Object"),
    ("write", "Write-Output"),
];

/// The cmdlet an alias names.
fn alias(key: &str) -> Option<&'static str> {
    ALIASES.iter().find(|(a, _)| *a == key).map(|(_, c)| *c)
}

/// Cmdlets that only read (`ForEach-Object` and `Get-ChildItem` are judged on their own).
const READ_ONLY: &[&str] = &[
    "get-content",
    "get-item",
    "get-itemproperty",
    "get-itempropertyvalue",
    "get-location",
    "select-string",
    "test-path",
    "resolve-path",
    "split-path",
    "join-path",
    "convert-path",
    "get-command",
    "get-help",
    "get-member",
    "get-alias",
    "get-variable",
    "get-psdrive",
    "get-psprovider",
    "get-date",
    "get-filehash",
    "get-acl",
    "get-process",
    "get-service",
    "get-history",
    "get-host",
    "get-culture",
    "get-uiculture",
    "get-random",
    "get-unique",
    "get-module",
    "get-timezone",
    "measure-object",
    "select-object",
    "sort-object",
    "where-object",
    "group-object",
    "compare-object",
    "format-table",
    "format-list",
    "format-wide",
    "format-custom",
    "format-hex",
    "out-string",
    "out-null",
    "out-host",
    "out-default",
    "write-output",
    "write-host",
    "write-verbose",
    "write-warning",
    "write-error",
    "write-debug",
    "write-information",
    "write-progress",
    "convertto-json",
    "convertfrom-json",
    "convertto-csv",
    "convertfrom-csv",
    "convertto-xml",
    "convertfrom-stringdata",
    "start-sleep",
    "clear-host",
    "set-strictmode",
];

/// Methods that only compute.
const SAFE_METHODS: &[&str] = &[
    "tostring",
    "tolower",
    "toupper",
    "tolowerinvariant",
    "toupperinvariant",
    "trim",
    "trimstart",
    "trimend",
    "split",
    "replace",
    "substring",
    "contains",
    "startswith",
    "endswith",
    "indexof",
    "lastindexof",
    "padleft",
    "padright",
    "join",
    "format",
    "gettype",
    "equals",
    "compareto",
    "getenvironmentvariable",
    "getfilename",
    "getfilenamewithoutextension",
    "getextension",
    "getdirectoryname",
    "getfullpath",
    "combine",
    "gettemppath",
    "isnullorempty",
    "isnullorwhitespace",
    "parse",
    "tryparse",
    "round",
    "floor",
    "ceiling",
    "max",
    "min",
    "abs",
    "pow",
    "sqrt",
    "getbytes",
    "getstring",
    "tobase64string",
    "frombase64string",
    "toarray",
    "getenumerator",
    "containskey",
    "match",
    "matches",
    "escape",
    "new",
    "add",
    "where",
    "foreach",
];

/// A parameter token (`-Recurse`, `-Path:x`): its name, lower case, and a value given
/// with a colon.
fn param(t: &Tok) -> Option<(String, Option<String>)> {
    if t.kind != Kind::Bare {
        return None;
    }
    let rest = t.val.strip_prefix('-')?;
    if !rest.chars().next().is_some_and(char::is_alphabetic) {
        return None;
    }
    Some(match rest.split_once(':') {
        Some((n, v)) => (n.to_ascii_lowercase(), Some(v.to_string())),
        None => (rest.to_ascii_lowercase(), None),
    })
}

/// `p` names `full`, as PowerShell matches a parameter by any prefix of it.
fn is(p: &str, full: &str) -> bool {
    !p.is_empty() && full.starts_with(p)
}

/// A switch is on: given, and not `:$false`.
fn switch(args: &[Tok], full: &str) -> bool {
    args.iter().filter_map(param).any(|(p, v)| {
        is(&p, full) && !v.is_some_and(|v| v.eq_ignore_ascii_case("$false") || v == "0")
    })
}

/// A parameter's value.
fn value(args: &[Tok], full: &[&str]) -> Option<String> {
    for (k, t) in args.iter().enumerate() {
        if let Some((p, v)) = param(t)
            && full.iter().any(|f| is(&p, f))
        {
            return v.or_else(|| {
                args.get(k + 1)
                    .filter(|n| param(n).is_none())
                    .map(|n| n.val.clone())
            });
        }
    }
    None
}

/// The arguments that are neither parameters nor the values of `skip`'s, each element of
/// an array on its own.
fn targets(args: &[Tok], skip: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(t) = args.get(k) {
        if let Some((p, v)) = param(t) {
            let skipped = skip.iter().any(|s| is(&p, s));
            match v {
                None if skipped => k += 1,
                Some(v) if !skipped => out.extend(v.split(',').map(str::to_string)),
                _ => {}
            }
        } else if t.kind != Kind::Block {
            out.extend(t.elems.iter().cloned());
        }
        k += 1;
    }
    out.retain(|t| !t.is_empty());
    out
}

/// A registry path (`HKLM:\…`, `Registry::HKEY_…`).
fn registry(t: &str) -> bool {
    let l = t.to_ascii_lowercase();
    [
        "hklm:",
        "hkcu:",
        "hkcr:",
        "hku:",
        "hkcc:",
        "registry::",
        "hkey_",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

/// A variable whose value changes which program runs.
fn steering(lhs: &[Tok]) -> bool {
    lhs.iter().any(|t| {
        let l = t.val.to_ascii_lowercase();
        let l = l.trim_start_matches('$').trim_matches(['{', '}']);
        matches!(
            l,
            "env:path" | "env:pathext" | "env:comspec" | "env:psmodulepath"
        ) || l
            .strip_prefix("env:")
            .is_some_and(|n| super::steering_var(&n.to_ascii_uppercase()))
    })
}

/// An assignment's operator in `toks`: where its right side starts, and a word glued to
/// the operator (`$x=Get-Date`).
fn assignment(toks: &[Tok]) -> Option<(usize, Option<String>)> {
    for (j, t) in toks.iter().enumerate().skip(1) {
        if t.kind != Kind::Bare {
            continue;
        }
        let v = t.val.as_str();
        if matches!(v, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "??=") {
            return Some((j, None));
        }
        if let Some(rest) = v.strip_prefix('=')
            && !rest.starts_with('=')
        {
            return Some((j, Some(rest.to_string()).filter(|r| !r.is_empty())));
        }
    }
    None
}

fn one(mut raw: Raw, depth: u8, cx: &mut WinCx<'_>, out: &mut Classification) {
    for n in std::mem::take(&mut raw.nested) {
        one(n, depth, cx, out);
    }
    let mut read_only = true;
    for r in &raw.writes {
        if is_null(r) {
            continue;
        }
        read_only = false;
        cmd::written(r, cx, out);
    }
    let toks = std::mem::take(&mut raw.toks);
    statement(&raw, &toks, raw.call_op, read_only, depth, cx, out);
}

fn statement(
    raw: &Raw,
    toks: &[Tok],
    call_op: bool,
    read_only: bool,
    depth: u8,
    cx: &mut WinCx<'_>,
    out: &mut Classification,
) {
    let mut seg = Segment {
        text: raw.text.clone(),
        ..Default::default()
    };
    let Some(first) = toks.first() else {
        if !raw.writes.is_empty() {
            seg.read_only = read_only;
            out.segments.push(seg);
        }
        return;
    };
    if call_op {
        match first.kind {
            // `& { … }`: the block was read.
            Kind::Block => {
                seg.neutral = raw.writes.is_empty();
                seg.read_only = read_only;
                out.segments.push(seg);
            }
            Kind::Bare | Kind::Str if !first.dynamic => {
                command(raw, toks, read_only, depth, cx, out)
            }
            _ => {
                out.risk(cmd::CANNOT_TELL);
                out.segments.push(seg);
            }
        }
        return;
    }
    if first.kind == Kind::Bare {
        let l = first.val.to_ascii_lowercase();
        if KEYWORDS.contains(&l.as_str()) {
            if matches!(l.as_str(), "return" | "throw" | "exit") && toks.len() > 1 {
                statement(raw, &toks[1..], false, read_only, depth, cx, out);
            }
            return;
        }
        let expr = l.starts_with(|c: char| c.is_ascii_digit())
            || (l.starts_with('-') && l[1..].starts_with(|c: char| c.is_ascii_digit()))
            || matches!(
                l.as_str(),
                "!" | "-not" | "-bnot" | "-join" | "-split" | ","
            );
        if !expr {
            return command(raw, toks, read_only, depth, cx, out);
        }
    }
    // An expression. An assignment's right side runs as a statement of its own.
    if let Some((j, glued)) = assignment(toks) {
        if steering(&toks[..j]) {
            out.segments.push(seg);
            return;
        }
        let mut rhs: Vec<Tok> = Vec::new();
        if let Some(g) = glued {
            rhs.push(Tok::new(g, Kind::Bare, false));
        }
        rhs.extend(toks[j + 1..].iter().cloned());
        if rhs.first().is_some_and(|t| t.kind != Kind::Bare) && raw.calls.is_empty() {
            return;
        }
        if !rhs.is_empty() {
            statement(raw, &rhs, false, read_only, depth, cx, out);
        }
        return;
    }
    let safe = calls(raw, cx, out);
    seg.neutral = safe && raw.writes.is_empty();
    seg.read_only = safe && read_only;
    out.segments.push(seg);
}

/// The methods a statement calls: whether they only compute. `[Environment]::
/// SetEnvironmentVariable(…, 'User')` changes Windows settings; `[IO.Directory]::Delete`
/// deletes.
fn calls(raw: &Raw, cx: &WinCx<'_>, out: &mut Classification) -> bool {
    let mut safe = true;
    for c in &raw.calls {
        let name = c.rsplit(['.', ':']).next().unwrap_or("");
        match name {
            "setenvironmentvariable" => {
                if raw
                    .call_args
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case("user") || a.eq_ignore_ascii_case("machine"))
                {
                    out.risk(cmd::SETTINGS);
                }
                safe = false;
            }
            "delete" if c.starts_with("[io.") || c.starts_with("[system.io.") => {
                cmd::delete(&raw.call_args, true, cx, out);
                safe = false;
            }
            n if SAFE_METHODS.contains(&n) => {}
            _ => safe = false,
        }
    }
    safe
}

fn command(
    raw: &Raw,
    toks: &[Tok],
    read_only: bool,
    depth: u8,
    cx: &mut WinCx<'_>,
    out: &mut Classification,
) {
    let mut seg = Segment {
        text: raw.text.clone(),
        ..Default::default()
    };
    let vals: Vec<String> = toks.iter().map(|t| t.val.clone()).collect();
    // `sudo` and `gsudo` run the rest as administrator.
    let mut k = 0;
    let mut forms = Vec::new();
    while let Some(t) = toks.get(k) {
        if !matches!(cmd::key(&t.val).as_str(), "sudo" | "gsudo") || t.kind != Kind::Bare {
            break;
        }
        out.risk(cmd::ADMIN);
        forms.push(norm::win_join(norm::win_program(&t.val), &vals[k + 1..]));
        k += 1;
        while let Some(a) = toks.get(k) {
            if a.val == "--" {
                k += 1;
                break;
            }
            if param(a).is_none() {
                break;
            }
            let l = a.val.to_ascii_lowercase();
            k += if matches!(l.as_str(), "-d" | "--chdir" | "-u" | "--user" | "-i") {
                2
            } else {
                1
            };
        }
    }
    let wrapped = !forms.is_empty();
    seg.wrapped = forms;
    let Some(head) = toks.get(k) else {
        out.segments.push(seg);
        return;
    };
    if head.dynamic || !matches!(head.kind, Kind::Bare | Kind::Str) {
        out.risk(cmd::CANNOT_TELL);
        out.segments.push(seg);
        return;
    }
    let raw_key = cmd::key(&head.val);
    let (key, display) = match alias(&raw_key) {
        Some(c) => (c.to_ascii_lowercase(), c.to_string()),
        None => (raw_key, norm::win_program(&head.val).to_string()),
    };
    let args = &toks[k + 1..];
    let arg_vals: Vec<String> = args.iter().map(|t| t.val.clone()).collect();
    seg.norm = norm::win_join(&display, &arg_vals);
    let found = match cmdlet(&key, args, depth, cx, out) {
        Some(f) => f,
        None => cmd::external(&key, &arg_vals, None, depth, cx, out),
    };
    if !found.shell {
        let paths: Vec<String> = args
            .iter()
            .filter(|t| param(t).is_none() && !matches!(t.kind, Kind::Block | Kind::Group))
            .flat_map(|t| t.elems.iter().cloned())
            .filter(|a| !(a.starts_with('/') && !a[1..].contains(['/', '\\'])))
            .collect();
        cmd::paths(&paths, cx, out);
    }
    let safe = calls(raw, cx, out);
    seg.read_only = read_only && found.read_only && safe;
    seg.neutral = (found.neutral || found.shell) && !wrapped && raw.writes.is_empty();
    if !seg.free() {
        seg.rule = super::rule_for_in(&seg.text, found.inline, true)
            .or_else(|| super::rule_for_in(&seg.norm, found.inline, true));
    }
    out.segments.push(seg);
}

/// The cmdlets with something to say. `None`: not a cmdlet known here.
fn cmdlet(
    key: &str,
    args: &[Tok],
    depth: u8,
    cx: &mut WinCx<'_>,
    out: &mut Classification,
) -> Option<Found> {
    let ro = Found {
        read_only: true,
        ..Default::default()
    };
    let writes = |t: &[String], out: &mut Classification| {
        if t.iter().any(|t| registry(t)) {
            out.risk(cmd::REGISTRY);
        }
    };
    Some(match key {
        "get-childitem" => {
            let ts = targets(
                args,
                &["filter", "include", "exclude", "depth", "attributes"],
            );
            let recursive = switch(args, "recurse") || value(args, &["depth"]).is_some();
            if recursive
                && ts.iter().any(|t| {
                    let base = t.strip_suffix(r"\*").or_else(|| t.strip_suffix("/*"));
                    cx.whole_disk(base.unwrap_or(t))
                })
            {
                out.risk(cmd::WHOLE_DISK);
            }
            ro
        }
        "foreach-object" => {
            // `% { … }` runs its block (read); `% Delete` calls a method on each item.
            let member = targets(
                args,
                &["begin", "process", "end", "parallel", "throttlelimit"],
            );
            if member.is_empty() && value(args, &["membername"]).is_none() {
                ro
            } else {
                Found::default()
            }
        }
        k if READ_ONLY.contains(&k) => ro,
        "set-location" | "push-location" => {
            let t = targets(args, &["stackname"]);
            let neutral = match t.first().map(String::as_str) {
                Some("-" | "+") => {
                    cx.cd(Some("-"));
                    false
                }
                t if key == "push-location" => cx.push(t),
                t => cx.cd(t),
            };
            Found {
                neutral,
                ..Default::default()
            }
        }
        "pop-location" => Found {
            neutral: cx.pop(),
            ..Default::default()
        },
        "remove-item" => {
            let ts = targets(
                args,
                &["filter", "include", "exclude", "credential", "stream"],
            );
            if ts.iter().any(|t| registry(t)) {
                if ts.iter().any(|t| cmd::hive(t)) {
                    out.irreversible(cmd::HIVE);
                } else {
                    out.risk(cmd::REGISTRY);
                }
            } else {
                cmd::delete(&ts, switch(args, "recurse"), cx, out);
            }
            Found::default()
        }
        "out-file" | "set-content" | "add-content" | "tee-object" | "export-csv"
        | "export-clixml" | "clear-content" => {
            let t = value(args, &["filepath", "path", "literalpath"]).or_else(|| {
                targets(
                    args,
                    &["encoding", "inputobject", "value", "variable", "delimiter"],
                )
                .into_iter()
                .next()
            });
            if let Some(t) = t {
                writes(std::slice::from_ref(&t), out);
                if !registry(&t) {
                    cmd::written(&t, cx, out);
                }
            }
            Found::default()
        }
        "new-item" => {
            let ts = targets(args, &["itemtype", "type", "value", "target", "name"]);
            writes(&ts, out);
            let ty = value(args, &["itemtype", "type"])
                .unwrap_or_default()
                .to_ascii_lowercase();
            if matches!(ty.as_str(), "symboliclink" | "junction" | "hardlink") {
                let target = value(args, &["value", "target"]);
                if target
                    .as_deref()
                    .is_none_or(|t| cx.outside(t) || cx.path(t).is_none())
                {
                    out.risk(cmd::LINK_OUT);
                }
            }
            Found::default()
        }
        "copy-item"
        | "move-item"
        | "rename-item"
        | "set-item"
        | "clear-item"
        | "set-itemproperty"
        | "new-itemproperty"
        | "remove-itemproperty"
        | "rename-itemproperty"
        | "copy-itemproperty"
        | "move-itemproperty"
        | "clear-itemproperty" => {
            writes(
                &targets(args, &["name", "value", "type", "propertytype"]),
                out,
            );
            Found::default()
        }
        "set-acl" => {
            out.risk(cmd::PERMS);
            Found::default()
        }
        "stop-computer" | "restart-computer" => {
            out.irreversible(cmd::SHUTDOWN);
            Found::default()
        }
        "format-volume" | "clear-disk" | "initialize-disk" | "remove-partition" => {
            let name = [
                "Format-Volume",
                "Clear-Disk",
                "Initialize-Disk",
                "Remove-Partition",
            ]
            .into_iter()
            .find(|n| n.eq_ignore_ascii_case(key))
            .unwrap_or("it");
            out.irreversible(format!("`{name}` erases a disk"));
            Found::default()
        }
        "set-executionpolicy"
        | "set-mppreference"
        | "add-mppreference"
        | "remove-mppreference"
        | "clear-eventlog"
        | "remove-eventlog"
        | "set-netfirewallprofile"
        | "new-netfirewallrule"
        | "set-netfirewallrule"
        | "disable-netfirewallrule"
        | "remove-netfirewallrule"
        | "set-date"
        | "set-timezone"
        | "new-localuser"
        | "set-localuser"
        | "remove-localuser"
        | "add-localgroupmember"
        | "remove-localgroupmember" => {
            out.risk(cmd::SETTINGS);
            Found::default()
        }
        "register-scheduledtask"
        | "set-scheduledtask"
        | "unregister-scheduledtask"
        | "new-service"
        | "set-service"
        | "remove-service" => {
            out.risk(cmd::TASKS);
            Found::default()
        }
        "start-process" => {
            out.risk(cmd::OUT_OF_SIGHT);
            if value(args, &["verb"]).is_some_and(|v| v.eq_ignore_ascii_case("runas")) {
                out.risk(cmd::ADMIN);
            }
            // What it starts: read as a command line.
            let pos = targets(
                args,
                &[
                    "filepath",
                    "argumentlist",
                    "args",
                    "verb",
                    "workingdirectory",
                    "windowstyle",
                    "credential",
                    "redirectstandardoutput",
                    "redirectstandarderror",
                    "redirectstandardinput",
                ],
            );
            let file = value(args, &["filepath"]).or_else(|| pos.first().cloned());
            let list = value(args, &["argumentlist", "args"])
                .or_else(|| {
                    let skip = usize::from(value(args, &["filepath"]).is_none());
                    let rest: Vec<String> = pos.iter().skip(skip).cloned().collect();
                    (!rest.is_empty()).then(|| rest.join(" "))
                })
                .unwrap_or_default();
            if let Some(f) = file.filter(|f| !f.contains(SUBST) && !f.starts_with('$')) {
                let f = if f.contains(' ') {
                    format!("\"{f}\"")
                } else {
                    f
                };
                let line = format!("{f} {}", list.replace(',', " "));
                cmd::script(line.trim(), depth + 1, &mut cx.clone(), out);
            }
            Found::default()
        }
        "invoke-wmimethod" | "invoke-cimmethod" | "invoke-item" => {
            out.risk(cmd::OUT_OF_SIGHT);
            Found::default()
        }
        "invoke-expression" => {
            let given: Vec<&Tok> = args
                .iter()
                .filter(|t| param(t).is_none_or(|(p, _)| !is(&p, "command")))
                .collect();
            match given.as_slice() {
                [t] if matches!(t.kind, Kind::Str | Kind::Bare) && !t.dynamic => {
                    script(&t.val, depth + 1, &mut cx.clone(), out);
                }
                _ => out.risk(IEX),
            }
            Found::default()
        }
        "invoke-command" => {
            let remote = [
                "computername",
                "session",
                "hostname",
                "vmname",
                "containerid",
                "filepath",
                "vmid",
                "uri",
            ]
            .iter()
            .any(|p| value(args, &[*p]).is_some() || switch(args, p));
            Found {
                neutral: !remote && args.iter().any(|t| t.kind == Kind::Block),
                ..Default::default()
            }
        }
        "export-pfxcertificate" | "convertfrom-securestring" => {
            out.risk(cmd::PASSWORDS);
            Found::default()
        }
        "invoke-webrequest" | "invoke-restmethod" | "start-bitstransfer" => {
            if let Some(t) = value(args, &["outfile", "destination"]) {
                cmd::written(&t, cx, out);
            }
            Found::default()
        }
        _ => return None,
    })
}
