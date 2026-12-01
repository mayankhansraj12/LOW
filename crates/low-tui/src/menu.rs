//! The command menu (ui-spec.md 5.17): `/` at the start of the message lists the commands
//! above the message box, as the apps' composers do, with the same words and keys
//! (`low_view::slash`).
//!
//! It filters as the command's name is typed (by prefix, then by the letters in order); ↑
//! and ↓ move, wrapping; Tab or Enter puts the chosen command in place of what is typed (Enter
//! on a command typed in full runs it); Esc closes it until the name changes. Tab on a name no command has lists them all. At most eight rows show, then the
//! list scrolls; a click picks a row.
//!
//! Its second stage: once a command that takes an argument is in (`/model `), the same menu
//! lists that argument's choices ([`low_view::slash::arg_menu`]), filtered by what follows
//! the space. ↑ ↓ move, Enter runs the command with the choice, Tab puts it in, Esc closes
//! it until the command changes; a click runs a choice.

use low_view::slash;
use ratatui::layout::Rect;

/// A command the menu offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// With its slash: `/compact`.
    pub name: String,
    pub args: String,
    pub about: String,
}

/// The rows the menu shows at most before it scrolls.
pub const ROWS: usize = 8;

/// The menu as it is open now: for the first word `word`, the commands that match `query`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub word: String,
    pub query: String,
    pub items: Vec<Item>,
    pub selected: usize,
}

/// The menu's state between keys and draws.
#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub selected: usize,
    /// What the selection belongs to; another query selects the first item.
    selected_for: Option<(String, bool)>,
    /// Esc closed it for this word: it stays closed until the word changes.
    pub dismissed: Option<String>,
    /// Tab on an unknown command: every command, for this word.
    pub all_for: Option<String>,
    /// Where its rows were drawn, and the item (the choice, in the second stage) on each.
    pub drawn: Option<(Rect, Vec<Option<usize>>)>,
    /// The second stage: the choice selected, among the choices.
    pub arg_selected: usize,
    /// What the second stage's selection belongs to: the command and what is typed after it.
    arg_for: Option<(String, String)>,
    /// ↑ ↓ or the wheel moved the second stage's selection since it was last reset.
    pub arg_touched: bool,
    /// Esc closed the second stage for this command: closed until the command changes.
    pub arg_dismissed: Option<String>,
}

/// The menu's second stage as it is open now: a command's choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    /// The command's first word as typed (`/reasoning`), and the choices of its built-in
    /// name.
    pub word: String,
    pub menu: slash::ArgMenu,
    /// Where the argument being chosen starts in the line (bytes): the rest of the line
    /// after the command, or `/attach`'s last word.
    pub start: usize,
    /// What is typed of it.
    pub typed: String,
    /// The choice selected, among `menu.choices()`.
    pub selected: usize,
    /// The selection was moved since what is typed last changed.
    pub touched: bool,
}

impl Menu {
    /// The menu for the message's first word `word` with the cursor `cursor` in it (its
    /// character, `None` when the cursor is elsewhere), over `all` commands; `None` when it
    /// is closed. `known` says the word names a command already (an alias the menu does not
    /// list closes it rather than saying nothing matches).
    pub fn open(
        &mut self,
        word: &str,
        cursor: Option<usize>,
        all: &[Item],
        known: bool,
    ) -> Option<Open> {
        if !word.starts_with('/') || word.starts_with("//") {
            self.reset();
            return None;
        }
        if self.dismissed.as_deref().is_some_and(|d| d != word) {
            self.dismissed = None;
        }
        if self.all_for.as_deref().is_some_and(|a| a != word) {
            self.all_for = None;
        }
        let every = self.all_for.is_some();
        let query: String = match cursor {
            _ if every => String::new(),
            Some(c) if c >= 1 => word.chars().skip(1).take(c - 1).collect(),
            _ => return None,
        };
        if self.dismissed.is_some() {
            return None;
        }
        let items: Vec<Item> = slash::rank(&query, all, |i| i.name.as_str())
            .into_iter()
            .cloned()
            .collect();
        if items.is_empty() && known {
            return None;
        }
        let key = (query.clone(), every);
        if self.selected_for.as_ref() != Some(&key) {
            self.selected = 0;
            self.selected_for = Some(key);
        }
        if self.selected >= items.len() {
            self.selected = 0;
        }
        Some(Open {
            word: word.to_string(),
            query,
            items,
            selected: self.selected,
        })
    }

    /// Up (`-1`) or Down (`1`), wrapping.
    pub fn step(&mut self, by: isize, n: usize) {
        if n == 0 {
            return;
        }
        self.selected = (self.selected as isize + by).rem_euclid(n as isize) as usize;
    }

    fn reset(&mut self) {
        self.selected_for = None;
        self.dismissed = None;
        self.all_for = None;
        self.drawn = None;
    }

    /// The second stage for the command `word`, with `typed` after it from `start`: the
    /// selection kept while what is typed stays, else the value in effect (nothing typed)
    /// or the first choice. `None` while Esc keeps it closed.
    pub fn args(
        &mut self,
        word: &str,
        menu: slash::ArgMenu,
        start: usize,
        typed: &str,
    ) -> Option<Args> {
        if self.arg_dismissed.as_deref().is_some_and(|d| d != word) {
            self.arg_dismissed = None;
        }
        if self.arg_dismissed.is_some() {
            return None;
        }
        let n = menu.choices().len();
        let key = (word.to_string(), typed.to_string());
        if self.arg_for.as_ref() != Some(&key) {
            self.arg_selected = if typed.is_empty() {
                menu.current().unwrap_or(0)
            } else {
                0
            };
            self.arg_touched = false;
            self.arg_for = Some(key);
        }
        if self.arg_selected >= n {
            self.arg_selected = 0;
        }
        Some(Args {
            word: word.to_string(),
            menu,
            start,
            typed: typed.to_string(),
            selected: self.arg_selected,
            touched: self.arg_touched,
        })
    }

    /// Up (`-1`) or Down (`1`) in the second stage, wrapping.
    pub fn arg_step(&mut self, by: isize, n: usize) {
        if n == 0 {
            return;
        }
        self.arg_selected = (self.arg_selected as isize + by).rem_euclid(n as isize) as usize;
        self.arg_touched = true;
    }

    /// The second stage is not open: what it kept is forgotten, so it opens afresh.
    pub fn args_closed(&mut self) {
        self.arg_for = None;
        self.arg_touched = false;
    }

    /// The item drawn at screen row `row` (a choice in the second stage), if the menu's
    /// rows hold one there.
    pub fn item_at(&self, column: u16, row: u16) -> Option<usize> {
        let (rect, items) = self.drawn.as_ref()?;
        let at = ratatui::layout::Position::new(column, row);
        if !rect.contains(at) {
            return None;
        }
        items.get(usize::from(row - rect.y)).copied().flatten()
    }

    /// Whether the point is on the menu (its rows).
    pub fn contains(&self, column: u16, row: u16) -> bool {
        self.drawn
            .as_ref()
            .is_some_and(|(r, _)| r.contains(ratatui::layout::Position::new(column, row)))
    }
}

/// The first item shown, so that `selected` is one of `rows` rows.
pub fn first_shown(selected: usize, rows: usize) -> usize {
    if rows == 0 {
        0
    } else {
        selected.saturating_sub(rows - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<Item> {
        slash::COMMANDS
            .iter()
            .filter(|c| c.0.starts_with('/'))
            .map(|(n, a, d)| Item {
                name: n.to_string(),
                args: a.to_string(),
                about: d.to_string(),
            })
            .collect()
    }

    fn names(o: &Open) -> Vec<&str> {
        o.items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn a_slash_lists_every_command_and_typing_filters() {
        let all = items();
        let mut m = Menu::default();
        let o = m.open("/", Some(1), &all, false).unwrap();
        assert_eq!(o.items.len(), all.len());
        let o = m.open("/co", Some(3), &all, false).unwrap();
        assert_eq!(names(&o), ["/context", "/compact"]);
        // Only while the cursor is in the word.
        assert!(m.open("/co", None, &all, false).is_none());
        // Nothing matches: one disabled row says so; an alias closes it.
        assert!(
            m.open("/xyz", Some(4), &all, false)
                .unwrap()
                .items
                .is_empty()
        );
        assert!(m.open("/ask", Some(4), &all, true).is_none());
        assert!(m.open("//x", Some(3), &all, false).is_none());
        assert!(m.open("hello", Some(3), &all, false).is_none());
    }

    #[test]
    fn esc_closes_it_until_the_word_changes_and_tab_lists_them_all() {
        let all = items();
        let mut m = Menu {
            dismissed: Some("/co".into()),
            ..Default::default()
        };
        assert!(m.open("/co", Some(3), &all, false).is_none());
        assert!(m.open("/com", Some(4), &all, false).is_some());
        m.all_for = Some("/xyz".into());
        let o = m.open("/xyz", None, &all, false).unwrap();
        assert_eq!(o.items.len(), all.len());
        assert!(
            m.open("/xy", Some(3), &all, false)
                .unwrap()
                .items
                .is_empty()
        );
    }

    #[test]
    fn the_selection_wraps_and_resets_with_the_query() {
        let all = items();
        let mut m = Menu::default();
        m.open("/", Some(1), &all, false);
        m.step(-1, all.len());
        assert_eq!(
            m.open("/", Some(1), &all, false).unwrap().selected,
            all.len() - 1
        );
        m.step(1, all.len());
        assert_eq!(m.selected, 0);
        m.step(1, all.len());
        assert_eq!(m.open("/", Some(1), &all, false).unwrap().selected, 1);
        assert_eq!(m.open("/c", Some(2), &all, false).unwrap().selected, 0);
        assert_eq!(first_shown(0, 8), 0);
        assert_eq!(first_shown(10, 8), 3);
    }
}
