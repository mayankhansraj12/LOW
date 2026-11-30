//! Handles: the one grammar that names a turn, a tool call of a turn, or lines of that
//! call's full output (plan-frontier 3.5), stable across resume, both apps and the
//! terminal.
//!
//! | Handle | Names |
//! |---|---|
//! | `#6` | Turn 6: the user's message and the answer |
//! | `#6.3` | The third tool call of turn 6, and its result |
//! | `#6.3:120-140` | Lines 120 to 140 of that result's full output (`#6.3:120` is one line) |
//! | `#6.f1` | The first file attached to turn 6 (plan-attachments 5.6) |
//! | `#6.f1:p3-5` | Pages 3 to 5 of that file, or slides of a deck (`#6.f1:p3` is one page) |
//! | `#6.f1:120-140` | Lines 120 to 140 of its text (rows, for a sheet) |
//!
//! Turns, calls, files, pages and lines count from 1. The model reads a result's handle on the result's first
//! line, `[#6.3]` ([`Handle::line`]); the views take it off again ([`Handle::strip`]).
//! The vectors both languages check are `tests/fixtures/ui/refs.json`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Handle {
    /// The turn, from 1.
    pub turn: u32,
    /// The tool call's place in its turn, from 1. Never with `file`.
    pub call: Option<u32>,
    /// The attached file's place among its message's files, from 1 (`f1`). Never with
    /// `call`.
    pub file: Option<u32>,
    /// First and last line, from 1, `first <= last`: of the call's full output, or of the
    /// file's text. Only with `call` or `file`.
    pub lines: Option<(u32, u32)>,
    /// First and last page of the file, from 1, `first <= last`. Only with `file`, never
    /// with `lines`.
    pub pages: Option<(u32, u32)>,
}

/// Why a handle did not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadHandle(pub String);

impl fmt::Display for BadHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a handle: {:?}", self.0)
    }
}

impl std::error::Error for BadHandle {}

impl Handle {
    /// Turn `turn`.
    pub fn turn(turn: u32) -> Handle {
        Handle {
            turn,
            call: None,
            file: None,
            lines: None,
            pages: None,
        }
    }

    /// Call `call` of turn `turn`.
    pub fn call(turn: u32, call: u32) -> Handle {
        Handle {
            call: Some(call),
            ..Handle::turn(turn)
        }
    }

    /// File `n` of turn `turn`'s message: `#6.f1`.
    pub fn file(turn: u32, n: u32) -> Handle {
        Handle {
            file: Some(n),
            ..Handle::turn(turn)
        }
    }

    /// The line a tool result starts with for the model: `[#6.3]`.
    pub fn line(&self) -> String {
        format!("[{self}]")
    }

    /// Splits a leading handle line (`[#6.3]` and a line break, or the whole text) off a
    /// tool result, as a transcript replays it: the handle and the rest. Text that does
    /// not start with one comes back whole.
    pub fn strip(text: &str) -> (Option<Handle>, &str) {
        let Some(rest) = text.strip_prefix("[#") else {
            return (None, text);
        };
        let Some(end) = rest.find(']') else {
            return (None, text);
        };
        let after = &rest[end + 1..];
        let tail = if after.is_empty() {
            after
        } else if let Some(t) = after.strip_prefix("\r\n") {
            t
        } else if let Some(t) = after.strip_prefix('\n') {
            t
        } else {
            return (None, text);
        };
        match rest[..end].parse::<Handle>() {
            Ok(h) => (Some(h), tail),
            Err(_) => (None, text),
        }
    }
}

fn number(s: &str) -> Option<u32> {
    // Digits only, from 1, no sign, no leading zero.
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || s.starts_with('0') {
        return None;
    }
    s.parse().ok()
}

impl FromStr for Handle {
    type Err = BadHandle;

    /// `#6`, `#6.3`, `#6.3:120-140`, `#6.3:120`, `#6.f1`, `#6.f1:p3-5`, `#6.f1:p3` or
    /// `#6.f1:120-140`; the leading `#` may be left out.
    fn from_str(s: &str) -> Result<Handle, BadHandle> {
        let bad = || BadHandle(s.to_string());
        let body = s.strip_prefix('#').unwrap_or(s);
        let (head, range) = match body.split_once(':') {
            Some((h, l)) => (h, Some(l)),
            None => (body, None),
        };
        let (turn, call, file) = match head.split_once('.') {
            Some((t, c)) => {
                let turn = number(t).ok_or_else(bad)?;
                match c.strip_prefix('f') {
                    Some(n) => (turn, None, Some(number(n).ok_or_else(bad)?)),
                    None => (turn, Some(number(c).ok_or_else(bad)?), None),
                }
            }
            None => (number(head).ok_or_else(bad)?, None, None),
        };
        let span = |r: &str| -> Result<(u32, u32), BadHandle> {
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            let (a, b) = (number(a).ok_or_else(bad)?, number(b).ok_or_else(bad)?);
            if a > b {
                return Err(bad());
            }
            Ok((a, b))
        };
        let (lines, pages) = match range {
            None => (None, None),
            Some(_) if call.is_none() && file.is_none() => return Err(bad()),
            Some(r) => match r.strip_prefix('p') {
                Some(_) if file.is_none() => return Err(bad()),
                Some(p) => (None, Some(span(p)?)),
                None => (Some(span(r)?), None),
            },
        };
        Ok(Handle {
            turn,
            call,
            file,
            lines,
            pages,
        })
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.turn)?;
        if let Some(c) = self.call {
            write!(f, ".{c}")?;
        }
        if let Some(n) = self.file {
            write!(f, ".f{n}")?;
        }
        match (self.lines, self.pages) {
            (Some((a, b)), _) if a == b => write!(f, ":{a}"),
            (Some((a, b)), _) => write!(f, ":{a}-{b}"),
            (None, Some((a, b))) if a == b => write!(f, ":p{a}"),
            (None, Some((a, b))) => write!(f, ":p{a}-{b}"),
            (None, None) => Ok(()),
        }
    }
}

impl Serialize for Handle {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Handle {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Handle, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Vectors {
        parse: Vec<ParseCase>,
        strip: Vec<StripCase>,
    }

    #[derive(Deserialize)]
    struct ParseCase {
        text: String,
        ok: bool,
        #[serde(default)]
        turn: Option<u32>,
        #[serde(default)]
        call: Option<u32>,
        #[serde(default)]
        file: Option<u32>,
        #[serde(default)]
        lines: Option<(u32, u32)>,
        #[serde(default)]
        pages: Option<(u32, u32)>,
        #[serde(default)]
        display: Option<String>,
        #[serde(default)]
        line: Option<String>,
    }

    #[derive(Deserialize)]
    struct StripCase {
        text: String,
        handle: Option<String>,
        rest: String,
    }

    fn vectors() -> Vectors {
        let text = include_str!("../../../tests/fixtures/ui/refs.json");
        serde_json::from_str(text).expect("refs.json")
    }

    #[test]
    fn handles_parse_and_print_as_the_fixture_says() {
        for c in vectors().parse {
            let got = c.text.parse::<Handle>();
            assert_eq!(got.is_ok(), c.ok, "{:?}", c.text);
            let Ok(h) = got else { continue };
            assert_eq!(Some(h.turn), c.turn, "{:?}", c.text);
            assert_eq!(h.call, c.call, "{:?}", c.text);
            assert_eq!(h.file, c.file, "{:?}", c.text);
            assert_eq!(h.lines, c.lines, "{:?}", c.text);
            assert_eq!(h.pages, c.pages, "{:?}", c.text);
            assert_eq!(Some(h.to_string()), c.display, "{:?}", c.text);
            assert_eq!(Some(h.line()), c.line, "{:?}", c.text);
            assert_eq!(h.to_string().parse::<Handle>(), Ok(h), "round trip");
        }
    }

    #[test]
    fn a_leading_handle_line_strips_as_the_fixture_says() {
        for c in vectors().strip {
            let (h, rest) = Handle::strip(&c.text);
            assert_eq!(h.map(|h| h.to_string()), c.handle, "{:?}", c.text);
            assert_eq!(rest, c.rest, "{:?}", c.text);
        }
    }

    #[test]
    fn a_handle_is_a_string_on_the_wire() {
        let h = Handle::call(6, 3);
        assert_eq!(serde_json::to_string(&h).unwrap(), "\"#6.3\"");
        assert_eq!(serde_json::from_str::<Handle>("\"#6.3\"").unwrap(), h);
        assert!(serde_json::from_str::<Handle>("\"#0\"").is_err());
        let f = Handle::file(6, 1);
        assert_eq!(serde_json::to_string(&f).unwrap(), "\"#6.f1\"");
    }
}
