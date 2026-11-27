//! A small multi-line text editor for the message box.

use unicode_width::UnicodeWidthChar;

#[derive(Default, Clone, Debug)]
pub struct Composer {
    /// Lines of text (never empty: at least one line).
    lines: Vec<String>,
    /// Cursor: line index and char index within the line.
    row: usize,
    col: usize,
    history: Vec<String>,
    history_pos: Option<usize>,
}

impl Composer {
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
            ..Default::default()
        }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    pub fn clear(&mut self) {
        self.lines = vec![String::new()];
        self.row = 0;
        self.col = 0;
        self.history_pos = None;
    }

    /// Take the text for sending and remember it in the history.
    pub fn take(&mut self) -> String {
        let t = self.text();
        if !t.trim().is_empty() && self.history.last() != Some(&t) {
            self.history.push(t.clone());
        }
        self.clear();
        t
    }

    fn byte_idx(line: &str, col: usize) -> usize {
        line.char_indices()
            .nth(col)
            .map(|(i, _)| i)
            .unwrap_or(line.len())
    }

    fn line_len(&self, row: usize) -> usize {
        self.lines[row].chars().count()
    }

    pub fn insert_char(&mut self, c: char) {
        if c == '\n' {
            self.newline();
            return;
        }
        let line = &mut self.lines[self.row];
        let i = Self::byte_idx(line, self.col);
        line.insert(i, c);
        self.col += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        for c in s.replace("\r\n", "\n").replace('\r', "\n").chars() {
            if c == '\t' {
                for _ in 0..4 {
                    self.insert_char(' ');
                }
            } else if !c.is_control() || c == '\n' {
                self.insert_char(c);
            }
        }
    }

    pub fn newline(&mut self) {
        let line = &mut self.lines[self.row];
        let i = Self::byte_idx(line, self.col);
        let rest = line.split_off(i);
        self.lines.insert(self.row + 1, rest);
        self.row += 1;
        self.col = 0;
    }

    pub fn backspace(&mut self) {
        if self.col > 0 {
            let line = &mut self.lines[self.row];
            let i = Self::byte_idx(line, self.col - 1);
            line.remove(i);
            self.col -= 1;
        } else if self.row > 0 {
            let cur = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.line_len(self.row);
            self.lines[self.row].push_str(&cur);
        }
    }

    pub fn delete(&mut self) {
        if self.col < self.line_len(self.row) {
            let line = &mut self.lines[self.row];
            let i = Self::byte_idx(line, self.col);
            line.remove(i);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
    }

    /// Delete the word before the cursor (Ctrl+W / Alt+Backspace).
    pub fn delete_word(&mut self) {
        if self.col == 0 {
            self.backspace();
            return;
        }
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        let mut start = self.col;
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        let line: String = chars[..start]
            .iter()
            .chain(chars[self.col..].iter())
            .collect();
        self.lines[self.row] = line;
        self.col = start;
    }

    /// Delete from the cursor to the start of the line (Ctrl+U).
    pub fn delete_to_start(&mut self) {
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        self.lines[self.row] = chars[self.col..].iter().collect();
        self.col = 0;
    }

    pub fn left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.line_len(self.row);
        }
    }

    pub fn right(&mut self) {
        if self.col < self.line_len(self.row) {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn word_left(&mut self) {
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        if self.col == 0 {
            self.left();
            return;
        }
        let mut c = self.col;
        while c > 0 && chars[c - 1].is_whitespace() {
            c -= 1;
        }
        while c > 0 && !chars[c - 1].is_whitespace() {
            c -= 1;
        }
        self.col = c;
    }

    pub fn word_right(&mut self) {
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        if self.col >= chars.len() {
            self.right();
            return;
        }
        let mut c = self.col;
        while c < chars.len() && !chars[c].is_whitespace() {
            c += 1;
        }
        while c < chars.len() && chars[c].is_whitespace() {
            c += 1;
        }
        self.col = c;
    }

    pub fn home(&mut self) {
        self.col = 0;
    }

    pub fn end(&mut self) {
        self.col = self.line_len(self.row);
    }

    /// Up: move within multi-line text, otherwise recall history. Returns true if handled.
    pub fn up(&mut self) -> bool {
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(self.line_len(self.row));
            return true;
        }
        if self.history.is_empty() {
            return false;
        }
        let pos = match self.history_pos {
            Some(0) => 0,
            Some(p) => p - 1,
            None => self.history.len() - 1,
        };
        self.history_pos = Some(pos);
        self.set_text(&self.history[pos].clone());
        true
    }

    pub fn down(&mut self) -> bool {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.line_len(self.row));
            return true;
        }
        match self.history_pos {
            Some(p) if p + 1 < self.history.len() => {
                self.history_pos = Some(p + 1);
                self.set_text(&self.history[p + 1].clone());
                true
            }
            Some(_) => {
                self.clear();
                true
            }
            None => false,
        }
    }

    pub fn set_text(&mut self, text: &str) {
        let pos = self.history_pos;
        self.clear();
        self.insert_str(text);
        self.history_pos = pos;
    }

    /// Visual rows for a given width, with the cursor's visual (row, col).
    pub fn layout(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        let width = width.max(4);
        let mut rows = Vec::new();
        let mut cursor = (0, 0);
        for (li, line) in self.lines.iter().enumerate() {
            let mut cur = String::new();
            let mut w = 0;
            let mut col_in_line = 0;
            if li == self.row && self.col == 0 {
                cursor = (rows.len(), 0);
            }
            for ch in line.chars() {
                let cw = ch.width().unwrap_or(0);
                if w + cw > width {
                    rows.push(std::mem::take(&mut cur));
                    w = 0;
                }
                cur.push(ch);
                w += cw;
                col_in_line += 1;
                if li == self.row && col_in_line == self.col {
                    cursor = (rows.len(), w);
                }
            }
            if li == self.row && self.col > 0 && cursor.1 >= width {
                rows.push(std::mem::take(&mut cur));
                cursor = (rows.len(), 0);
                rows.push(String::new());
                continue;
            }
            rows.push(cur);
        }
        (rows, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_and_newlines() {
        let mut c = Composer::new();
        c.insert_str("hello world");
        c.word_left();
        c.insert_str("big ");
        assert_eq!(c.text(), "hello big world");
        c.end();
        c.newline();
        c.insert_str("second");
        assert_eq!(c.text(), "hello big world\nsecond");
        c.home();
        c.backspace();
        assert_eq!(c.text(), "hello big worldsecond");
        c.delete_word();
        assert_eq!(c.text(), "hello big second");
    }

    #[test]
    fn history_recall() {
        let mut c = Composer::new();
        c.insert_str("first");
        c.take();
        c.insert_str("second");
        c.take();
        assert!(c.up());
        assert_eq!(c.text(), "second");
        assert!(c.up());
        assert_eq!(c.text(), "first");
        assert!(c.down());
        assert_eq!(c.text(), "second");
    }

    #[test]
    fn layout_wraps_and_tracks_cursor() {
        let mut c = Composer::new();
        c.insert_str("abcdefghij");
        let (rows, cur) = c.layout(4);
        assert_eq!(rows, vec!["abcd", "efgh", "ij"]);
        assert_eq!(cur, (2, 2));
    }
}
