//! Text files: their bytes as UTF-8 (plan 3.4). The host runs this itself: there is no
//! parser to attack.

use low_types::FileFacts;

/// `bytes` as UTF-8 with `\n` line ends and no byte-order mark: valid UTF-8, UTF-16 with
/// a byte-order mark, or Windows-1252 without control bytes. `None`: not text.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let s = decode_raw(bytes, false)?;
    Some(normalize(&s))
}

/// The head of a file (its first 64 KiB) looks like text: as [`decode`], except that a
/// UTF-8 or UTF-16 sequence cut at the end of the head does not count against it.
pub fn looks_like_text(head: &[u8]) -> bool {
    decode_raw(head, true).is_some()
}

/// Lines and bytes of a decoded text, for its facts.
pub fn facts(text: &str) -> FileFacts {
    FileFacts {
        lines: Some(count_lines(text)),
        text_bytes: Some(text.len() as u64),
        ..FileFacts::default()
    }
}

/// Lines of `text`: a last line without `\n` counts; an empty text has none.
pub fn count_lines(text: &str) -> u32 {
    let n = text.bytes().filter(|b| *b == b'\n').count()
        + usize::from(!text.is_empty() && !text.ends_with('\n'));
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Lines `a` to `b` of `text`, counting from 1, both included; clamped to the text.
pub fn lines(text: &str, [a, b]: [u32; 2]) -> &str {
    let (a, b) = (a.max(1) as usize, b as usize);
    if b < a {
        return "";
    }
    let mut start = None;
    let mut line = 1usize;
    if a == 1 {
        start = Some(0);
    }
    for (i, c) in text.bytes().enumerate() {
        if c == b'\n' {
            if line == b {
                return &text[start.unwrap_or(i + 1)..=i];
            }
            line += 1;
            if line == a {
                start = Some(i + 1);
            }
        }
    }
    match start {
        Some(s) if s <= text.len() => &text[s..],
        _ => "",
    }
}

fn decode_raw(bytes: &[u8], head: bool) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return utf8(rest, head);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return utf16(rest, false, head);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return utf16(rest, true, head);
    }
    if bytes.contains(&0) {
        return None;
    }
    if let Some(s) = utf8(bytes, head) {
        return Some(s);
    }
    windows_1252(bytes)
}

fn utf8(bytes: &[u8], head: bool) -> Option<String> {
    match std::str::from_utf8(bytes) {
        Ok(s) => text_chars(s).then(|| s.to_string()),
        // A head may end inside a character.
        Err(e) if head && e.error_len().is_none() => {
            let s = std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?;
            text_chars(s).then(|| s.to_string())
        }
        Err(_) => None,
    }
}

/// No control characters but tab, line ends, form feed and escape (ANSI colours in logs).
fn text_chars(s: &str) -> bool {
    !s.chars().any(|c| {
        c == '\0'
            || (c.is_control()
                && !matches!(c, '\t' | '\n' | '\r' | '\x0c' | '\x1b')
                && !('\u{80}'..='\u{9f}').contains(&c))
    })
}

fn utf16(bytes: &[u8], big: bool, head: bool) -> Option<String> {
    let even = if head { bytes.len() & !1 } else { bytes.len() };
    if even % 2 != 0 {
        return None;
    }
    let mut units: Vec<u16> = bytes[..even]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            if big {
                u16::from_be_bytes(*c)
            } else {
                u16::from_le_bytes(*c)
            }
        })
        .collect();
    // A head may end between the two halves of a pair.
    if head && units.last().is_some_and(|u| (0xd800..0xdc00).contains(u)) {
        units.pop();
    }
    let out = String::from_utf16(&units).ok()?;
    text_chars(&out).then_some(out)
}

/// Windows-1252, refused when it has control bytes or one of the five unassigned bytes.
fn windows_1252(bytes: &[u8]) -> Option<String> {
    const HIGH: [char; 32] = [
        '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0',
        '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
    ];
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let c = match b {
            b'\t' | b'\n' | b'\r' | 0x0c | 0x1b => char::from(b),
            0..=0x1f | 0x7f => return None,
            0x80..=0x9f => match HIGH[usize::from(b - 0x80)] {
                '\0' => return None,
                c => c,
            },
            _ => char::from(b),
        };
        out.push(c);
    }
    Some(out)
}

/// Line ends to `\n`; a byte-order mark that survived (a second one) is dropped.
fn normalize(s: &str) -> String {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    if !s.contains('\r') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_three_encodings() {
        assert_eq!(decode(b"\xef\xbb\xbfa\r\nb\rc").unwrap(), "a\nb\nc");
        let le: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("héllo\r\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        assert_eq!(decode(&le).unwrap(), "héllo\n");
        let be: Vec<u8> = [0xfe, 0xff]
            .into_iter()
            .chain("日本".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode(&be).unwrap(), "日本");
        assert_eq!(decode(b"caf\xe9 \x93q\x94").unwrap(), "café “q”");
        assert_eq!(decode(b"a\x81b"), None);
        assert_eq!(decode(b"a\0b"), None);
        assert_eq!(decode(b"a\x01b"), None);
        assert_eq!(decode(b"\x1b[31mred\x1b[0m").unwrap(), "\x1b[31mred\x1b[0m");
    }

    #[test]
    fn a_head_may_end_inside_a_character() {
        let s = "aé".as_bytes();
        assert!(looks_like_text(&s[..2]));
        assert!(
            decode(&s[..2]).is_some(),
            "Windows-1252 takes it as a whole file"
        );
        assert!(looks_like_text(b"\xff\xfea\x00\x00\xd8"));
        assert_eq!(decode(b"\xff\xfea\x00\x00\xd8"), None);
    }

    #[test]
    fn counts_and_cuts_lines() {
        assert_eq!(count_lines(""), 0);
        assert_eq!(count_lines("a"), 1);
        assert_eq!(count_lines("a\n"), 1);
        assert_eq!(count_lines("a\nb"), 2);
        let t = "one\ntwo\nthree\nfour";
        assert_eq!(lines(t, [2, 3]), "two\nthree\n");
        assert_eq!(lines(t, [1, 1]), "one\n");
        assert_eq!(lines(t, [3, 9]), "three\nfour");
        assert_eq!(lines(t, [9, 10]), "");
        assert_eq!(facts(t).lines, Some(4));
    }
}
