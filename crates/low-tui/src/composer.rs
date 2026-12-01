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
    /// What was typed when the history walk began; Down past the newest entry brings it
    /// back, so Up never loses a draft (plan 4.1, C3).
    stash: Option<String>,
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
        self.put("");
        self.end_walk();
    }

    /// A history entry is shown (Up was pressed and nothing typed since).
    pub fn walking(&self) -> bool {
        self.history_pos.is_some()
    }

    /// Typing into a recalled entry makes it the draft: the walk is over.
    fn end_walk(&mut self) {
        self.history_pos = None;
        self.stash = None;
    }

    /// Replace the text, the cursor at its end, leaving the history walk as it is.
    fn put(&mut self, text: &str) {
        self.lines = vec![String::new()];
        self.row = 0;
        self.col = 0;
        for c in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
            if c == '\t' {
                for _ in 0..4 {
                    self.raw_char(' ');
                }
            } else if !c.is_control() || c == '\n' {
                self.raw_char(c);
            }
        }
    }

    fn raw_char(&mut self, c: char) {
        if c == '\n' {
            let line = &mut self.lines[self.row];
            let i = Self::byte_idx(line, self.col);
            let rest = line.split_off(i);
            self.lines.insert(self.row + 1, rest);
            self.row += 1;
            self.col = 0;
            return;
        }
        let line = &mut self.lines[self.row];
        let i = Self::byte_idx(line, self.col);
        line.insert(i, c);
        self.col += 1;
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
        self.end_walk();
        self.raw_char(c);
    }

    pub fn insert_str(&mut self, s: &str) {
        self.end_walk();
        for c in s.replace("\r\n", "\n").replace('\r', "\n").chars() {
            if c == '\t' {
                for _ in 0..4 {
                    self.raw_char(' ');
                }
            } else if !c.is_control() || c == '\n' {
                self.raw_char(c);
            }
        }
    }

    pub fn newline(&mut self) {
        self.end_walk();
        self.raw_char('\n');
    }

    pub fn backspace(&mut self) {
        self.end_walk();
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
        self.end_walk();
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
        self.end_walk();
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
        self.end_walk();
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

    /// Up: move within multi-line text, otherwise recall history, older each time. The
    /// first step keeps what is typed, for [`down`](Self::down). Returns true if handled.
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
            Some(p) => p.saturating_sub(1),
            None => {
                self.stash = Some(self.text());
                self.history.len() - 1
            }
        };
        self.history_pos = Some(pos);
        let entry = self.history[pos].clone();
        self.put(&entry);
        true
    }

    /// Down: move within multi-line text, otherwise a newer history entry; past the
    /// newest, what was typed before the walk.
    pub fn down(&mut self) -> bool {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.line_len(self.row));
            return true;
        }
        match self.history_pos {
            Some(p) if p + 1 < self.history.len() => {
                self.history_pos = Some(p + 1);
                let entry = self.history[p + 1].clone();
                self.put(&entry);
                true
            }
            Some(_) => {
                let draft = self.stash.take().unwrap_or_default();
                self.history_pos = None;
                self.put(&draft);
                true
            }
            None => false,
        }
    }

    /// Replace the text (a draft carried over, a completion); the history walk is over.
    pub fn set_text(&mut self, text: &str) {
        self.end_walk();
        self.put(text);
    }

    /// The cursor: its line, and its character in that line.
    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }

    /// The first line's first word (up to white space): the command a message starts with.
    pub fn first_word(&self) -> &str {
        let line = &self.lines[0];
        line.split(char::is_whitespace).next().unwrap_or("")
    }

    /// Put `word` in place of the first line's first word, with one space after it, and the
    /// cursor after that space (a command chosen in the menu).
    pub fn replace_first_word(&mut self, word: &str) {
        self.end_walk();
        let line = &self.lines[0];
        let end = line.find(char::is_whitespace).unwrap_or(line.len());
        let rest = line[end..].strip_prefix(' ').unwrap_or(&line[end..]);
        let new = format!("{word} {rest}");
        self.lines[0] = new;
        self.row = 0;
        self.col = word.chars().count() + 1;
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
    fn the_first_word_is_replaced_with_a_space_after_it() {
        let mut c = Composer::new();
        c.insert_str("/co");
        assert_eq!(c.first_word(), "/co");
        c.replace_first_word("/compact");
        assert_eq!(c.text(), "/compact ");
        assert_eq!(c.cursor(), (0, 9));
        c.set_text("/xyz src/lib.rs\nmore");
        c.replace_first_word("/attach");
        assert_eq!(c.text(), "/attach src/lib.rs\nmore");
        assert_eq!(c.cursor(), (0, 8));
    }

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
        assert!(c.down());
        assert_eq!(c.text(), "", "past the newest: the empty box again");
        assert!(!c.walking());
    }

    /// C3: Up on a typed draft walks the history and Down past the newest brings the
    /// draft back; typing into a recalled entry makes it the draft.
    #[test]
    fn a_draft_survives_the_history_walk() {
        let mut c = Composer::new();
        c.insert_str("first");
        c.take();
        c.insert_str("half a thought");
        for _ in 0..5 {
            assert!(c.up());
        }
        assert_eq!(c.text(), "first");
        assert!(c.down());
        assert_eq!(c.text(), "half a thought");
        assert!(!c.down(), "nothing newer");
        assert_eq!(c.text(), "half a thought");
        c.up();
        c.insert_char('!');
        assert_eq!(c.text(), "first!");
        assert!(!c.walking());
        assert!(!c.down());
        assert_eq!(c.text(), "first!");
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
