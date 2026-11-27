//! Minimal Server-Sent Events parser (WHATWG event-stream subset).
//!
//! Bytes are buffered until a full line is available, so multi-byte UTF-8 characters
//! split across network chunks are never corrupted.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    start: usize,
    event: Option<String>,
    data: String,
    has_data: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes; returns every event completed by them.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(rel) = self.buf[self.start..].iter().position(|&b| b == b'\n') {
            let end = self.start + rel;
            let mut line = &self.buf[self.start..end];
            if line.last() == Some(&b'\r') {
                line = &line[..line.len() - 1];
            }
            let line = String::from_utf8_lossy(line).into_owned();
            self.start = end + 1;
            self.handle_line(&line, &mut out);
        }
        // Compact the buffer once consumed bytes dominate.
        if self.start > 0 && self.start * 2 >= self.buf.len() {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        out
    }

    /// Flush a final event that was not followed by a blank line.
    pub fn finish(&mut self) -> Option<SseEvent> {
        if self.start < self.buf.len() {
            let rest = String::from_utf8_lossy(&self.buf[self.start..]).into_owned();
            self.buf.clear();
            self.start = 0;
            let mut out = Vec::new();
            self.handle_line(rest.trim_end_matches('\r'), &mut out);
            if let Some(e) = out.pop() {
                return Some(e);
            }
        }
        self.dispatch()
    }

    fn handle_line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if let Some(e) = self.dispatch() {
                out.push(e);
            }
            return;
        }
        if line.starts_with(':') {
            return; // comment / keep-alive
        }
        let (field, value) = match line.find(':') {
            Some(i) => {
                let v = &line[i + 1..];
                (&line[..i], v.strip_prefix(' ').unwrap_or(v))
            }
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            _ => {} // id, retry: not needed
        }
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        if !self.has_data && self.event.is_none() {
            return None;
        }
        self.has_data = false;
        Some(SseEvent {
            event: self.event.take(),
            data: std::mem::take(&mut self.data),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(input: &[u8], split: usize) -> Vec<SseEvent> {
        let mut p = SseParser::new();
        let mut out = Vec::new();
        for chunk in input.chunks(split.max(1)) {
            out.extend(p.push(chunk));
        }
        out.extend(p.finish());
        out
    }

    #[test]
    fn parses_events_at_every_split_point() {
        let input = "event: message_start\ndata: {\"a\":1}\n\n: keep-alive\n\ndata: {\"t\":\"héllo ✓\"}\r\n\r\ndata: [DONE]\n\n";
        let want = vec![
            SseEvent {
                event: Some("message_start".into()),
                data: "{\"a\":1}".into(),
            },
            SseEvent {
                event: None,
                data: "{\"t\":\"héllo ✓\"}".into(),
            },
            SseEvent {
                event: None,
                data: "[DONE]".into(),
            },
        ];
        for split in 1..input.len() {
            assert_eq!(feed_all(input.as_bytes(), split), want, "split at {split}");
        }
    }

    #[test]
    fn multi_line_data_is_joined() {
        let got = feed_all(b"data: a\ndata: b\n\n", 3);
        assert_eq!(got[0].data, "a\nb");
    }

    #[test]
    fn trailing_event_without_blank_line_is_flushed() {
        let got = feed_all(b"data: tail", 4);
        assert_eq!(
            got,
            vec![SseEvent {
                event: None,
                data: "tail".into()
            }]
        );
    }
}
