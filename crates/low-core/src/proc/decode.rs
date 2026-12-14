//! Output read in chunks, decoded as UTF-8 across them.

/// A stream of bytes decoded as UTF-8, chunk by chunk: a character cut between two reads
/// waits for the rest (at most three bytes are held). Bytes that are not UTF-8 become
/// U+FFFD, as with `String::from_utf8_lossy`.
#[derive(Default)]
pub struct Utf8Stream {
    held: Vec<u8>,
}

impl Utf8Stream {
    /// The text of `bytes`, after what was held; an unfinished character at the end is held.
    pub fn push(&mut self, bytes: &[u8]) -> String {
        let data = if self.held.is_empty() {
            bytes.to_vec()
        } else {
            let mut d = std::mem::take(&mut self.held);
            d.extend_from_slice(bytes);
            d
        };
        let mut out = String::with_capacity(data.len());
        let mut rest = data.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    break;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    out.push_str(std::str::from_utf8(good).unwrap_or_default());
                    match e.error_len() {
                        Some(n) => {
                            out.push(char::REPLACEMENT_CHARACTER);
                            rest = &bad[n..];
                        }
                        // The input ends inside a character.
                        None => {
                            self.held = bad.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        out
    }

    /// At the stream's end: what is still held, which can only be a cut character.
    pub fn finish(&mut self) -> String {
        let s = String::from_utf8_lossy(&self.held).into_owned();
        self.held.clear();
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cut_keeps_the_characters() {
        let text = "aé€😀 z";
        let bytes = text.as_bytes();
        for cut in 0..=bytes.len() {
            let mut d = Utf8Stream::default();
            let mut got = d.push(&bytes[..cut]);
            got.push_str(&d.push(&bytes[cut..]));
            got.push_str(&d.finish());
            assert_eq!(got, text, "cut at {cut}");
        }
    }

    #[test]
    fn bytes_that_are_not_utf8_read_as_from_utf8_lossy_does() {
        for raw in [
            &b"ok\xffno"[..],
            b"\xc3(",
            b"\xe2\x82",
            b"\xf0\x9f\x98",
            b"a\xed\xa0\x80b",
        ] {
            let mut d = Utf8Stream::default();
            let got = d.push(raw) + &d.finish();
            assert_eq!(got, String::from_utf8_lossy(raw), "{raw:?}");
        }
    }
}
