//! Syntax highlighting of code blocks, shared by the apps: the egui app draws the tokens
//! itself and the bridge sends them to the Mac app as `Span.c`.
//!
//! The classes are those of `[syntax]` in `tokens.toml`. Only finished blocks of at most
//! [`MAX_LINES`] lines are highlighted, and nothing is in low-memory mode; an unknown
//! language is plain.
//!
//! Seam S3: every block is one plain token. HL builds the lexer.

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
/// covering it whole without overlapping. Empty code has none.
pub fn highlight(lang: &str, code: &str) -> Vec<Token> {
    let _ = lang;
    if code.is_empty() {
        return Vec::new();
    }
    vec![Token {
        start: 0,
        end: code.len(),
        class: Class::Plain,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_classes_are_those_of_the_token_file() {
        let t = crate::tokens::Tokens::get();
        let names: Vec<&str> = t.syntax.entries().iter().map(|(n, _)| *n).collect();
        let ours: Vec<&str> = Class::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(ours, names);
    }

    #[test]
    fn the_tokens_cover_the_code() {
        assert!(highlight("rust", "").is_empty());
        let code = "fn main() {}";
        let t = highlight("klingon", code);
        assert_eq!(t.first().map(|t| t.start), Some(0));
        assert_eq!(t.last().map(|t| t.end), Some(code.len()));
    }
}
