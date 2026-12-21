//! Commands that only read, by their arguments: `sed -n '1,20p'`, `awk '{print $1}'`,
//! `sysctl -n hw.ncpu`, `defaults read`, `git stash list`, `node --version`. Each check is
//! conservative: an argument it does not know makes the command not read-only, so it is
//! asked about as before.

/// Programs that only read and print, whatever their arguments.
const PRINTS: &[&str] = &[
    "ps",
    "lsof",
    "sw_vers",
    "od",
    "hexdump",
    "strings",
    "readlink",
    "shasum",
    "md5",
    "md5sum",
    "sha1sum",
    "sha224sum",
    "sha256sum",
    "sha384sum",
    "sha512sum",
    "b2sum",
    "cksum",
    "printenv",
    "mdls",
    "id",
    "groups",
    "uptime",
    "nproc",
    "locale",
    "getconf",
];

/// Well-known tools and the one argument that only prints their version.
const VERSIONS: &[(&str, &[&str])] = &[
    ("node", &["--version", "-v"]),
    ("npm", &["--version", "-v"]),
    ("npx", &["--version"]),
    ("yarn", &["--version", "-v"]),
    ("pnpm", &["--version", "-v"]),
    ("bun", &["--version"]),
    ("deno", &["--version", "-V"]),
    ("python", &["--version", "-V"]),
    ("pip", &["--version", "-V"]),
    ("pip3", &["--version", "-V"]),
    ("uv", &["--version", "-V"]),
    ("cargo", &["--version", "-V", "version"]),
    ("rustc", &["--version", "-V"]),
    ("rustup", &["--version", "-V"]),
    ("git", &["--version", "version"]),
    ("go", &["version"]),
    ("swift", &["--version"]),
    ("swiftc", &["--version"]),
    ("xcodebuild", &["-version"]),
    ("ffmpeg", &["-version"]),
    ("ffprobe", &["-version"]),
    ("java", &["-version", "--version"]),
    ("javac", &["-version", "--version"]),
    ("gcc", &["--version"]),
    ("clang", &["--version"]),
    ("cc", &["--version"]),
    ("make", &["--version"]),
    ("cmake", &["--version"]),
    ("ruby", &["--version"]),
    ("perl", &["--version", "-v"]),
    ("php", &["--version", "-v"]),
    ("brew", &["--version"]),
    ("docker", &["--version"]),
    ("tsc", &["--version", "-v"]),
    ("dotnet", &["--version"]),
    ("curl", &["--version", "-V"]),
    ("gh", &["--version"]),
    ("bash", &["--version"]),
    ("zsh", &["--version"]),
];

/// The command only reads and prints, by its program and arguments (beyond the plain
/// read-only programs the classifier knows).
pub(super) fn reads(prog: &str, args: &[&str]) -> bool {
    if version(prog, args) {
        return true;
    }
    match prog {
        p if PRINTS.contains(&p) => true,
        "sed" | "gsed" => sed(args),
        "awk" | "gawk" | "mawk" | "nawk" => awk(args),
        "xxd" => xxd(args),
        "sysctl" => sysctl(args),
        "defaults" => defaults(args),
        "plutil" => plutil(args),
        "ffprobe" => ffprobe(args),
        "rg" => rg(args),
        "sort" => sort(args),
        "uniq" => uniq(args),
        "file" => file(args),
        "less" | "more" => pager(args),
        "tree" => tree(args),
        "git" => git(args),
        _ => false,
    }
}

/// `node --version`, `python3 -V`, `go version`.
fn version(prog: &str, args: &[&str]) -> bool {
    let [arg] = args else {
        return false;
    };
    // `python3`, `python3.12`: one table row.
    let name = match prog.strip_prefix("python") {
        Some(v) if v.chars().all(|c| c.is_ascii_digit() || c == '.') => "python",
        _ => prog,
    };
    VERSIONS
        .iter()
        .any(|(p, forms)| *p == name && forms.contains(arg))
}

// ---- sed ----

/// `sed` without `-i`, `-f` or an option it does not know, whose scripts only print
/// ([`sed_script`]).
fn sed(args: &[&str]) -> bool {
    sed_scripts(args).is_some_and(|s| s.iter().all(|s| sed_script(s)))
}

/// The scripts of a read-only `sed` or `awk` command (its arguments that are code, not
/// files): the classifier does not read them as paths. Empty for any other command.
pub(super) fn scripts<'a>(prog: &str, args: &[&'a str]) -> Vec<&'a str> {
    if !reads(prog, args) {
        return Vec::new();
    }
    match prog {
        "sed" | "gsed" => sed_scripts(args).unwrap_or_default(),
        "awk" | "gawk" | "mawk" | "nawk" => awk_source(args).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// `sed`'s scripts, from `-e` or its first argument; `None` with an option that is not
/// read-only.
fn sed_scripts<'a>(args: &[&'a str]) -> Option<Vec<&'a str>> {
    let mut scripts: Vec<&str> = Vec::new();
    let mut positional: Vec<&str> = Vec::new();
    let mut given = false;
    let mut k = 0;
    while k < args.len() {
        let a = args[k];
        if a == "--" {
            positional.extend(&args[k + 1..]);
            break;
        }
        if let Some(e) = a.strip_prefix("--expression=") {
            scripts.push(e);
            given = true;
        } else if a == "--expression" {
            let e = args.get(k + 1)?;
            scripts.push(e);
            given = true;
            k += 1;
        } else if a.starts_with("--") {
            if !matches!(
                a,
                "--quiet"
                    | "--silent"
                    | "--regexp-extended"
                    | "--posix"
                    | "--debug"
                    | "--separate"
                    | "--unbuffered"
                    | "--null-data"
                    | "--sandbox"
            ) {
                return None;
            }
        } else if let Some(flags) = a.strip_prefix('-').filter(|f| !f.is_empty()) {
            for (i, c) in flags.char_indices() {
                match c {
                    'n' | 'E' | 'r' | 's' | 'u' | 'z' => {}
                    'e' => {
                        let rest = &flags[i + 1..];
                        if rest.is_empty() {
                            let e = args.get(k + 1)?;
                            scripts.push(e);
                            k += 1;
                        } else {
                            scripts.push(rest);
                        }
                        given = true;
                        break;
                    }
                    // `-i` edits in place, `-f` reads a script file, `-l` takes a number.
                    _ => return None,
                }
            }
        } else {
            positional.push(a);
        }
        k += 1;
    }
    if !given {
        scripts.push(positional.first()?);
    }
    Some(scripts)
}

/// A sed script whose commands only select and print: addresses, `!`, blocks, `p P l = d
/// D n N g G h H x z F q Q`, labels and branches, `y`, and `s` with the flags `g p i I m
/// M` and a number. `w`, `W`, `r`, `R`, `e`, `a`, `i`, `c`, `v`, `s///w` and `s///e` are
/// not.
fn sed_script(s: &str) -> bool {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let blank = |c: &[char], i: &mut usize| {
        while c.get(*i).is_some_and(|x| *x == ' ' || *x == '\t') {
            *i += 1;
        }
    };
    loop {
        while c
            .get(i)
            .is_some_and(|x| x.is_whitespace() || *x == ';' || *x == '}')
        {
            i += 1;
        }
        if i >= c.len() {
            return true;
        }
        if c[i] == '#' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if !sed_address(&c, &mut i) {
            return false;
        }
        blank(&c, &mut i);
        if c.get(i) == Some(&',') {
            i += 1;
            blank(&c, &mut i);
            if matches!(c.get(i), Some('+' | '~')) {
                i += 1;
            }
            if !sed_address(&c, &mut i) {
                return false;
            }
            blank(&c, &mut i);
        }
        if c.get(i) == Some(&'!') {
            i += 1;
            blank(&c, &mut i);
        }
        let Some(&cmd) = c.get(i) else {
            return false;
        };
        i += 1;
        match cmd {
            // A block's commands follow its `{` at once.
            '{' => continue,
            'p' | 'P' | 'l' | '=' | 'd' | 'D' | 'n' | 'N' | 'g' | 'G' | 'h' | 'H' | 'x' | 'z'
            | 'F' | '}' => {}
            'q' | 'Q' => {
                blank(&c, &mut i);
                while c.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            }
            ':' | 'b' | 't' | 'T' => {
                blank(&c, &mut i);
                let start = i;
                while c
                    .get(i)
                    .is_some_and(|x| *x != '\n' && *x != ';' && *x != '}')
                {
                    i += 1;
                }
                // GNU sed ends a label at a blank, BSD sed at the end of the line (a `;`
                // and a `}` included): a label with a blank or `#` in it, or a `}` after
                // it, is read as different commands by the two.
                if c[start..i].iter().any(|x| x.is_whitespace() || *x == '#')
                    || c.get(i) == Some(&'}')
                {
                    return false;
                }
            }
            'y' => {
                let Some(&d) = c.get(i) else {
                    return false;
                };
                i += 1;
                if !delimited(&c, &mut i, d) || !delimited(&c, &mut i, d) {
                    return false;
                }
            }
            's' => {
                let Some(&d) = c.get(i) else {
                    return false;
                };
                if d == '\\' || d == '\n' || d.is_whitespace() {
                    return false;
                }
                i += 1;
                if !delimited(&c, &mut i, d) || !delimited(&c, &mut i, d) {
                    return false;
                }
                while let Some(&f) = c.get(i) {
                    match f {
                        'g' | 'p' | 'i' | 'I' | 'm' | 'M' => i += 1,
                        f if f.is_ascii_digit() => i += 1,
                        ';' | '\n' | '}' | ' ' | '\t' => break,
                        // `w file` writes, `e` runs the result.
                        _ => return false,
                    }
                }
            }
            _ => return false,
        }
        blank(&c, &mut i);
        match c.get(i) {
            None | Some(';' | '\n' | '}') => {}
            Some('#') => {}
            Some(_) => return false,
        }
    }
}

/// One sed address at `c[*i]`, if there is one: a line number (`5`, `0~4`), `$`,
/// `/regex/` or `\cregexc` with its `I` and `M` flags. `false` when it does not parse.
fn sed_address(c: &[char], i: &mut usize) -> bool {
    match c.get(*i) {
        Some(d) if d.is_ascii_digit() => {
            while c.get(*i).is_some_and(|x| x.is_ascii_digit() || *x == '~') {
                *i += 1;
            }
            true
        }
        Some('$') => {
            *i += 1;
            true
        }
        Some('/') => {
            *i += 1;
            delimited(c, i, '/') && {
                while matches!(c.get(*i), Some('I' | 'M')) {
                    *i += 1;
                }
                true
            }
        }
        Some('\\') => {
            let Some(&d) = c.get(*i + 1) else {
                return false;
            };
            *i += 2;
            delimited(c, i, d) && {
                while matches!(c.get(*i), Some('I' | 'M')) {
                    *i += 1;
                }
                true
            }
        }
        _ => true,
    }
}

/// Skip to after the next `d` that no backslash escapes, with `*i` just after the opening
/// one. BSD sed reads a bracket expression whole (`[[:space:]/]` is one, `/` inside it);
/// GNU sed does not, and ends the part at the first `d`. So a bracket expression is read
/// as BSD sed reads it, and one that holds `d` anywhere, or is not closed, is refused:
/// then both end the part at the same place.
fn delimited(c: &[char], i: &mut usize, d: char) -> bool {
    while let Some(&x) = c.get(*i) {
        *i += 1;
        if x == '\\' {
            *i += 1;
        } else if x == d {
            return true;
        } else if x == '[' {
            let start = *i - 1;
            let Some(end) = bracket_end(c, start) else {
                return false;
            };
            if c[start..end].contains(&d) {
                return false;
            }
            *i = end;
        }
    }
    false
}

/// Just past the `]` that closes the bracket expression opening at `c[start]`, as BSD
/// sed's `compile_ccl` finds it: a `^` and a `]` right after the `[` are part of it, and
/// `[:class:]`, `[.coll.]` and `[=equiv=]` inside it run to their own `:]`, `.]`, `=]`.
/// `None` when it is not closed.
fn bracket_end(c: &[char], start: usize) -> Option<usize> {
    let mut s = start + 1;
    if c.get(s) == Some(&'^') {
        s += 1;
    }
    if c.get(s) == Some(&']') {
        s += 1;
    }
    loop {
        match *c.get(s)? {
            ']' => return Some(s + 1),
            '[' if matches!(c.get(s + 1), Some('.' | ':' | '=')) => {
                let kind = c[s + 1];
                // The first `]` after the class's first character with `kind` before it.
                let mut p = s + 3;
                while !(*c.get(p)? == ']' && c[p - 1] == kind) {
                    p += 1;
                }
                s = p + 1;
            }
            _ => s += 1,
        }
    }
}

// ---- awk ----

/// `awk` with `-F` and `-v` only, and a program that runs nothing and writes nothing
/// ([`awk_program`]). `-f` (a program file) and the other options are not read-only.
fn awk(args: &[&str]) -> bool {
    awk_source(args).is_some_and(awk_program)
}

/// `awk`'s program; `None` with an option other than `-F` and `-v`.
fn awk_source<'a>(args: &[&'a str]) -> Option<&'a str> {
    let mut k = 0;
    while let Some(a) = args.get(k) {
        match *a {
            "--" => return args.get(k + 1).copied(),
            "-F" | "-v" => k += 2,
            a if (a.starts_with("-F") || a.starts_with("-v")) && a.len() > 2 => k += 1,
            a if a.starts_with('-') && a.len() > 1 => return None,
            p => return Some(p),
        }
    }
    None
}

/// An awk program that runs nothing, writes nothing and opens no file of its own. It is
/// read as raw text, since a regex taken for a division (`x = /[(]/`) or the like would
/// throw off any reading of strings and parentheses: no `system`, `getline`, `ARGV`,
/// `ARGC` or `@` anywhere, no `|` but `||`, and no `>` after the first `{` (an action,
/// where it may redirect; before it, in a pattern, `>` compares).
fn awk_program(p: &str) -> bool {
    if ["system", "getline", "ARGV", "ARGC", "@", "|&"]
        .iter()
        .any(|w| p.contains(w))
    {
        return false;
    }
    let action = p.find('{').unwrap_or(p.len());
    let actions = &p[action..];
    !actions.contains('>') && actions.split("||").all(|s| !s.contains('|'))
}

/// The string literals of an awk program that read as paths (`"/etc/x"`, `"~/.ssh/x"`,
/// `"C:/Users/x"`): the classifier checks them as it checks the command's arguments.
pub(super) fn awk_paths<'a>(prog: &str, args: &[&'a str]) -> Vec<&'a str> {
    if !matches!(prog, "awk" | "gawk" | "mawk" | "nawk") {
        return Vec::new();
    }
    let Some(p) = awk_source(args) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut rest = p;
    while let Some(open) = rest.find('"') {
        let body = &rest[open + 1..];
        let mut end = body.len();
        let mut esc = false;
        for (k, ch) in body.char_indices() {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                end = k;
                break;
            }
        }
        let lit = &body[..end];
        let b = lit.as_bytes();
        let drive = b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\');
        if lit.starts_with('/') || lit.starts_with('~') || drive {
            out.push(lit);
        }
        rest = body.get(end + 1..).unwrap_or("");
    }
    out
}

// ---- the others ----

/// `rg` without `--pre` (which runs a program on every file it searches, `--pre-glob`
/// with it) or `--hostname-bin` (which runs one for hyperlinks).
fn rg(args: &[&str]) -> bool {
    !args
        .iter()
        .any(|a| a.starts_with("--pre") || a.starts_with("--hostname-bin"))
}

/// `xxd` dumping one file: options it lists, never `-r` (xxd takes `--x` as `-x` and any
/// word starting `-r` as `-revert`), a value only as the next word, and no second file
/// (which it writes).
fn xxd(args: &[&str]) -> bool {
    const FLAGS: &[&str] = &[
        "-a",
        "-autoskip",
        "-b",
        "-bits",
        "-C",
        "-capitalize",
        "-d",
        "-e",
        "-E",
        "-EBCDIC",
        "-i",
        "-include",
        "-p",
        "-ps",
        "-postscript",
        "-plain",
        "-u",
        "-uppercase",
        "-v",
        "-version",
        "-h",
        "-help",
    ];
    const VALUED: &[&str] = &[
        "-c",
        "-cols",
        "-g",
        "-groupsize",
        "-l",
        "-len",
        "-s",
        "-seek",
        "-o",
        "-offset",
        "-n",
        "-name",
    ];
    let mut files = 0;
    let mut k = 0;
    while let Some(&a) = args.get(k) {
        k += 1;
        if a == "--" {
            files += args.len() - k;
            break;
        }
        let o = match a.strip_prefix('-') {
            Some(rest) if rest.starts_with('-') && rest.len() > 1 => rest,
            _ => a,
        };
        if !o.starts_with('-') || o == "-" {
            files += 1;
        } else if o.starts_with("-r") {
            return false;
        } else if VALUED.contains(&o) {
            if args.get(k).is_none() {
                return false;
            }
            k += 1;
        } else if !FLAGS.contains(&o) {
            return false;
        }
    }
    files <= 1
}

/// `sort` printing what it sorts: short options it lists (bundled or not), long ones as
/// written. Never `-o`/`--output` (writes), `-T` (writes temporary files where it says),
/// `--compress-program` (runs a program), `--files0-from` or anything else.
fn sort(args: &[&str]) -> bool {
    const FLAGS: &str = "bdfghiMnRrsuVzcCm";
    const VALUED: &str = "ktS";
    const LONG: &[&str] = &[
        "--ignore-leading-blanks",
        "--dictionary-order",
        "--ignore-case",
        "--general-numeric-sort",
        "--human-numeric-sort",
        "--ignore-nonprinting",
        "--month-sort",
        "--numeric-sort",
        "--random-sort",
        "--reverse",
        "--version-sort",
        "--stable",
        "--unique",
        "--zero-terminated",
        "--check",
        "--merge",
        "--debug",
    ];
    const LONG_VALUED: &[&str] = &[
        "--key",
        "--field-separator",
        "--buffer-size",
        "--sort",
        "--parallel",
    ];
    getopt(args, FLAGS, VALUED, LONG, LONG_VALUED).is_some()
}

/// `uniq` printing: options it lists, and at most one file (a second is where it writes).
fn uniq(args: &[&str]) -> bool {
    const LONG: &[&str] = &[
        "--count",
        "--repeated",
        "--unique",
        "--ignore-case",
        "--zero-terminated",
        "--all-repeated",
        "--group",
    ];
    const LONG_VALUED: &[&str] = &[
        "--skip-fields",
        "--skip-chars",
        "--check-chars",
        "--all-repeated",
        "--group",
    ];
    getopt(args, "cdDuiz", "fsw", LONG, LONG_VALUED)
        .is_some_and(|p| p.len() <= 1 && p.iter().all(|w| !w.starts_with('+')))
}

/// `file` without `-C` (`--compile`), which writes a compiled magic file.
fn file(args: &[&str]) -> bool {
    !args.iter().any(|a| {
        abbreviates(a, "--compile")
            || (a.starts_with('-') && !a.starts_with("--") && a.contains('C'))
    })
}

/// `less` and `more` showing files: no `-o`/`-O` (copies what it shows to a file), no
/// `+command` run at the start, no `-k` key file, and long options only as listed.
fn pager(args: &[&str]) -> bool {
    args.iter().all(|a| {
        if a.starts_with('+') {
            return false;
        }
        if a.starts_with("--") {
            return matches!(
                *a,
                "--" | "--RAW-CONTROL-CHARS"
                    | "--raw-control-chars"
                    | "--LINE-NUMBERS"
                    | "--line-numbers"
                    | "--chop-long-lines"
                    | "--quit-if-one-screen"
                    | "--no-init"
                    | "--ignore-case"
                    | "--IGNORE-CASE"
                    | "--squeeze-blank-lines"
            );
        }
        !(a.starts_with('-') && a.contains(['o', 'O', 'k']))
    })
}

/// A command's words that are not options, when every option is known: short ones from
/// `flags` (bundled), or from `valued` with their value (the rest of the word, or the next
/// one); long ones as written, those of `long_valued` with `=value` or the next word.
/// `None` for an option it does not know, an abbreviation included.
fn getopt<'a>(
    args: &[&'a str],
    flags: &str,
    valued: &str,
    long: &[&str],
    long_valued: &[&str],
) -> Option<Vec<&'a str>> {
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&a) = args.get(k) {
        k += 1;
        if a == "--" {
            out.extend(&args[k..]);
            break;
        }
        if a.starts_with("--") {
            let name = a.split('=').next().unwrap_or(a);
            if long.contains(&a) {
            } else if long_valued.contains(&name) {
                if !a.contains('=') {
                    args.get(k)?;
                    k += 1;
                }
            } else {
                return None;
            }
        } else if a.len() > 1 && a.starts_with('-') {
            for (i, c) in a.char_indices().skip(1) {
                if valued.contains(c) {
                    if i + 1 == a.len() {
                        args.get(k)?;
                        k += 1;
                    }
                    break;
                }
                if !flags.contains(c) {
                    return None;
                }
            }
        } else {
            out.push(a);
        }
    }
    Some(out)
}

/// `tree` printing a listing: options it lists, those that take a value written alone
/// (`-L 2`; tree takes the next word whatever the bundle). Never `-o` (writes a file),
/// `-R` (writes one in every folder), `--fromfile` or anything else.
fn tree(args: &[&str]) -> bool {
    const FLAGS: &str = "adlfxpsugDFqNQvtrcACSnhJXi";
    const VALUED: &[&str] = &[
        "-L",
        "-P",
        "-I",
        "-H",
        "-T",
        "--charset",
        "--filelimit",
        "--sort",
        "--timefmt",
    ];
    const LONG: &[&str] = &[
        "--dirsfirst",
        "--noreport",
        "--gitignore",
        "--prune",
        "--du",
        "--si",
        "--ignore-case",
        "--matchdirs",
        "--inodes",
        "--device",
        "--nolinks",
        "--metafirst",
        "--version",
        "--help",
    ];
    let mut k = 0;
    while let Some(&a) = args.get(k) {
        k += 1;
        if a == "--" {
            break;
        }
        if VALUED.contains(&a) {
            k += 1;
        } else if a.starts_with("--") {
            let name = a.split('=').next().unwrap_or(a);
            if !(LONG.contains(&a) || (a.contains('=') && VALUED.contains(&name))) {
                return false;
            }
        } else if a.len() > 1 && a.starts_with('-') && !a[1..].chars().all(|c| FLAGS.contains(c)) {
            return false;
        }
    }
    k <= args.len()
}

/// `sysctl` reading: names and the options that only print, never `-w`, `-p` or
/// `name=value`.
fn sysctl(args: &[&str]) -> bool {
    args.iter().all(|a| match a.strip_prefix('-') {
        Some(flags) => !flags.is_empty() && flags.chars().all(|c| "aAbdehnNoqxX".contains(c)),
        None => !a.contains('='),
    })
}

/// `defaults read`, `read-type`, `domains` and `find`, for this host or another.
fn defaults(args: &[&str]) -> bool {
    let mut a = args;
    loop {
        match a {
            ["-currentHost", rest @ ..] => a = rest,
            ["-host", _, rest @ ..] => a = rest,
            _ => break,
        }
    }
    matches!(
        a.first(),
        Some(&("read" | "read-type" | "domains" | "find"))
    )
}

/// `plutil -p` and `plutil -lint`.
fn plutil(args: &[&str]) -> bool {
    args.iter().any(|a| matches!(*a, "-p" | "-lint"))
        && args
            .iter()
            .all(|a| !a.starts_with('-') || matches!(*a, "-p" | "-lint" | "-s" | "--"))
}

/// `ffprobe` showing what is in files: every option one that only chooses what is shown
/// and how, and every input a plain file path. No `-f` (`-f lavfi` builds a filter graph
/// that can write files), no protocol or URL (`async:rtmp:…`, `concat:a|b`): an input with
/// `:` (but a Windows drive's) or `=` is not a plain path. Any other option is refused.
fn ffprobe(args: &[&str]) -> bool {
    const FLAGS: &[&str] = &[
        "-show_format",
        "-show_streams",
        "-show_packets",
        "-show_frames",
        "-show_chapters",
        "-show_programs",
        "-show_stream_groups",
        "-show_error",
        "-show_data",
        "-show_private_data",
        "-show_versions",
        "-show_program_version",
        "-show_library_versions",
        "-show_pixel_formats",
        "-count_frames",
        "-count_packets",
        "-pretty",
        "-unit",
        "-prefix",
        "-byte_binary_prefix",
        "-sexagesimal",
        "-hide_banner",
        "-bitexact",
    ];
    const VALUED: &[&str] = &[
        "-v",
        "-loglevel",
        "-of",
        "-print_format",
        "-output_format",
        "-select_streams",
        "-show_entries",
        "-read_intervals",
        "-show_data_hash",
        "-show_log",
        "-show_optional_fields",
        "-probesize",
        "-analyzeduration",
    ];
    let plain = |a: &str| {
        let drive = a.len() > 2
            && a.as_bytes()[0].is_ascii_alphabetic()
            && a[1..].starts_with(':')
            && a[2..].starts_with(['\\', '/']);
        let rest = if drive { &a[2..] } else { a };
        !a.is_empty() && !a.starts_with('-') && !rest.contains([':', '='])
    };
    let mut inputs = 0;
    let mut k = 0;
    while let Some(&a) = args.get(k) {
        k += 1;
        if FLAGS.contains(&a) {
        } else if VALUED.contains(&a) {
            if args.get(k).is_none() {
                return false;
            }
            k += 1;
        } else if a == "-i" || !a.starts_with('-') {
            let input = if a == "-i" {
                k += 1;
                args.get(k - 1).copied()
            } else {
                Some(a)
            };
            if !input.is_some_and(plain) {
                return false;
            }
            inputs += 1;
        } else {
            return false;
        }
    }
    inputs > 0
}

/// git's global options that change nothing (`-C <dir>`, `--no-pager`, `-P`), then its
/// subcommand and the rest. `None` when an option is one this does not know (`-c`, which
/// can set a program git runs).
pub(super) fn git_sub<'a, 'b>(args: &'b [&'a str]) -> Option<(&'a str, &'b [&'a str])> {
    let mut a = args;
    loop {
        match a {
            ["-C", _, rest @ ..] => a = rest,
            [
                "--no-pager"
                | "-P"
                | "--no-optional-locks"
                | "--literal-pathspecs"
                | "--no-replace-objects",
                rest @ ..,
            ] => a = rest,
            [first, rest @ ..] if !first.starts_with('-') => return Some((*first, rest)),
            ["--version", rest @ ..] => return Some(("--version", rest)),
            _ => return None,
        }
    }
}

/// `word` (up to its `=`) is `long` or a start of it that names more than `--` and one
/// letter less: what a getopt_long or git option parser may take as `long`.
fn abbreviates(word: &str, long: &str) -> bool {
    let name = word.split('=').next().unwrap_or(word);
    name.len() > 2 && name.starts_with("--") && long.starts_with(name)
}

/// `git tag -n`, `-n5`: how many lines of each note to list.
fn is_lines(w: &str) -> bool {
    w.strip_prefix("-n")
        .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
}

/// The words of a command that are not options, when every option is one of `flags`
/// (exactly as written) or of `valued`, which take the next word or `=value`
/// (`--sort=x`, `--sort x`, `-f x`). `None` for any other option: a bundle of short
/// options, an abbreviation, an attached value.
fn options<'a>(words: &[&'a str], flags: &[&str], valued: &[&str]) -> Option<Vec<&'a str>> {
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&w) = words.get(k) {
        k += 1;
        if w == "--" {
            out.extend(&words[k..]);
            break;
        }
        if !w.starts_with('-') || w == "-" {
            out.push(w);
        } else if flags.contains(&w) {
        } else if valued.contains(&w) {
            words.get(k)?;
            k += 1;
        } else if w
            .split_once('=')
            .is_some_and(|(name, _)| name.starts_with("--") && valued.contains(&name))
        {
        } else {
            return None;
        }
    }
    Some(out)
}

/// git subcommands that only read.
pub(super) fn git(args: &[&str]) -> bool {
    const SUBS: &[&str] = &[
        "status",
        "log",
        "diff",
        "show",
        "rev-parse",
        "ls-files",
        "blame",
        "describe",
        "shortlog",
        "grep",
        "rev-list",
        "cat-file",
        "ls-tree",
        "merge-base",
        "for-each-ref",
        "show-ref",
        "count-objects",
        "check-ignore",
        "name-rev",
        "whatchanged",
        "version",
        "--version",
    ];
    let Some((sub, rest)) = git_sub(args) else {
        return false;
    };
    // `--output=<file>` writes; `grep -O` opens the files in a program. git takes a long
    // option by any unique start (`--outp=x`, `--open`) and short options bundled
    // (`-iOsh`), so each is refused in every spelling.
    if rest.iter().any(|w| {
        abbreviates(w, "--output")
            || w.starts_with("--output")
            || (sub == "grep"
                && (abbreviates(w, "--open-files-in-pager")
                    || (w.starts_with('-') && !w.starts_with("--") && w.contains('O'))))
    }) {
        return false;
    }
    let has = |ws: &[&str]| rest.iter().any(|w| ws.contains(w));
    match sub {
        s if SUBS.contains(&s) => true,
        // Listing only: every option one that lists, and a name only after `--list` or
        // a filter (`git branch x` creates `x`).
        "branch" => {
            const FILTERS: &[&str] = &[
                "--contains",
                "--no-contains",
                "--merged",
                "--no-merged",
                "--points-at",
            ];
            let mut valued = vec!["--sort", "--format", "--abbrev", "--color", "--column"];
            valued.extend(FILTERS);
            options(
                rest,
                &[
                    "-a",
                    "--all",
                    "-r",
                    "--remotes",
                    "-l",
                    "--list",
                    "-v",
                    "-vv",
                    "--verbose",
                    "--show-current",
                    "-i",
                    "--ignore-case",
                    "--color",
                    "--no-color",
                    "--column",
                    "--no-column",
                    "--no-abbrev",
                    "--omit-empty",
                    "-q",
                    "--quiet",
                ],
                &valued,
            )
            .is_some_and(|p| {
                p.is_empty()
                    || has(&["-l", "--list"])
                    || rest
                        .iter()
                        .any(|w| FILTERS.contains(&w.split('=').next().unwrap_or(w)))
            })
        }
        "remote" => matches!(rest, [] | ["-v" | "--verbose"]),
        "stash" => matches!(rest.first(), Some(&("list" | "show"))),
        "worktree" => rest.first() == Some(&"list"),
        "reflog" => {
            rest.first()
                .is_none_or(|w| *w == "show" || w.starts_with('-'))
                && !has(&["expire", "delete", "drop"])
        }
        // Listing only: every option one that lists, and a pattern only after `--list`.
        "tag" => {
            let lines: Vec<&str> = rest.iter().copied().filter(|w| !is_lines(w)).collect();
            options(
                &lines,
                &[
                    "-l",
                    "--list",
                    "-i",
                    "--ignore-case",
                    "--column",
                    "--no-column",
                    "--color",
                    "--no-color",
                    "--omit-empty",
                ],
                &[
                    "--sort",
                    "--format",
                    "--contains",
                    "--no-contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                    "--column",
                    "--color",
                ],
            )
            .is_some_and(|p| p.is_empty() || has(&["-l", "--list"]))
        }
        // Reading only: `get`, `list` or a `--get…`/`--list` mode, and no option this
        // does not know (`--unset`, `--add`, `-e` and each start of them).
        "config" => {
            let (sub, opts) = match rest.first() {
                Some(&("get" | "list")) => (true, &rest[1..]),
                _ => (false, rest),
            };
            const MODES: &[&str] = &[
                "--get",
                "--get-all",
                "--get-regexp",
                "--get-urlmatch",
                "--get-color",
                "--get-colorbool",
                "--list",
                "-l",
            ];
            let mut flags = MODES.to_vec();
            flags.extend([
                "--global",
                "--system",
                "--local",
                "--worktree",
                "--show-origin",
                "--show-scope",
                "--name-only",
                "-z",
                "--null",
                "--bool",
                "--int",
                "--bool-or-int",
                "--path",
                "--expiry-date",
                "--no-type",
                "--includes",
                "--no-includes",
                "--all",
                "--regexp",
                "--fixed-value",
            ]);
            options(
                opts,
                &flags,
                &[
                    "-f",
                    "--file",
                    "--blob",
                    "--type",
                    "--default",
                    "--value",
                    "--url",
                ],
            )
            .is_some()
                && (sub || has(MODES))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sed_scripts_that_only_print() {
        for s in [
            "1,20p",
            "/start/,/end/p",
            "s/foo/bar/g",
            "s|a/b|c|2p",
            "$!d; 5q",
            "/x/{s/a/b/;p}",
            "y/abc/xyz/",
            "\\,x,p",
            "0~4p",
            "/a/I,+3p",
            ":a;N;$!ba;s/\\n/ /g",
            "# note\n3p",
            "s/[[:space:]]/_/g",
            "/[[:digit:]]\\{3\\}/p",
            "s/[]a]/x/",
            "s/[^]a]/x/g",
            "s/a/[x]/",
            "s/[\\]x/y/",
        ] {
            assert!(sed_script(s), "{s}");
        }
        for s in [
            "w out",
            "1w out",
            "s/a/b/w out",
            "s/a/b/e",
            "1e date",
            "r /etc/passwd",
            "a\\text",
            "1i x",
            "c x",
            "s/[/]/x/w out",
            "s/[[:space:]/]/g;/w /tmp/pwned",
            "s/[[:space:]/]/g;/w ./build.rs",
            "/[[:alpha:]/]/p;w out",
            "s/[[.-.]/]/x/",
            "s/[[=a=]/]/x/",
            "s/[[:space:]",
            "s/[a/x/",
            "s]a[x]]b]",
            "s:[[:alpha:]]:x:",
            ":a w out.txt",
            "b end w out.txt",
            "t x\tw out",
            ":a#x\nw out",
            "/x/{b end};w out;}",
            "p x",
            "s/a/b",
            "s\\a\\b\\",
        ] {
            assert!(!sed_script(s), "{s}");
        }
        assert!(sed(&["-n", "1,5p", "a.txt"]));
        assert!(sed(&["-ne", "1p", "-e", "$p", "a.txt"]));
        assert!(sed(&["--expression=3p", "-n", "a"]));
        assert!(!sed(&["-i", "s/a/b/", "a"]));
        assert!(!sed(&["-i.bak", "s/a/b/", "a"]));
        assert!(!sed(&["-ni", "1p", "a"]));
        assert!(!sed(&["-f", "x.sed", "a"]));
        assert!(!sed(&["--in-place", "s/a/b/", "a"]));
        assert!(!sed(&[]));
    }

    #[test]
    fn awk_programs_that_only_print() {
        for p in [
            "{print $1}",
            "$3 > 100 {print $1}",
            "$3 > 5 && /x|y/ {print $1}",
            "/foo|bar/ {n++} END {print n}",
            "NR==1 || /x/",
            "{ if (a || b) print $1 }",
            "{ x = a / 2; print x }",
            "$1 > 3\n$2 > 4",
        ] {
            assert!(awk_program(p), "{p}");
        }
        for p in [
            "{system(\"rm x\")}",
            "{print > \"out\"}",
            "{print >> \"out\"}",
            "{print | \"sh\"}",
            "{ \"date\" | getline d }",
            "{ print |& \"cmd\" }",
            "@load \"x\"",
            "{ x = a / 2; print x > \"f\" }",
            "{ x = /[(]/; print \"pwn\" > \"/tmp/awkpwn\" }",
            "{ x = /\"/; print \"pwn\" > \"/tmp/f\"; y = /\"/ }",
            "{ if ($2 > 3) print $1 }",
            "{ s = \"a > b | c\"; print s }",
            "{ while ((getline line < \"f\") > 0) n++ }",
            "BEGIN{while((getline l < \"/x/.ssh/id_rsa\")>0) print l}",
            "(getline l < \"f\") > 0",
            "BEGIN { ARGV[1] = \"/etc/passwd\"; ARGC = 2 } { print }",
            "{ print ||| \"sh\" }",
            "{ x = \"}\"; print > \"f\" }",
        ] {
            assert!(!awk_program(p), "{p}");
        }
        assert!(awk(&["-F:", "{print $1}", "a"]));
        assert!(awk(&["-v", "n=1", "{print n}"]));
        assert!(!awk(&["-f", "prog.awk", "a"]));
        assert!(!awk(&["-i", "inplace", "{print}", "a"]));
    }

    #[test]
    fn awk_strings_that_read_as_paths_are_checked_as_paths() {
        let prog = r#"BEGIN{getline a < "/etc/x"; getline b < "~/.ssh/k"; getline c < "C:/Users/me/.ssh/k"; getline d < "C:\Users\me\.netrc"; getline e < "rel/f"; print "x"}"#;
        assert_eq!(
            awk_paths("awk", &[prog]),
            [
                "/etc/x",
                "~/.ssh/k",
                "C:/Users/me/.ssh/k",
                r"C:\Users\me\.netrc"
            ]
        );
        assert!(awk_paths("sed", &[prog]).is_empty());
    }

    #[test]
    fn the_others_read_only_as_listed() {
        assert!(reads("xxd", &["a.bin"]));
        assert!(reads("xxd", &["-l", "64", "a.bin"]));
        assert!(!reads("xxd", &["-r", "a.hex", "a.bin"]));
        assert!(!reads("xxd", &["a.bin", "a.hex"]));
        assert!(reads("xxd", &["-c", "8", "-g", "1", "a.bin"]));
        assert!(reads("xxd", &["-ps", "a.bin"]));
        for a in [
            &["--revert", "a.hex", "a.bin"][..],
            &["--r", "a.hex", "a.bin"],
            &["-revert", "a.hex", "a.bin"],
            &["-c8", "a.bin"],
            &["-X", "a.bin"],
            &["a.bin", "-", "x"],
            &["--", "a.bin", "b.bin"],
        ] {
            assert!(!reads("xxd", a), "{a:?}");
        }
        assert!(reads("sort", &["-rn", "a.txt"]));
        assert!(reads("sort", &["-t", ",", "-k", "2,2n", "a.csv"]));
        assert!(reads("sort", &["-k2", "--numeric-sort", "a.txt"]));
        assert!(reads("sort", &["--key=2", "-u", "a.txt"]));
        for a in [
            &["-o", "a.txt", "a.txt"][..],
            &["-ro", "out", "a.txt"],
            &["-ro"],
            &["--output=x", "a.txt"],
            &["--o=x", "a.txt"],
            &["--out", "x", "a.txt"],
            &["-T", "/tmp", "a.txt"],
            &["--compress-program=sh", "a.txt"],
            &["--files0-from=x"],
        ] {
            assert!(!reads("sort", a), "{a:?}");
        }
        assert!(reads("uniq", &["-c", "a.txt"]));
        assert!(reads("uniq", &["-f", "1", "--count"]));
        assert!(!reads("uniq", &["a.txt", "b.txt"]));
        assert!(!reads("uniq", &["-c", "a.txt", "b.txt"]));
        assert!(!reads("uniq", &["--coun", "a.txt"]));
        assert!(reads("file", &["-b", "a.bin"]));
        assert!(!reads("file", &["-C", "-m", "x.magic"]));
        assert!(!reads("file", &["-bC", "-m", "x.magic"]));
        assert!(!reads("file", &["--comp", "-m", "x.magic"]));
        assert!(reads("less", &["-R", "a.log"]));
        assert!(reads("more", &["a.log"]));
        assert!(!reads("less", &["-o", "copy.txt", "a.log"]));
        assert!(!reads("less", &["-Ocopy.txt", "a.log"]));
        assert!(!reads("less", &["+!sh", "a.log"]));
        assert!(!reads("less", &["--log-file=x", "a.log"]));
        assert!(reads("tree", &["-L", "2", "-a", "src"]));
        assert!(reads("tree", &["-I", "target|node_modules", "--dirsfirst"]));
        for a in [
            &["-o", "out.txt"][..],
            &["-ao", "out.txt"],
            &["-R", "-H", "x"],
            &["-aL", "2"],
            &["--fromfile", "x"],
            &["--output=x"],
        ] {
            assert!(!reads("tree", a), "{a:?}");
        }
        assert!(reads("sysctl", &["-n", "hw.ncpu"]));
        assert!(reads("sysctl", &["-a"]));
        assert!(!reads("sysctl", &["-w", "kern.maxfiles=1"]));
        assert!(!reads("sysctl", &["kern.maxfiles=1"]));
        assert!(!reads("sysctl", &["-p"]));
        assert!(reads("defaults", &["read", "com.apple.dock"]));
        assert!(reads("defaults", &["-currentHost", "read"]));
        assert!(!reads("defaults", &["write", "x", "y", "1"]));
        assert!(!reads("defaults", &["delete", "x"]));
        assert!(reads("plutil", &["-p", "Info.plist"]));
        assert!(!reads("plutil", &["-convert", "json", "Info.plist"]));
        assert!(!reads("plutil", &["-p", "-o", "x", "a"]));
        assert!(reads(
            "ffprobe",
            &["-v", "error", "-select_streams", "v:0", "a.mp4"]
        ));
        assert!(!reads("ffprobe", &["https://example.com/a.mp4"]));
        assert!(!reads("ffprobe", &["rtmp:host/x"]));
        assert!(!reads("ffprobe", &["-report", "a.mp4"]));
        assert!(reads(
            "ffprobe",
            &["-v", "error", "-show_format", "-of", "json=c=1", "clip.mp4"]
        ));
        assert!(reads(
            "ffprobe",
            &["-i", r"C:\clips\a.mp4", "-show_streams"]
        ));
        for a in [
            &[
                "-f",
                "lavfi",
                "-i",
                "sine,ametadata=mode=print:file=/tmp/ffpwn",
            ][..],
            &["async:rtmp:host/x"],
            &["concat:a.mp4|b.mp4"],
            &["file:a.mp4"],
            &["-i", "subfile,,start,0,end,9,,:a.iso"],
            &["a=b.mp4"],
            &["-o", "out.json", "a.mp4"],
            &["-dump_attachment", "t:0", "a.mkv"],
            &["-v"],
            &["-show_format"],
            &["-"],
        ] {
            assert!(!reads("ffprobe", a), "{a:?}");
        }
        assert!(reads("rg", &["-n", "foo", "src"]));
        assert!(!reads("rg", &["--pre", "/bin/rm", "-l", "."]));
        assert!(!reads("rg", &["--pre=sh", "x"]));
        assert!(!reads("rg", &["--pre-glob", "*.pdf", "--pre", "x", "y"]));
        assert!(!reads("rg", &["--hostname-bin=sh", "x"]));
        assert!(reads("python3.12", &["--version"]));
        assert!(reads("node", &["-v"]));
        assert!(!reads("python3", &["-v"]));
        assert!(!reads("node", &["--version", "x.js"]));
        assert!(!reads("ruby", &["-v"]));
        assert!(reads("go", &["version"]));
        assert!(!reads("go", &["build"]));
    }

    #[test]
    fn git_reads_and_writes() {
        for a in [
            &["-C", "sub", "status"][..],
            &["--no-pager", "log", "-5"],
            &["stash", "list"],
            &["tag"],
            &["tag", "-l", "v*"],
            &["tag", "-n"],
            &["config", "--get", "user.name"],
            &["config", "--list"],
            &["config", "get", "user.name"],
            &["reflog"],
            &["reflog", "-5"],
            &["worktree", "list"],
            &["--version"],
            &["-P", "diff"],
            &["grep", "foo"],
            &["branch"],
            &["branch", "-a"],
            &["branch", "-vv"],
            &["branch", "--show-current"],
            &["branch", "--list", "feat/*"],
            &["branch", "--merged", "main"],
            &["branch", "--contains", "HEAD", "-r"],
            &[
                "branch",
                "--sort=-committerdate",
                "--format=%(refname:short)",
            ],
            &["reflog", "show", "main"],
            &["grep", "-n", "--or", "-e", "a", "-e", "b"],
            &["remote", "-v"],
            &["remote"],
            &["tag", "-n5"],
            &["tag", "--sort=-v:refname", "-l", "v*"],
            &["tag", "--contains", "HEAD"],
            &["config", "--global", "--get", "user.email"],
            &["config", "-f", ".gitmodules", "--list"],
            &["config", "--type=bool", "--get", "core.bare"],
        ] {
            assert!(git(a), "{a:?}");
        }
        for a in [
            &["stash"][..],
            &["stash", "pop"],
            &["tag", "v1"],
            &["tag", "-d", "v1"],
            &["tag", "-a", "v1", "-m", "x"],
            &["config", "user.name", "x"],
            &["config", "--unset", "user.name"],
            &["config", "--get", "x", "--add"],
            &["reflog", "expire", "--all"],
            &["reflog", "delete", "x"],
            &["worktree", "add", "x"],
            &["-c", "core.pager=sh", "log"],
            &["diff", "--output=x.patch"],
            &["grep", "-Ovim", "x"],
            &["grep", "-iO'touch pwned;'", "hello"],
            &["grep", "-nOsh", "x"],
            &["grep", "--open=sh", "hello"],
            &["grep", "--op", "x"],
            &["grep", "--open-files-in-pager=vim", "x"],
            &["diff", "--outp=x.patch"],
            &["log", "--out", "x"],
            &["remote", "-v", "add", "x", "https://example.com/x"],
            &["remote", "add", "x", "y"],
            &["tag", "-l", "--anno", "v1"],
            &["tag", "-fa", "v1"],
            &["tag", "-n", "v1"],
            &["tag", "--del", "v1"],
            &["config", "--get", "x", "--ad", "y"],
            &["config", "--unset-a", "x"],
            &["config", "--rep", "x", "y"],
            &["config", "-le"],
            &["config", "get", "x", "--edit"],
            &["branch", "new-branch"],
            &["branch", "-M", "main"],
            &["branch", "-c", "a", "b"],
            &["branch", "-C", "a", "b"],
            &["branch", "--set-upstream-to=origin/x"],
            &["branch", "-u", "origin/x"],
            &["branch", "--edit-description"],
            &["branch", "--edit"],
            &["branch", "-dr", "origin/x"],
            &["branch", "-a", "x"],
            &["branch", "-v", "--delete", "x"],
            &["reflog", "-5", "expire"],
            &["reflog", "--all", "delete", "x"],
            &["commit"],
            &["-C"],
        ] {
            assert!(!git(a), "{a:?}");
        }
    }
}
