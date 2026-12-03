//! Syntax highlighting of code blocks, shared by the apps: the egui app draws the tokens
//! itself and the bridge sends them to the Mac app as `Span.c`.
//!
//! The classes are those of `[syntax]` in `tokens.toml`. Only blocks of at most
//! [`MAX_LINES`] lines are highlighted; an unknown language is plain. Whether a block is
//! coloured at all (finished, not in low-memory mode) is the app's choice.
//!
//! The lexer is table-driven and has no regex engine: one pass over the bytes, with a table
//! of keywords, types, comments and quotes for each family of languages (Rust, C and C++,
//! Java and its kin, JS/TS, Python, Go, SQL) and small scanners of their own for shell,
//! JSON, TOML, YAML, HTML/XML, CSS and diff. It finds what a reader looks for (keywords,
//! strings, comments, numbers, types, calls) and does not parse; a construct it does not
//! know stays plain. A 400-line block takes some tens of microseconds in a release build.
//!
//! `tests/fixtures/ui/highlight.json` holds vectors the Rust, bridge and Swift tests share.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// A class of highlighted code, a key of `[syntax]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Plain,
    Keyword,
    String,
    Number,
    Type,
    Func,
    Comment,
    Punct,
}

impl Class {
    /// Every class, in the order of the token file.
    pub const ALL: [Class; 8] = [
        Class::Plain,
        Class::Keyword,
        Class::String,
        Class::Number,
        Class::Type,
        Class::Func,
        Class::Comment,
        Class::Punct,
    ];

    /// Its key in `[syntax]`: `plain`, `keyword`, ...
    pub fn name(self) -> &'static str {
        match self {
            Class::Plain => "plain",
            Class::Keyword => "keyword",
            Class::String => "string",
            Class::Number => "number",
            Class::Type => "type",
            Class::Func => "func",
            Class::Comment => "comment",
            Class::Punct => "punct",
        }
    }

    /// The class named `name` in `[syntax]`.
    pub fn from_name(name: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// A run of code of one class: bytes `start..end` of the code, on character boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub class: Class,
}

/// Blocks longer than this are not highlighted.
pub const MAX_LINES: usize = 400;

/// The tokens of `code` in the fence language `lang` (`rust`, `py`, `ts`, ...), in order,
/// covering it whole without overlapping; neighbours differ in class. Empty code has none;
/// an unknown language or a block of more than [`MAX_LINES`] lines is one plain token.
pub fn highlight(lang: &str, code: &str) -> Vec<Token> {
    if code.is_empty() {
        return Vec::new();
    }
    let lexer = match canonical(lang).map(lexer) {
        Some(l) if line_count(code) <= MAX_LINES => l,
        _ => {
            return vec![Token {
                start: 0,
                end: code.len(),
                class: Class::Plain,
            }];
        }
    };
    let mut out = Out::default();
    let s = code.as_bytes();
    match lexer {
        Lexer::Code(spec) => lex_code(s, spec, &mut out),
        Lexer::Shell => lex_shell(s, &mut out),
        Lexer::Json => lex_json(s, &mut out),
        Lexer::Toml => lex_config(s, false, &mut out),
        Lexer::Yaml => lex_config(s, true, &mut out),
        Lexer::Markup => lex_markup(s, &mut out),
        Lexer::Css => lex_css(s, &mut out),
        Lexer::Diff => lex_diff(s, &mut out),
    }
    out.finish(code.len())
}

/// Whether `lang` names a language the lexer knows.
pub fn known(lang: &str) -> bool {
    canonical(lang).is_some()
}

/// [`highlight`], remembered for the last [`CACHED`] blocks by the hash of their language
/// and code: a reply that streams sends its finished blocks again with every change.
pub fn cached(lang: &str, code: &str) -> Arc<[Token]> {
    static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let mut h = DefaultHasher::new();
    canonical(lang).hash(&mut h);
    code.hash(&mut h);
    let key = (h.finish(), code.len());
    if let Ok(mut cache) = CACHE.lock()
        && let Some(at) = cache.iter().position(|(k, n, _)| (*k, *n) == key)
    {
        let hit = cache.remove(at);
        let tokens = hit.2.clone();
        cache.push(hit);
        return tokens;
    }
    let tokens: Arc<[Token]> = highlight(lang, code).into();
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() >= CACHED {
            cache.remove(0);
        }
        cache.push((key.0, key.1, tokens.clone()));
    }
    tokens
}

/// A remembered block: the hash of its language and code, its length, its tokens.
type Entry = (u64, usize, Arc<[Token]>);

/// How many blocks [`cached`] remembers.
pub const CACHED: usize = 64;

/// The tokens of each line of `code` (split at `\n`), with offsets from the line's start;
/// a token that spans lines is cut at each break. An empty line has none.
pub fn by_line(code: &str, tokens: &[Token]) -> Vec<Vec<Token>> {
    let mut out = Vec::new();
    let mut t = 0;
    let mut start = 0;
    for line in code.split('\n') {
        let end = start + line.len();
        let mut row = Vec::new();
        while t < tokens.len() && tokens[t].end <= start {
            t += 1;
        }
        let mut k = t;
        while k < tokens.len() && tokens[k].start < end {
            let (lo, hi) = (tokens[k].start.max(start), tokens[k].end.min(end));
            if lo < hi {
                row.push(Token {
                    start: lo - start,
                    end: hi - start,
                    class: tokens[k].class,
                });
            }
            k += 1;
        }
        out.push(row);
        start = end + 1;
    }
    out
}

fn line_count(code: &str) -> usize {
    code.bytes().filter(|b| *b == b'\n').count() + 1
}

// -----------------------------------------------------------------------------------------
// Languages

#[derive(Clone, Copy)]
enum Lexer {
    Code(&'static Spec),
    Shell,
    Json,
    Toml,
    Yaml,
    Markup,
    Css,
    Diff,
}

/// Fence names and file extensions, to the language they name.
const ALIASES: &[(&str, &str)] = &[
    ("rust", "rust"),
    ("rs", "rust"),
    ("c", "c"),
    ("h", "c"),
    ("cpp", "c"),
    ("c++", "c"),
    ("cc", "c"),
    ("cxx", "c"),
    ("hpp", "c"),
    ("hh", "c"),
    ("hxx", "c"),
    ("objc", "c"),
    ("objective-c", "c"),
    ("m", "c"),
    ("mm", "c"),
    ("cuda", "c"),
    ("cu", "c"),
    ("glsl", "c"),
    ("hlsl", "c"),
    ("metal", "c"),
    ("arduino", "c"),
    ("ino", "c"),
    ("java", "java"),
    ("kotlin", "java"),
    ("kt", "java"),
    ("kts", "java"),
    ("scala", "java"),
    ("cs", "java"),
    ("csharp", "java"),
    ("c#", "java"),
    ("swift", "java"),
    ("dart", "java"),
    ("groovy", "java"),
    ("gradle", "java"),
    ("js", "js"),
    ("javascript", "js"),
    ("jsx", "js"),
    ("mjs", "js"),
    ("cjs", "js"),
    ("node", "js"),
    ("ts", "js"),
    ("typescript", "js"),
    ("tsx", "js"),
    ("mts", "js"),
    ("cts", "js"),
    ("json5", "js"),
    ("python", "python"),
    ("py", "python"),
    ("python3", "python"),
    ("py3", "python"),
    ("pyi", "python"),
    ("ipython", "python"),
    ("starlark", "python"),
    ("bzl", "python"),
    ("go", "go"),
    ("golang", "go"),
    ("sh", "sh"),
    ("bash", "sh"),
    ("zsh", "sh"),
    ("ksh", "sh"),
    ("fish", "sh"),
    ("shell", "sh"),
    ("console", "sh"),
    ("shellsession", "sh"),
    ("terminal", "sh"),
    ("dockerfile", "sh"),
    ("docker", "sh"),
    ("makefile", "sh"),
    ("make", "sh"),
    ("mk", "sh"),
    ("env", "sh"),
    ("dotenv", "sh"),
    ("json", "json"),
    ("jsonc", "json"),
    ("jsonl", "json"),
    ("ndjson", "json"),
    ("geojson", "json"),
    ("webmanifest", "json"),
    ("toml", "toml"),
    ("ini", "toml"),
    ("cfg", "toml"),
    ("conf", "toml"),
    ("properties", "toml"),
    ("editorconfig", "toml"),
    ("gitconfig", "toml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("html", "xml"),
    ("htm", "xml"),
    ("xhtml", "xml"),
    ("xml", "xml"),
    ("svg", "xml"),
    ("plist", "xml"),
    ("xaml", "xml"),
    ("xsd", "xml"),
    ("xsl", "xml"),
    ("rss", "xml"),
    ("atom", "xml"),
    ("vue", "xml"),
    ("svelte", "xml"),
    ("css", "css"),
    ("scss", "css"),
    ("sass", "css"),
    ("less", "css"),
    ("postcss", "css"),
    ("sql", "sql"),
    ("mysql", "sql"),
    ("postgres", "sql"),
    ("postgresql", "sql"),
    ("psql", "sql"),
    ("pgsql", "sql"),
    ("plsql", "sql"),
    ("tsql", "sql"),
    ("sqlite", "sql"),
    ("diff", "diff"),
    ("patch", "diff"),
    ("udiff", "diff"),
    ("gitdiff", "diff"),
];

/// The language a fence names: `rust`, `rust,ignore`, `{.python}`, `rust:src/main.rs`,
/// `language-ts`, `src/main.rs` and `Dockerfile` are all understood. `None` when unknown.
fn canonical(lang: &str) -> Option<&'static str> {
    let l = lang.trim().trim_start_matches(['{', '.']);
    let l = &l[..l.find([',', ' ', '\t', '{', '}', ':']).unwrap_or(l.len())];
    let l = l.strip_prefix("language-").unwrap_or(l);
    if l.is_empty() || l.len() > 40 {
        return None;
    }
    let l = l.to_ascii_lowercase();
    let find = |name: &str| ALIASES.iter().find(|(a, _)| *a == name).map(|(_, c)| *c);
    find(&l).or_else(|| {
        // A file name: its extension, or its name without the folders.
        let file = l.rsplit('/').next().unwrap_or(&l);
        file.rsplit_once('.')
            .and_then(|(_, ext)| find(ext))
            .or_else(|| find(file))
    })
}

fn lexer(canonical: &'static str) -> Lexer {
    match canonical {
        "rust" => Lexer::Code(&RUST),
        "c" => Lexer::Code(&C),
        "java" => Lexer::Code(&JAVA),
        "js" => Lexer::Code(&JS),
        "python" => Lexer::Code(&PYTHON),
        "go" => Lexer::Code(&GO),
        "sql" => Lexer::Code(&SQL),
        "sh" => Lexer::Shell,
        "json" => Lexer::Json,
        "toml" => Lexer::Toml,
        "yaml" => Lexer::Yaml,
        "xml" => Lexer::Markup,
        "css" => Lexer::Css,
        _ => Lexer::Diff,
    }
}

/// What the lexer of a C-like or Python-like language needs to know of it.
struct Spec {
    /// Sorted (bytewise), lowercase when `fold`.
    keywords: &'static [&'static str],
    /// Built-in type names, sorted likewise.
    types: &'static [&'static str],
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Block comments nest (Rust).
    nested: bool,
    quotes: &'static [u8],
    /// Quotes whose strings may span lines.
    multiline: &'static [u8],
    /// Quotes without backslash escapes.
    raw: &'static [u8],
    /// `"""` and `'''` strings.
    triple: bool,
    /// Letters that may prefix a string (`b"..."`, `rb'...'`), lowercase.
    prefixes: &'static [u8],
    /// The identifier after one of these keywords is a function or a type.
    defs: &'static [&'static str],
    type_defs: &'static [&'static str],
    /// Rust: lifetimes, raw strings, `name!` macros.
    rust: bool,
    /// `#include` and other directives at the start of a line.
    preproc: bool,
    /// `@name` is a decorator or annotation.
    decorators: bool,
    /// `$` is a letter.
    dollar: bool,
    /// A capitalised identifier is a type; one in capitals only is a constant (a number).
    caps: bool,
    /// Keywords ignore case (SQL).
    fold: bool,
}

const BASE: Spec = Spec {
    keywords: &[],
    types: &[],
    line_comments: &["//"],
    block_comment: Some(("/*", "*/")),
    nested: false,
    quotes: b"\"'",
    multiline: b"",
    raw: b"",
    triple: false,
    prefixes: b"",
    defs: &[],
    type_defs: &[],
    rust: false,
    preproc: false,
    decorators: false,
    dollar: false,
    caps: true,
    fold: false,
};

#[rustfmt::skip]
static RUST: Spec = Spec {
    keywords: &[
        "Self", "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
        "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
        "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait",
        "true", "type", "union", "unsafe", "use", "where", "while", "yield",
    ],
    types: &[
        "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str", "u128",
        "u16", "u32", "u64", "u8", "usize",
    ],
    nested: true,
    quotes: b"\"'",
    multiline: b"\"",
    prefixes: b"bcr",
    defs: &["fn"],
    type_defs: &["enum", "struct", "trait", "type", "union"],
    rust: true,
    ..BASE
};

#[rustfmt::skip]
static C: Spec = Spec {
    keywords: &[
        "NULL", "alignas", "alignof", "auto", "break", "case", "catch", "class", "const",
        "constexpr", "continue", "default", "delete", "do", "else", "enum", "explicit",
        "export", "extern", "false", "final", "for", "friend", "goto", "if", "inline",
        "mutable", "namespace", "new", "noexcept", "nullptr", "operator", "override",
        "private", "protected", "public", "register", "return", "sizeof", "static",
        "static_assert", "struct", "switch", "template", "this", "throw", "true", "try",
        "typedef", "typename", "union", "using", "virtual", "volatile", "while",
    ],
    types: &[
        "bool", "char", "char16_t", "char32_t", "double", "float", "int", "int16_t", "int32_t",
        "int64_t", "int8_t", "long", "ptrdiff_t", "short", "signed", "size_t", "ssize_t",
        "uint16_t", "uint32_t", "uint64_t", "uint8_t", "uintptr_t", "unsigned", "void",
        "wchar_t",
    ],
    type_defs: &["class", "enum", "struct", "union"],
    preproc: true,
    ..BASE
};

/// Java, Kotlin, Scala, C#, Swift, Dart and Groovy: one table, since their keywords rarely
/// clash and a reader expects the same look.
#[rustfmt::skip]
static JAVA: Spec = Spec {
    keywords: &[
        "abstract", "as", "assert", "async", "await", "break", "case", "catch", "class",
        "companion", "const", "continue", "default", "defer", "deinit", "do", "else", "enum",
        "extends", "extension", "false", "final", "finally", "for", "fun", "func", "guard",
        "if", "implements", "import", "in", "init", "inout", "interface", "internal", "is",
        "lateinit", "let", "mutating", "namespace", "new", "nil", "null", "object", "operator",
        "override", "package", "private", "protected", "protocol", "public", "readonly",
        "return", "sealed", "self", "static", "struct", "super", "switch", "this", "throw",
        "throws", "true", "try", "typealias", "using", "val", "var", "when", "where", "while",
        "yield",
    ],
    types: &[
        "boolean", "byte", "char", "decimal", "double", "float", "int", "long", "short", "string",
        "uint", "ulong", "ushort", "void",
    ],
    multiline: b"",
    triple: true,
    defs: &["fun", "func"],
    type_defs: &[
        "class", "enum", "interface", "object", "protocol", "struct", "typealias",
    ],
    decorators: true,
    ..BASE
};

#[rustfmt::skip]
static JS: Spec = Spec {
    keywords: &[
        "abstract", "as", "async", "await", "break", "case", "catch", "class", "const",
        "constructor", "continue", "debugger", "declare", "default", "delete", "do", "else",
        "enum", "export", "extends", "false", "finally", "for", "from", "function", "if",
        "implements", "import", "in", "instanceof", "interface", "keyof", "let", "namespace",
        "new", "null", "of", "private", "protected", "public", "readonly", "return",
        "satisfies", "static", "super", "switch", "this", "throw", "true", "try", "type",
        "typeof", "undefined", "var", "void", "while", "with", "yield",
    ],
    types: &[
        "any", "bigint", "boolean", "never", "number", "object", "string", "symbol", "unknown",
    ],
    quotes: b"\"'`",
    multiline: b"`",
    defs: &["function"],
    type_defs: &["class", "enum", "interface", "type"],
    decorators: true,
    dollar: true,
    ..BASE
};

#[rustfmt::skip]
static PYTHON: Spec = Spec {
    keywords: &[
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
        "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
        "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
        "self", "try", "while", "with", "yield",
    ],
    types: &[
        "bool", "bytes", "complex", "dict", "float", "frozenset", "int", "list", "object",
        "set", "str", "tuple",
    ],
    line_comments: &["#"],
    block_comment: None,
    triple: true,
    prefixes: b"bfru",
    defs: &["def"],
    type_defs: &["class"],
    decorators: true,
    ..BASE
};

#[rustfmt::skip]
static GO: Spec = Spec {
    keywords: &[
        "break", "case", "chan", "const", "continue", "default", "defer", "else",
        "fallthrough", "false", "for", "func", "go", "goto", "if", "import", "interface",
        "iota", "map", "nil", "package", "range", "return", "select", "struct", "switch",
        "true", "type", "var",
    ],
    types: &[
        "any", "bool", "byte", "complex128", "complex64", "error", "float32", "float64", "int",
        "int16", "int32", "int64", "int8", "rune", "string", "uint", "uint16", "uint32",
        "uint64", "uint8", "uintptr",
    ],
    quotes: b"\"'`",
    multiline: b"`",
    raw: b"`",
    defs: &["func"],
    type_defs: &["type"],
    ..BASE
};

#[rustfmt::skip]
static SQL: Spec = Spec {
    keywords: &[
        "add", "all", "alter", "and", "as", "asc", "begin", "between", "by", "cascade", "case",
        "check", "column", "commit", "constraint", "create", "cross", "database", "default",
        "delete", "desc", "distinct", "drop", "else", "end", "exists", "explain", "false",
        "foreign", "from", "full", "grant", "group", "having", "if", "in", "index", "inner",
        "insert", "intersect", "into", "is", "join", "key", "left", "like", "limit", "not",
        "null", "offset", "on", "or", "order", "outer", "primary", "references", "returning",
        "revoke", "right", "rollback", "schema", "select", "set", "table", "then", "to",
        "transaction", "trigger", "true", "truncate", "union", "unique", "update", "using",
        "values", "view", "when", "where", "with",
    ],
    types: &[
        "bigint", "blob", "bool", "boolean", "char", "date", "datetime", "decimal", "double",
        "float", "int", "integer", "interval", "json", "jsonb", "numeric", "real", "serial",
        "smallint", "text", "time", "timestamp", "timestamptz", "uuid", "varchar",
    ],
    line_comments: &["--"],
    quotes: b"'\"`",
    multiline: b"'",
    raw: b"'\"`",
    caps: false,
    fold: true,
    ..BASE
};

const SH_KEYWORDS: &[&str] = &[
    "case", "declare", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function",
    "if", "in", "local", "readonly", "select", "then", "typeset", "until", "while",
];
/// Keywords after which a command starts.
const SH_COMMAND_AFTER: &[&str] = &["do", "elif", "else", "if", "then", "until", "while"];
/// Keywords whose words are variables.
const SH_ASSIGN: &[&str] = &["declare", "export", "local", "readonly", "typeset"];
const YAML_WORDS: &[&str] = &[
    "false", "inf", "nan", "no", "null", "off", "on", "true", "yes", "~",
];
const TOML_WORDS: &[&str] = &["false", "inf", "nan", "true"];

// -----------------------------------------------------------------------------------------
// Output and byte helpers

/// Tokens as they are found: gaps become plain, neighbours of one class merge.
#[derive(Default)]
struct Out {
    tokens: Vec<Token>,
    end: usize,
}

impl Out {
    fn push(&mut self, start: usize, end: usize, class: Class) {
        let start = start.max(self.end);
        if start >= end {
            return;
        }
        if start > self.end {
            self.add(self.end, start, Class::Plain);
        }
        self.add(start, end, class);
    }

    fn add(&mut self, start: usize, end: usize, class: Class) {
        match self.tokens.last_mut() {
            Some(last) if last.class == class && last.end == start => last.end = end,
            _ => self.tokens.push(Token { start, end, class }),
        }
        self.end = end;
    }

    fn finish(mut self, len: usize) -> Vec<Token> {
        if self.end < len {
            self.add(self.end, len, Class::Plain);
        }
        self.tokens
    }
}

/// The byte at `i`, or 0 past the end.
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

fn starts(s: &[u8], i: usize, p: &[u8]) -> bool {
    s.get(i..i + p.len()) == Some(p)
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r')
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn ident_end(s: &[u8], mut i: usize, dollar: bool) -> usize {
    while i < s.len() && (is_ident(s[i]) || (dollar && s[i] == b'$')) {
        i += 1;
    }
    i
}

/// The end of the line at `i`, before its `\n`.
fn line_end(s: &[u8], i: usize) -> usize {
    s[i..]
        .iter()
        .position(|b| *b == b'\n')
        .map_or(s.len(), |p| i + p)
}

/// Where `p` next starts at or after `i`.
fn find(s: &[u8], i: usize, p: &[u8]) -> Option<usize> {
    if p.is_empty() || i >= s.len() {
        return None;
    }
    s[i..].windows(p.len()).position(|w| w == p).map(|k| i + k)
}

/// The length of the UTF-8 character that starts with `b`.
fn char_len(b: u8) -> usize {
    match b {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    }
}

/// One step past the character at `i`.
fn next_char(s: &[u8], i: usize) -> usize {
    (i + char_len(s[i])).min(s.len())
}

/// The end of a string opened by `q` at `i`, past its closing quote. A string that may not
/// span lines ends, unclosed, at the line's end.
fn string_end(s: &[u8], i: usize, q: u8, escapes: bool, multiline: bool) -> usize {
    let mut j = i + 1;
    while j < s.len() {
        let c = s[j];
        if escapes && c == b'\\' {
            j += 2;
            continue;
        }
        if c == q {
            return j + 1;
        }
        if c == b'\n' && !multiline {
            return j;
        }
        j += 1;
    }
    s.len()
}

/// The end of a `"""` or `'''` string opened at `i`.
fn triple_end(s: &[u8], i: usize, q: u8, escapes: bool) -> usize {
    let close = [q, q, q];
    let mut j = i + 3;
    while j < s.len() {
        if escapes && s[j] == b'\\' {
            j += 2;
            continue;
        }
        if starts(s, j, &close) {
            return j + 3;
        }
        j += 1;
    }
    s.len()
}

fn block_end(s: &[u8], mut j: usize, open: &[u8], close: &[u8], nested: bool) -> usize {
    let mut depth = 1;
    while j < s.len() {
        if nested && starts(s, j, open) {
            depth += 1;
            j += open.len();
        } else if starts(s, j, close) {
            depth -= 1;
            j += close.len();
            if depth == 0 {
                return j;
            }
        } else {
            j += 1;
        }
    }
    s.len()
}

/// The end of a number at `i` (a digit): `0x1F`, `1_000`, `1.5e-3`, `10u32`, `2px`.
fn number_end(s: &[u8], i: usize) -> usize {
    let n = s.len();
    let mut j = i;
    if s[i] == b'0' && matches!(at(s, i + 1), b'x' | b'X' | b'b' | b'B' | b'o' | b'O') {
        j += 2;
        while j < n && (s[j].is_ascii_hexdigit() || s[j] == b'_') {
            j += 1;
        }
    } else {
        while j < n && (s[j].is_ascii_digit() || s[j] == b'_') {
            j += 1;
        }
        if at(s, j) == b'.' && at(s, j + 1).is_ascii_digit() {
            j += 1;
            while j < n && (s[j].is_ascii_digit() || s[j] == b'_') {
                j += 1;
            }
        }
        if matches!(at(s, j), b'e' | b'E')
            && (at(s, j + 1).is_ascii_digit()
                || (matches!(at(s, j + 1), b'+' | b'-') && at(s, j + 2).is_ascii_digit()))
        {
            j += 2;
            while j < n && s[j].is_ascii_digit() {
                j += 1;
            }
        }
    }
    while j < n && (s[j].is_ascii_alphanumeric() || s[j] == b'_') {
        j += 1;
    }
    j
}

/// `word` is in the sorted `table`, ignoring ASCII case when `fold`.
fn lookup(table: &[&str], word: &[u8], fold: bool) -> bool {
    if !fold {
        return table.binary_search_by(|k| k.as_bytes().cmp(word)).is_ok();
    }
    let mut buf = [0u8; 24];
    if word.len() > buf.len() {
        return false;
    }
    for (d, c) in buf.iter_mut().zip(word) {
        *d = c.to_ascii_lowercase();
    }
    let word = &buf[..word.len()];
    table.binary_search_by(|k| k.as_bytes().cmp(word)).is_ok()
}

fn listed(list: &[&str], word: &[u8]) -> bool {
    list.iter().any(|k| k.as_bytes() == word)
}

// -----------------------------------------------------------------------------------------
// C-like and Python-like languages

fn lex_code(s: &[u8], sp: &Spec, out: &mut Out) {
    let n = s.len();
    let mut i = 0;
    let mut line_start = true;
    // The class of the next identifier, after `fn`, `class`, ...
    let mut next: Option<Class> = None;
    // The last token was a `.`: what follows is a member, not a keyword.
    let mut member = false;
    while i < n {
        let b = s[i];
        if b == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if is_space(b) {
            i += 1;
            continue;
        }
        let first = std::mem::replace(&mut line_start, false);
        let pending = next.take();
        let after_dot = std::mem::replace(&mut member, false);
        if sp.line_comments.iter().any(|c| starts(s, i, c.as_bytes())) {
            let e = line_end(s, i);
            out.push(i, e, Class::Comment);
            i = e;
            continue;
        }
        if let Some((open, close)) = sp.block_comment
            && starts(s, i, open.as_bytes())
        {
            let e = block_end(
                s,
                i + open.len(),
                open.as_bytes(),
                close.as_bytes(),
                sp.nested,
            );
            out.push(i, e, Class::Comment);
            i = e;
            continue;
        }
        if sp.preproc && b == b'#' && first {
            let mut j = i + 1;
            while is_space(at(s, j)) {
                j += 1;
            }
            let e = ident_end(s, j, false);
            out.push(i, e, Class::Keyword);
            i = e;
            // `#include <stdio.h>`: the header is a string.
            let mut k = e;
            while is_space(at(s, k)) {
                k += 1;
            }
            if at(s, k) == b'<'
                && let Some(close) = s[k..line_end(s, k)].iter().position(|c| *c == b'>')
            {
                out.push(k, k + close + 1, Class::String);
                i = k + close + 1;
            }
            continue;
        }
        if sp.quotes.contains(&b) {
            let e = if sp.rust && b == b'\'' {
                match rust_quote(s, i) {
                    Some((e, class)) => {
                        out.push(i, e, class);
                        i = e;
                        continue;
                    }
                    None => string_end(s, i, b, true, false),
                }
            } else {
                quoted(s, i, sp)
            };
            out.push(i, e, Class::String);
            i = e;
            continue;
        }
        if b.is_ascii_digit() {
            let e = number_end(s, i);
            out.push(i, e, Class::Number);
            i = e;
            continue;
        }
        if sp.decorators && b == b'@' && is_ident_start(at(s, i + 1)) {
            let mut e = ident_end(s, i + 1, false);
            while at(s, e) == b'.' && is_ident_start(at(s, e + 1)) {
                e = ident_end(s, e + 1, false);
            }
            out.push(i, e, Class::Func);
            i = e;
            continue;
        }
        if is_ident_start(b) || (sp.dollar && b == b'$') {
            let e = ident_end(s, i, sp.dollar);
            let word = &s[i..e];
            // A prefixed string: `b"..."`, `r#"..."#`, `rb'...'`, `f"..."`.
            if !sp.prefixes.is_empty()
                && word.len() <= 2
                && word
                    .iter()
                    .all(|c| sp.prefixes.contains(&c.to_ascii_lowercase()))
            {
                let q = at(s, e);
                if sp.rust
                    && word.ends_with(b"r")
                    && (q == b'"' || q == b'#')
                    && let Some(end) = rust_raw(s, e)
                {
                    out.push(i, end, Class::String);
                    i = end;
                    continue;
                }
                if q != 0 && sp.quotes.contains(&q) {
                    let end = quoted(s, e, sp);
                    out.push(i, end, Class::String);
                    i = end;
                    continue;
                }
            }
            let (class, end) = if after_dot && !(sp.rust && word == b"await") {
                (
                    if at(s, e) == b'(' {
                        Class::Func
                    } else {
                        Class::Plain
                    },
                    e,
                )
            } else {
                classify(s, sp, i, e, pending, &mut next)
            };
            out.push(i, end, class);
            i = end;
            continue;
        }
        if b.is_ascii_punctuation() {
            member = b == b'.' && is_ident_start(at(s, i + 1)) && (i == 0 || s[i - 1] != b'.');
            out.push(i, i + 1, Class::Punct);
            i += 1;
            continue;
        }
        i = next_char(s, i);
    }
}

/// The end of a string whose quote is at `q`.
fn quoted(s: &[u8], q: usize, sp: &Spec) -> usize {
    let c = s[q];
    let escapes = !sp.raw.contains(&c);
    if sp.triple && at(s, q + 1) == c && at(s, q + 2) == c {
        triple_end(s, q, c, escapes)
    } else {
        string_end(s, q, c, escapes, sp.multiline.contains(&c))
    }
}

/// A Rust `'`: a character literal (string) or a lifetime (type); `None` for a stray quote.
fn rust_quote(s: &[u8], i: usize) -> Option<(usize, Class)> {
    let c1 = at(s, i + 1);
    if c1 == b'\\' {
        return Some((string_end(s, i, b'\'', true, false), Class::String));
    }
    if c1 == 0 || c1 == b'\'' || c1 == b'\n' {
        return Some((i + 1, Class::Punct));
    }
    let after = i + 1 + char_len(c1);
    if at(s, after) == b'\'' {
        return Some((after + 1, Class::String));
    }
    if is_ident_start(c1) {
        return Some((ident_end(s, i + 1, false), Class::Type));
    }
    None
}

/// The end of a Rust raw string whose `#`s or `"` start at `j`.
fn rust_raw(s: &[u8], j: usize) -> Option<usize> {
    let mut h = 0;
    while at(s, j + h) == b'#' {
        h += 1;
    }
    if at(s, j + h) != b'"' {
        return None;
    }
    let mut k = j + h + 1;
    while k < s.len() {
        if s[k] == b'"' && (0..h).all(|x| at(s, k + 1 + x) == b'#') {
            return Some(k + 1 + h);
        }
        k += 1;
    }
    Some(s.len())
}

/// The class of the identifier `s[i..e]` and where it ends (a macro takes its `!`).
fn classify(
    s: &[u8],
    sp: &Spec,
    i: usize,
    e: usize,
    pending: Option<Class>,
    next: &mut Option<Class>,
) -> (Class, usize) {
    let word = &s[i..e];
    if lookup(sp.keywords, word, sp.fold) {
        *next = if listed(sp.defs, word) {
            Some(Class::Func)
        } else if listed(sp.type_defs, word) {
            Some(Class::Type)
        } else {
            None
        };
        return (Class::Keyword, e);
    }
    if lookup(sp.types, word, sp.fold) {
        return (Class::Type, e);
    }
    if let Some(class) = pending {
        return (class, e);
    }
    // Rust names functions in snake case: `Some(x)` and `Point(1, 2)` build values of types.
    if sp.rust && word[0].is_ascii_uppercase() && word.iter().any(u8::is_ascii_lowercase) {
        return (Class::Type, e);
    }
    if at(s, e) == b'(' {
        return (Class::Func, e);
    }
    if sp.rust && at(s, e) == b'!' && matches!(at(s, e + 1), b'(' | b'[' | b'{' | b' ') {
        return (Class::Func, e + 1);
    }
    if sp.caps && word[0].is_ascii_uppercase() {
        let constant = word.len() > 1 && !word.iter().any(|c| c.is_ascii_lowercase());
        return (if constant { Class::Number } else { Class::Type }, e);
    }
    (Class::Plain, e)
}

// -----------------------------------------------------------------------------------------
// Shell

fn lex_shell(s: &[u8], out: &mut Out) {
    let n = s.len();
    let mut i = 0;
    // A command may start here.
    let mut command = true;
    // After `export` and its kin: words are variables.
    let mut assign = false;
    // After `function`: the next word is its name.
    let mut func = false;
    while i < n {
        let b = s[i];
        match b {
            b'\n' => {
                command = true;
                assign = false;
                i += 1;
            }
            b' ' | b'\t' | b'\r' => i += 1,
            b'\\' => {
                // An escaped character, or a line that goes on.
                i = if i + 1 < n { next_char(s, i + 1) } else { n };
            }
            b'#' if i == 0
                || matches!(s[i - 1], b' ' | b'\t' | b'\n' | b';' | b'|' | b'&' | b'(') =>
            {
                let e = line_end(s, i);
                out.push(i, e, Class::Comment);
                i = e;
            }
            b'\'' | b'"' | b'`' => {
                let e = string_end(s, i, b, b != b'\'', true);
                out.push(i, e, Class::String);
                i = e;
                command = false;
            }
            b'$' => {
                let c1 = at(s, i + 1);
                let (e, class) = match c1 {
                    b'{' => {
                        let le = line_end(s, i);
                        let e = s[i..le]
                            .iter()
                            .position(|c| *c == b'}')
                            .map_or(le, |p| i + p + 1);
                        (e, Class::Type)
                    }
                    b'(' => {
                        command = true;
                        (
                            if at(s, i + 2) == b'(' { i + 3 } else { i + 2 },
                            Class::Punct,
                        )
                    }
                    b'\'' => (string_end(s, i + 1, b'\'', true, true), Class::String),
                    c if is_ident_start(c) && c < 0x80 => (ident_end(s, i + 1, false), Class::Type),
                    c if c.is_ascii_digit() || b"@*#?$!-_".contains(&c) => (i + 2, Class::Type),
                    _ => (i + 1, Class::Punct),
                };
                out.push(i, e, class);
                i = e;
                if class != Class::Punct {
                    command = false;
                }
            }
            b'|' | b'&' | b';' | b'(' | b')' | b'<' | b'>' | b'{' | b'}' => {
                out.push(i, i + 1, Class::Punct);
                if matches!(b, b'|' | b'&' | b';' | b'(') {
                    command = true;
                    assign = false;
                }
                i += 1;
            }
            _ => {
                let mut e = i;
                while e < n && !shell_delim(s[e]) {
                    e += 1;
                }
                if e == i {
                    i = next_char(s, i);
                    continue;
                }
                let word = &s[i..e];
                if std::mem::take(&mut func) {
                    out.push(i, e, Class::Func);
                } else if (command || word == b"in") && lookup(SH_KEYWORDS, word, false) {
                    out.push(i, e, Class::Keyword);
                    command = listed(SH_COMMAND_AFTER, word);
                    assign = listed(SH_ASSIGN, word);
                    func = word == b"function";
                } else if word.iter().all(u8::is_ascii_digit) {
                    out.push(i, e, Class::Number);
                } else if let Some(eq) = assignment(word).filter(|_| command || assign) {
                    out.push(i, i + eq, Class::Type);
                    out.push(i + eq, i + eq + 1, Class::Punct);
                } else if assign {
                    out.push(i, e, Class::Type);
                } else if command {
                    out.push(i, e, Class::Func);
                    command = false;
                }
                i = e;
            }
        }
    }
}

fn shell_delim(b: u8) -> bool {
    matches!(
        b,
        b' ' | b'\t'
            | b'\r'
            | b'\n'
            | b'|'
            | b'&'
            | b';'
            | b'('
            | b')'
            | b'<'
            | b'>'
            | b'{'
            | b'}'
            | b'\''
            | b'"'
            | b'`'
            | b'$'
            | b'\\'
    )
}

/// `NAME=value`: where the `=` is.
fn assignment(word: &[u8]) -> Option<usize> {
    let eq = word.iter().position(|c| *c == b'=')?;
    let name = &word[..eq];
    (!name.is_empty()
        && !name[0].is_ascii_digit()
        && name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_'))
    .then_some(eq)
}

// -----------------------------------------------------------------------------------------
// JSON

fn lex_json(s: &[u8], out: &mut Out) {
    let n = s.len();
    let mut i = 0;
    while i < n {
        let b = s[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'"' {
            let e = string_end(s, i, b'"', true, false);
            let mut k = e;
            while at(s, k).is_ascii_whitespace() {
                k += 1;
            }
            let class = if at(s, k) == b':' {
                Class::Type
            } else {
                Class::String
            };
            out.push(i, e, class);
            i = e;
        } else if b.is_ascii_digit() || (b == b'-' && at(s, i + 1).is_ascii_digit()) {
            let e = number_end(s, if b == b'-' { i + 1 } else { i });
            out.push(i, e, Class::Number);
            i = e;
        } else if starts(s, i, b"//") {
            let e = line_end(s, i);
            out.push(i, e, Class::Comment);
            i = e;
        } else if starts(s, i, b"/*") {
            let e = block_end(s, i + 2, b"/*", b"*/", false);
            out.push(i, e, Class::Comment);
            i = e;
        } else if is_ident_start(b) {
            let e = ident_end(s, i, false);
            if lookup(&["false", "null", "true"], &s[i..e], false) {
                out.push(i, e, Class::Keyword);
            }
            i = e;
        } else if b.is_ascii_punctuation() {
            out.push(i, i + 1, Class::Punct);
            i += 1;
        } else {
            i = next_char(s, i);
        }
    }
}

// -----------------------------------------------------------------------------------------
// TOML and YAML

fn lex_config(s: &[u8], yaml: bool, out: &mut Out) {
    let n = s.len();
    let mut i = 0;
    // At the start of a line (or after a YAML `- `): a key may come.
    let mut key = true;
    while i < n {
        let b = s[i];
        if b == b'\n' {
            key = true;
            i += 1;
            continue;
        }
        if is_space(b) {
            i += 1;
            continue;
        }
        if b == b'#' && (!yaml || i == 0 || s[i - 1].is_ascii_whitespace()) {
            let e = line_end(s, i);
            out.push(i, e, Class::Comment);
            i = e;
            continue;
        }
        if std::mem::take(&mut key) {
            let line_start = i == 0 || s[i - 1] == b'\n';
            if !yaml && b == b'[' {
                i = toml_table(s, i, out);
                continue;
            }
            if yaml && line_start && (starts(s, i, b"---") || starts(s, i, b"...")) {
                out.push(i, i + 3, Class::Punct);
                i += 3;
                continue;
            }
            if yaml && b == b'-' && matches!(at(s, i + 1), b' ' | b'\t' | b'\r' | b'\n' | 0) {
                out.push(i, i + 1, Class::Punct);
                i += 1;
                key = true;
                continue;
            }
            if let Some((end, sep)) = config_key(s, i, yaml) {
                out.push(i, end, Class::Type);
                out.push(sep, sep + 1, Class::Punct);
                i = sep + 1;
                continue;
            }
        }
        match b {
            b'"' | b'\'' => {
                let escapes = b == b'"';
                let e = if !yaml && at(s, i + 1) == b && at(s, i + 2) == b {
                    triple_end(s, i, b, escapes)
                } else {
                    string_end(s, i, b, escapes, yaml)
                };
                out.push(i, e, Class::String);
                i = e;
            }
            b'0'..=b'9' | b'-' | b'+' if b.is_ascii_digit() || at(s, i + 1).is_ascii_digit() => {
                // Numbers, dates and times: `1979-05-27T07:32:00Z`, `1_000`, `-3.5`.
                let mut e = i + 1;
                while e < n
                    && (s[e].is_ascii_alphanumeric()
                        || matches!(s[e], b'_' | b'.' | b':' | b'-' | b'+'))
                {
                    e += 1;
                }
                out.push(i, e, Class::Number);
                i = e;
            }
            b'=' | b':' | b',' | b'[' | b']' | b'{' | b'}' | b'|' | b'>' | b'&' | b'*' | b'!' => {
                out.push(i, i + 1, Class::Punct);
                i += 1;
            }
            _ => {
                // A bare word: a boolean, or (YAML) plain text to the next delimiter.
                let mut e = i;
                while e < n
                    && !matches!(
                        s[e],
                        b' ' | b'\t' | b'\r' | b'\n' | b',' | b'[' | b']' | b'{' | b'}' | b'='
                    )
                {
                    e += 1;
                }
                if e == i {
                    i = next_char(s, i);
                    continue;
                }
                let words = if yaml { YAML_WORDS } else { TOML_WORDS };
                if lookup(words, &s[i..e], true) {
                    out.push(i, e, Class::Keyword);
                }
                i = e;
            }
        }
    }
}

/// A TOML `[table]` or `[[array]]` header at `i`: brackets as punctuation, the name as a
/// keyword. Returns where it ends.
fn toml_table(s: &[u8], i: usize, out: &mut Out) -> usize {
    let le = line_end(s, i);
    let mut j = i;
    while at(s, j) == b'[' {
        j += 1;
    }
    let Some(close) = s[j..le].iter().rposition(|c| *c == b']').map(|p| j + p) else {
        out.push(i, j, Class::Punct);
        out.push(j, le, Class::Keyword);
        return le;
    };
    let mut k = close;
    while k > j && s[k - 1] == b']' {
        k -= 1;
    }
    out.push(i, j, Class::Punct);
    out.push(j, k, Class::Keyword);
    out.push(k, close + 1, Class::Punct);
    close + 1
}

/// A key at `i`: where it ends and where its `=` (TOML) or `:` (YAML) is.
fn config_key(s: &[u8], i: usize, yaml: bool) -> Option<(usize, usize)> {
    let le = line_end(s, i);
    let mut j = i;
    if yaml {
        if matches!(s[i], b'[' | b'{' | b'|' | b'>' | b'&' | b'*' | b'!') {
            return None;
        }
        if matches!(s[i], b'"' | b'\'') {
            j = string_end(s, i, s[i], s[i] == b'"', false);
        } else {
            while j < le {
                if s[j] == b':' && matches!(at(s, j + 1), b' ' | b'\t' | b'\r' | b'\n' | 0) {
                    break;
                }
                if s[j] == b'#' && j > i && is_space(s[j - 1]) {
                    return None;
                }
                j += 1;
            }
        }
    } else {
        while j < le {
            match s[j] {
                b'"' | b'\'' => j = string_end(s, j, s[j], s[j] == b'"', false),
                c if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.') => j += 1,
                _ => break,
            }
        }
    }
    let mut end = j;
    while end > i && is_space(s[end - 1]) {
        end -= 1;
    }
    let mut k = j;
    while is_space(at(s, k)) {
        k += 1;
    }
    let sep = if yaml { b':' } else { b'=' };
    let ok = end > i
        && at(s, k) == sep
        && (!yaml || matches!(at(s, k + 1), b' ' | b'\t' | b'\r' | b'\n' | 0));
    ok.then_some((end, k))
}

// -----------------------------------------------------------------------------------------
// HTML and XML

fn lex_markup(s: &[u8], out: &mut Out) {
    let n = s.len();
    let mut i = 0;
    while i < n {
        if starts(s, i, b"<!--") {
            let e = find(s, i + 4, b"-->").map_or(n, |k| k + 3);
            out.push(i, e, Class::Comment);
            i = e;
            continue;
        }
        if starts(s, i, b"<![CDATA[") {
            let e = find(s, i + 9, b"]]>").map_or(n, |k| k + 3);
            out.push(i, e, Class::String);
            i = e;
            continue;
        }
        let c1 = at(s, i + 1);
        if s[i] == b'<' && (c1.is_ascii_alphabetic() || matches!(c1, b'/' | b'!' | b'?')) {
            i = markup_tag(s, i, out);
            continue;
        }
        if s[i] == b'&' {
            let le = (i + 12).min(n);
            if let Some(p) = s[i + 1..le].iter().position(|c| *c == b';')
                && p > 0
                && s[i + 1..i + 1 + p]
                    .iter()
                    .all(|c| c.is_ascii_alphanumeric() || *c == b'#')
            {
                out.push(i, i + p + 2, Class::Number);
                i += p + 2;
                continue;
            }
        }
        i = next_char(s, i);
    }
}

/// A tag at `i` (its `<`): name, attributes and values. Returns where it ends.
fn markup_tag(s: &[u8], i: usize, out: &mut Out) -> usize {
    let n = s.len();
    let mut j = i + 1;
    if matches!(at(s, j), b'/' | b'!' | b'?') {
        j += 1;
    }
    out.push(i, j, Class::Punct);
    let mut e = j;
    while e < n && (s[e].is_ascii_alphanumeric() || matches!(s[e], b'-' | b'_' | b':' | b'.')) {
        e += 1;
    }
    out.push(j, e, Class::Keyword);
    let mut k = e;
    while k < n {
        let c = s[k];
        if c.is_ascii_whitespace() {
            k += 1;
        } else if c == b'>' {
            out.push(k, k + 1, Class::Punct);
            return k + 1;
        } else if (c == b'/' || c == b'?') && at(s, k + 1) == b'>' {
            out.push(k, k + 2, Class::Punct);
            return k + 2;
        } else if c == b'"' || c == b'\'' {
            let v = string_end(s, k, c, false, true);
            out.push(k, v, Class::String);
            k = v;
        } else if c == b'=' {
            out.push(k, k + 1, Class::Punct);
            k += 1;
            // An unquoted value.
            if !matches!(at(s, k), b'"' | b'\'') {
                let mut v = k;
                while v < n && !s[v].is_ascii_whitespace() && s[v] != b'>' {
                    v += 1;
                }
                out.push(k, v, Class::String);
                k = v;
            }
        } else if c == b'<' {
            // A tag that never closed.
            return k;
        } else {
            let mut a = k;
            while a < n
                && !s[a].is_ascii_whitespace()
                && !matches!(s[a], b'=' | b'>' | b'"' | b'\'' | b'<')
                && !(s[a] == b'/' && at(s, a + 1) == b'>')
            {
                a += 1;
            }
            let a = a.max(next_char(s, k));
            out.push(k, a, Class::Type);
            k = a;
        }
    }
    n
}

// -----------------------------------------------------------------------------------------
// CSS

fn lex_css(s: &[u8], out: &mut Out) {
    let n = s.len();
    let mut i = 0;
    let mut depth = 0usize;
    // After a property's `:`, before its `;`.
    let mut value = false;
    while i < n {
        let b = s[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if starts(s, i, b"/*") {
            let e = block_end(s, i + 2, b"/*", b"*/", false);
            out.push(i, e, Class::Comment);
            i = e;
            continue;
        }
        if starts(s, i, b"//") && (i == 0 || s[i - 1].is_ascii_whitespace()) {
            let e = line_end(s, i);
            out.push(i, e, Class::Comment);
            i = e;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                let e = string_end(s, i, b, true, false);
                out.push(i, e, Class::String);
                i = e;
            }
            b'@' if is_ident_start(at(s, i + 1)) => {
                let e = css_ident_end(s, i + 1);
                out.push(i, e, Class::Keyword);
                i = e;
            }
            b'!' if starts(s, i + 1, b"important") => {
                out.push(i, i + 10, Class::Keyword);
                i += 10;
            }
            b'{' => {
                depth += 1;
                value = false;
                out.push(i, i + 1, Class::Punct);
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                value = false;
                out.push(i, i + 1, Class::Punct);
                i += 1;
            }
            b';' => {
                value = false;
                out.push(i, i + 1, Class::Punct);
                i += 1;
            }
            b'#' if value => {
                let e = css_ident_end(s, i + 1);
                out.push(i, e, Class::Number);
                i = e;
            }
            b'0'..=b'9' => {
                let e = css_number_end(s, i);
                out.push(i, e, Class::Number);
                i = e;
            }
            b'.' | b'-' | b'+' if value && at(s, i + 1).is_ascii_digit() => {
                let e = css_number_end(s, i + 1);
                out.push(i, e, Class::Number);
                i = e;
            }
            b'.' | b'#' | b':'
                if !value && (css_ident_start(at(s, i + 1)) || at(s, i + 1) == b':') =>
            {
                // `.class`, `#id`, `:hover` and `::before` in a selector.
                let mut j = i + 1;
                if at(s, j) == b':' {
                    j += 1;
                }
                let e = css_ident_end(s, j);
                out.push(i, e, Class::Type);
                i = e;
            }
            c if css_ident_start(c) => {
                let e = css_ident_end(s, i);
                let mut k = e;
                while is_space(at(s, k)) {
                    k += 1;
                }
                let class = if value {
                    if at(s, e) == b'(' {
                        Class::Func
                    } else {
                        Class::Plain
                    }
                } else if depth > 0 && at(s, k) == b':' && !css_ident_start(at(s, k + 1)) {
                    // A property: its value follows the `:`.
                    out.push(i, e, Class::Func);
                    out.push(k, k + 1, Class::Punct);
                    value = true;
                    i = k + 1;
                    continue;
                } else if at(s, e) == b'(' {
                    Class::Func
                } else {
                    Class::Keyword
                };
                out.push(i, e, class);
                i = e;
            }
            c if c.is_ascii_punctuation() => {
                out.push(i, i + 1, Class::Punct);
                i += 1;
            }
            _ => i = next_char(s, i),
        }
    }
}

fn css_ident_start(b: u8) -> bool {
    is_ident_start(b) || b == b'-'
}

fn css_ident_end(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (is_ident(s[i]) || s[i] == b'-') {
        i += 1;
    }
    i
}

/// A number with its unit: `12px`, `1.5em`, `50%`.
fn css_number_end(s: &[u8], i: usize) -> usize {
    let mut e = i;
    while e < s.len() && (s[e].is_ascii_digit() || s[e] == b'.') {
        e += 1;
    }
    while e < s.len() && (s[e].is_ascii_alphabetic() || s[e] == b'%') {
        e += 1;
    }
    e
}

// -----------------------------------------------------------------------------------------
// Diff

/// Line by line: headers are keywords, hunk ranges types, added lines strings, removed
/// lines numbers (the warning colour) and `\ No newline` comments.
fn lex_diff(s: &[u8], out: &mut Out) {
    const HEADERS: &[&[u8]] = &[
        b"diff ",
        b"index ",
        b"--- ",
        b"+++ ",
        b"new file",
        b"deleted file",
        b"old mode",
        b"new mode",
        b"similarity ",
        b"rename ",
        b"Binary files",
    ];
    let mut i = 0;
    while i < s.len() {
        let e = line_end(s, i);
        let line = &s[i..e];
        if HEADERS.iter().any(|h| line.starts_with(h)) {
            out.push(i, e, Class::Keyword);
        } else if line.starts_with(b"@@") {
            let close = find(line, 2, b"@@").map_or(line.len(), |k| k + 2);
            out.push(i, i + close, Class::Type);
        } else {
            let class = match line.first() {
                Some(b'+') => Class::String,
                Some(b'-') => Class::Number,
                Some(b'\\') => Class::Comment,
                _ => Class::Plain,
            };
            out.push(i, e, class);
        }
        i = e + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const VECTORS: &str = include_str!("../../../tests/fixtures/ui/highlight.json");

    /// `(text, class)` pairs of the tokens, for reading.
    fn runs(lang: &str, code: &str) -> Vec<(String, &'static str)> {
        highlight(lang, code)
            .iter()
            .map(|t| (code[t.start..t.end].to_string(), t.class.name()))
            .collect()
    }

    fn check_cover(code: &str, tokens: &[Token]) {
        let mut pos = 0;
        for (k, t) in tokens.iter().enumerate() {
            assert_eq!(
                t.start, pos,
                "token {k} starts where the last ended in {code:?}"
            );
            assert!(t.end > t.start, "token {k} is empty in {code:?}");
            assert!(code.is_char_boundary(t.start) && code.is_char_boundary(t.end));
            if k > 0 {
                assert_ne!(tokens[k - 1].class, t.class, "neighbours merge in {code:?}");
            }
            pos = t.end;
        }
        assert_eq!(pos, code.len(), "the tokens cover {code:?}");
    }

    #[test]
    fn the_classes_are_those_of_the_token_file() {
        let t = crate::tokens::Tokens::get();
        let names: Vec<&str> = t.syntax.entries().iter().map(|(n, _)| *n).collect();
        let ours: Vec<&str> = Class::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(ours, names);
        for c in Class::ALL {
            assert_eq!(Class::from_name(c.name()), Some(c));
        }
    }

    #[test]
    fn the_shared_vectors_hold() {
        let v: Value = serde_json::from_str(VECTORS).expect("highlight.json parses");
        let cases = v["cases"].as_array().expect("cases");
        assert!(cases.len() >= 14, "a case per language");
        for case in cases {
            let lang = case["lang"].as_str().unwrap();
            let code = case["code"].as_str().unwrap();
            let want: Vec<(String, &str)> = case["tokens"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| (t[0].as_str().unwrap().to_string(), t[1].as_str().unwrap()))
                .collect();
            for (_, class) in &want {
                assert!(Class::from_name(class).is_some(), "{class} is a class");
            }
            assert_eq!(runs(lang, code), want, "{lang}: {code:?}");
        }
        for (alias, canon) in v["aliases"].as_object().unwrap() {
            assert_eq!(
                canonical(alias),
                canon.as_str().filter(|c| !c.is_empty()),
                "{alias}"
            );
        }
    }

    #[test]
    fn unknown_languages_and_long_blocks_are_plain() {
        assert!(highlight("rust", "").is_empty());
        let code = "fn main() {}";
        let plain = |code: &str| {
            vec![Token {
                start: 0,
                end: code.len(),
                class: Class::Plain,
            }]
        };
        assert_eq!(highlight("klingon", code), plain(code));
        assert_eq!(highlight("", code), plain(code));
        assert!(!known("klingon") && known("Rust") && known("rust,ignore"));
        let at_cap = vec!["let x = 1;"; MAX_LINES].join("\n");
        assert!(highlight("rust", &at_cap).len() > 1);
        let over = vec!["let x = 1;"; MAX_LINES + 1].join("\n");
        assert_eq!(highlight("rust", &over), plain(&over));
    }

    #[test]
    fn the_tables_are_sorted_for_binary_search() {
        let specs: [(&str, &Spec); 7] = [
            ("rust", &RUST),
            ("c", &C),
            ("java", &JAVA),
            ("js", &JS),
            ("python", &PYTHON),
            ("go", &GO),
            ("sql", &SQL),
        ];
        let mut tables: Vec<(&str, &[&str])> = vec![
            ("sh", SH_KEYWORDS),
            ("yaml", YAML_WORDS),
            ("toml", TOML_WORDS),
        ];
        for (name, sp) in specs {
            tables.push((name, sp.keywords));
            tables.push((name, sp.types));
            if sp.fold {
                assert!(sp.keywords.iter().all(|k| *k == k.to_ascii_lowercase()));
            }
            for d in sp.defs.iter().chain(sp.type_defs) {
                assert!(lookup(sp.keywords, d.as_bytes(), sp.fold), "{name}: {d}");
            }
        }
        for (name, t) in tables {
            assert!(
                t.windows(2).all(|w| w[0].as_bytes() < w[1].as_bytes()),
                "{name}: {t:?}"
            );
        }
        let names = [
            "rust", "c", "java", "js", "python", "go", "sql", "sh", "json", "toml", "yaml", "xml",
            "css", "diff",
        ];
        for (alias, canon) in ALIASES {
            assert!(names.contains(canon), "{alias} names a lexer");
        }
    }

    /// Every prefix of awkward input, in every language: no panic, full cover, character
    /// boundaries kept.
    #[test]
    fn any_input_is_covered_on_character_boundaries() {
        let samples = [
            "fn é<'a>(x: &'a str) -> r#\"raw\"# { b'\\n'; \"ünï\\\"\" /* /* n */ */ 0x1F_u8 1.5e-3 }",
            "#include <stdio.h>\nint main() { printf(\"%d\\n\", 'x'); } // ünï",
            "@dec\ndef f(a=1, *b):\n    return f'''x{a}\n''' + rb\"\\\\\" # 注释",
            "echo \"$HOME\" ${x:-1} $(ls | wc -l) 'it''s' # end\nFOO=1 bar --baz=2 \\\n  qux",
            "{\"a\": [1, -2.5e3, true, null, \"ü\"], // c\n \"b\": {}}",
            "[table.x]\nkey = \"v\" # c\n'q' = '''multi\nline'''\nd = 1979-05-27T07:32:00Z",
            "---\n- name: x # c\n  run: |\n    echo hi\nurl: http://a.b\nok: yes\n\"k\": 'v'",
            "<!DOCTYPE html><a href=\"x\" b=c d>t &amp; ü</a><!-- c --><![CDATA[x]]><br/><",
            "@media (max-width: 600px) { a:hover, .b #c { color: #fff !important; margin: -1.5em } }",
            "SELECT count(*) FROM t WHERE a = 'it''s' -- c\n/* b */ AND \"Col\" > 1.5;",
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@ fn\n-old ü\n+new\n ctx\n\\ No newline",
            "const x = `a ${b} ü` + $y?.z ?? 0n; type T<U> = { [k: string]: U }",
            "func (s *S) Run(ctx context.Context) error { return `raw\\` }",
        ];
        let langs = [
            "rust", "c", "java", "js", "python", "go", "sql", "sh", "json", "toml", "yaml", "html",
            "css", "diff",
        ];
        for code in samples {
            for lang in langs {
                for (cut, _) in code.char_indices().chain([(code.len(), ' ')]) {
                    let part = &code[..cut];
                    check_cover(part, &highlight(lang, part));
                }
            }
        }
    }

    #[test]
    fn tokens_split_into_lines() {
        let code = "/* a\nb */ x\n\ny";
        let tokens = highlight("c", code);
        let lines = by_line(code, &tokens);
        assert_eq!(lines.len(), 4);
        let text = |l: usize| -> Vec<(&str, Class)> {
            let start: usize = code.split('\n').take(l).map(|x| x.len() + 1).sum();
            lines[l]
                .iter()
                .map(|t| (&code[start + t.start..start + t.end], t.class))
                .collect()
        };
        assert_eq!(text(0), [("/* a", Class::Comment)]);
        assert_eq!(text(1), [("b */", Class::Comment), (" x", Class::Plain)]);
        assert!(lines[2].is_empty());
        assert_eq!(text(3), [("y", Class::Plain)]);
    }

    #[test]
    fn the_cache_returns_what_the_lexer_finds() {
        let code = "let a = \"cached\";";
        let first = cached("rs", code);
        assert_eq!(&*first, highlight("rust", code).as_slice());
        let again = cached("rust", code);
        assert!(Arc::ptr_eq(&first, &again), "one entry for the language");
        assert_ne!(&*cached("python", code), &*first);
    }

    /// A 400-line block, the largest highlighted, is fast: at most 10 ms for all 400 in a
    /// debug build, the best of five runs. Measured on an M-series Mac in a debug build:
    /// about 0.5 ms for Rust or Python and 0.2 ms for shell; an optimised build is many
    /// times faster. The bound is for a lexer gone quadratic or backtracking, which costs
    /// far more; a shared CI runner took 2.5 ms for HTML, so it is not this laptop's time.
    #[test]
    fn a_long_block_is_fast() {
        let rust = [
            "/// Parse a number, skipping leading zeros.",
            "pub fn number<'a>(input: &'a str) -> IResult<&'a str, u64> {",
            "    let (rest, digits) = digit1(input)?; // the digits",
            "    let n: u64 = digits.parse().map_err(|_| Error::Overflow)?;",
            "    assert!(n <= MAX_VALUE, \"too large: {}\", n);",
            "    Ok((rest, n * 0x10 + 1_000))",
            "}",
            "",
        ];
        let code: Vec<&str> = rust.iter().cycle().take(MAX_LINES).copied().collect();
        let code = code.join("\n");
        for lang in ["rust", "python", "sh", "yaml", "html"] {
            let best = (0..5)
                .map(|_| {
                    let t = std::time::Instant::now();
                    std::hint::black_box(highlight(lang, std::hint::black_box(&code)));
                    t.elapsed()
                })
                .min()
                .unwrap();
            assert!(
                best < std::time::Duration::from_millis(10),
                "{lang}: 400 lines took {best:?}"
            );
        }
    }
}
