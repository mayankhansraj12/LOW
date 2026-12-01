//! The frame around the pages: the header, the sections, the rules, the foot, the status
//! line and the key hints (plan-tui-settings 2.3).

use super::layout::{self, Parts};
use super::{Chrome, Focus, Popup, Screen, editors, inspect, list, popup};
use crate::mark::{self, Light};
use crate::style::Palette;
use low_view::app::settings::Scope;
use low_view::app::terminal::{self, Page};
use low_view::words;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

/// What the last draw put where, for the mouse.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hits {
    pub rows: Vec<(Rect, String)>,
    pub nav: Vec<(Rect, usize)>,
    /// The rows part's height, for PgUp and PgDn.
    pub rows_height: u16,
}

impl Hits {
    pub fn row_at(&self, x: u16, y: u16) -> Option<String> {
        let at = ratatui::layout::Position::new(x, y);
        self.rows
            .iter()
            .find(|(r, _)| r.contains(at))
            .map(|(_, id)| id.clone())
    }

    pub fn nav_at(&self, x: u16, y: u16) -> Option<usize> {
        let at = ratatui::layout::Position::new(x, y);
        self.nav
            .iter()
            .find(|(r, _)| r.contains(at))
            .map(|(_, i)| *i)
    }
}

/// The keys of the screen, for `?`.
pub(crate) const KEYS: &[&str] = &[
    "↑ ↓  move            PgUp PgDn  a page     Home End  first and last",
    "→ Enter  into a section's rows             ←  back to the sections",
    "Tab  the other part  [ ]  previous and next section",
    "Enter  the row's action   Space  switch a toggle",
    "r  reset to the default   e  open the file   s  scope",
    "i  everything about the row   /  search   F5  read again",
    "Esc  back   q  close Settings",
    "",
    "●  changed from the default   ~  being saved   ✗  not saved",
];

/// A glyph, or its ASCII form.
pub(crate) fn g(ascii: bool, uni: &'static str, asc: &'static str) -> &'static str {
    if ascii { asc } else { uni }
}

fn sp(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(text.into(), style)
}

/// `text` cut to `width` cells, with `…` when it was longer.
pub(crate) fn cut(text: &str, width: usize, ascii: bool) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let ell = g(ascii, "…", "...");
    let mut out = String::new();
    for c in text.chars() {
        let next = format!("{out}{c}");
        if next.width() + ell.width() > width {
            break;
        }
        out = next;
    }
    out + ell
}

/// `text` wrapped at word ends to `width` cells.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

pub(crate) fn draw(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    s.cursor = None;
    s.hit = Hits::default();
    f.render_widget(Block::new().style(pal.base()), area);
    if layout::too_small(area) {
        let mid = area.y + area.height / 2;
        for (i, t) in [words::TOO_SMALL, words::ESC_RETURNS].iter().enumerate() {
            let y = (mid + i as u16).saturating_sub(1);
            if y < area.y + area.height {
                let line =
                    Paragraph::new(cut(t, area.width as usize, chrome.ascii)).style(pal.text());
                f.render_widget(line, Rect::new(area.x, y, area.width, 1));
            }
        }
        return;
    }
    let page = s.term.page;
    let fr = layout::frame(area, page.is_screen());
    s.hit.rows_height = fr.rows.height;
    header(s, f, fr.header, pal, chrome);
    rules(f, &fr, pal, chrome);
    if fr.nav.width > 0 {
        nav(s, f, fr.nav, pal, chrome);
    }
    let items = s.items();
    s.settle(&items);
    match page {
        Page::Models(_) => super::models::draw(s, f, fr.rows, pal, chrome),
        Page::Usage => super::usage::draw(s, f, fr.rows, pal, chrome),
        _ => list::draw(s, &items, f, fr.rows, pal, chrome),
    }
    let item = s.current(&items);
    let detail = item
        .as_ref()
        .map(|i| terminal::detail(&s.model, &s.term, i));
    if fr.inspector.width > 0
        && let Some(d) = &detail
    {
        inspect::draw(d, f, fr.inspector, pal, chrome);
    }
    foot(s, f, &fr, detail.as_ref(), pal, chrome);
    hints(s, f, fr.hints, pal, chrome);
    match &s.popup {
        Some(Popup::Choice { editor, at, .. }) => {
            editors::draw_choice(f, fr.rows, editor, *at, pal, chrome)
        }
        Some(Popup::Confirm { confirm, .. }) => popup::confirm(f, fr.rows, confirm, pal, chrome),
        Some(Popup::Text { title, lines }) => popup::text(f, fr.rows, title, lines, pal),
        _ => {}
    }
}

fn header(s: &Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let page = s.term.page;
    let crumb = if page.is_screen() {
        page.title().to_string()
    } else {
        format!(
            "{} {} {}",
            words::SETTINGS,
            g(chrome.ascii, "›", ">"),
            page.title()
        )
    };
    let bars = if chrome.ascii {
        mark::ASCII_BARS.to_string()
    } else {
        mark::bars(mark::CELLS)
    };
    let light = if chrome.waiting {
        Light::Waiting
    } else if chrome.busy {
        Light::Busy
    } else if chrome.failed {
        Light::Failed
    } else {
        Light::Idle
    };
    let mut left = vec![sp(" ", pal.text()), sp(bars, pal.text())];
    if chrome.session {
        let style = match light {
            Light::Idle => pal.muted(),
            Light::Busy => pal.accent(),
            Light::Waiting => pal.warning(),
            Light::Failed => pal.error(),
        };
        left.push(sp(mark::light(light, chrome.ascii), style));
    }
    left.push(sp(" low  ", pal.text().add_modifier(Modifier::BOLD)));
    left.push(sp(crumb, pal.text()));
    let st = &s.model.settings;
    let scope = match st.scope {
        Scope::ProjectLocal => words::SCOPE_LOCAL.to_string(),
        _ => words::SCOPE_USER.to_string(),
    };
    let mut right = Vec::new();
    if !page.is_screen() {
        right.push(sp(scope, pal.muted()));
    }
    if chrome.session {
        right.push(sp("   ", pal.text()));
        right.push(sp(g(chrome.ascii, "●", "*"), pal.muted()));
        right.push(sp(format!(" {} ", chrome.mode), pal.text()));
    } else {
        right.push(sp(" ", pal.text()));
    }
    let used: usize = left.iter().chain(&right).map(|s| s.content.width()).sum();
    let pad = (area.width as usize).saturating_sub(used);
    left.push(sp(" ".repeat(pad), pal.text()));
    left.extend(right);
    f.render_widget(Paragraph::new(Line::from(left)), area);
}

fn rules(f: &mut Frame, fr: &layout::Frame, pal: &Palette, chrome: &Chrome) {
    let h = g(chrome.ascii, "─", "-");
    let line = |at: Rect, joint: &str| {
        let mut out = String::new();
        for x in at.x..at.x + at.width {
            let split = (fr.nav.width > 0 && x == fr.nav.x + fr.nav.width)
                || (fr.inspector.width > 0 && x + 1 == fr.inspector.x);
            out.push_str(if split { joint } else { h });
        }
        out
    };
    let (top, bottom) = if chrome.ascii {
        ("+", "+")
    } else {
        ("┬", "┴")
    };
    f.render_widget(
        Paragraph::new(line(fr.top_rule, top)).style(pal.border()),
        fr.top_rule,
    );
    f.render_widget(
        Paragraph::new(line(fr.bottom_rule, bottom)).style(pal.border()),
        fr.bottom_rule,
    );
    let v = g(chrome.ascii, "│", "|");
    let mut seps = Vec::new();
    if fr.nav.width > 0 {
        seps.push(fr.nav.x + fr.nav.width);
    }
    if fr.inspector.width > 0 {
        seps.push(fr.inspector.x - 1);
    }
    for x in seps {
        for y in fr.rows.y..fr.rows.y + fr.rows.height {
            f.render_widget(Paragraph::new(v).style(pal.border()), Rect::new(x, y, 1, 1));
        }
    }
}

fn nav(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let w = area.width as usize;
    let mut y = area.y;
    let end = area.y + area.height;
    let search = if s.focus == super::Focus::Search || !s.query.is_empty() {
        format!(" / {}", s.query)
    } else {
        format!(" / {}", words::SEARCH_SETTINGS)
    };
    let search_style = if s.focus == Focus::Search {
        pal.text()
    } else {
        pal.muted()
    };
    f.render_widget(
        Paragraph::new(cut(&search, w, chrome.ascii)).style(search_style),
        Rect::new(area.x, y, area.width, 1),
    );
    if s.focus == Focus::Search {
        let x = area.x + (3 + s.query.width()).min(w.saturating_sub(1)) as u16;
        s.cursor = Some((x, y));
    }
    y += 1;
    let bar = g(chrome.ascii, "▌", ">");
    for (i, page) in terminal::NAV.iter().enumerate() {
        if page.is_screen() && !terminal::NAV[i - 1].is_screen() {
            if y >= end {
                break;
            }
            let rule = format!(" {}", g(chrome.ascii, "─", "-").repeat(w.saturating_sub(2)));
            f.render_widget(
                Paragraph::new(rule).style(pal.border()),
                Rect::new(area.x, y, area.width, 1),
            );
            y += 1;
        }
        if y >= end {
            break;
        }
        let on = i == s.nav_at;
        let text = format!("{} {}", if on { bar } else { " " }, page.title());
        let mut style = pal.text();
        if on && s.focus == Focus::Nav {
            style = pal.selected();
        } else if on {
            style = style.add_modifier(Modifier::BOLD);
        }
        let rect = Rect::new(area.x, y, area.width, 1);
        f.render_widget(
            Paragraph::new(cut(&text, w, chrome.ascii)).style(style),
            rect,
        );
        if on && s.focus == Focus::Nav {
            s.cursor = Some((area.x + 2, y));
        }
        s.hit.nav.push((rect, i));
        y += 1;
    }
}

fn foot(
    s: &Screen,
    f: &mut Frame,
    fr: &layout::Frame,
    detail: Option<&terminal::Detail>,
    pal: &Palette,
    chrome: &Chrome,
) {
    let w = fr.foot.width as usize;
    let line = |f: &mut Frame, i: u16, text: &str, style: Style| {
        if i < fr.foot.height {
            let r = Rect::new(fr.foot.x, fr.foot.y + i, fr.foot.width, 1);
            f.render_widget(Paragraph::new(cut(text, w, chrome.ascii)).style(style), r);
        }
    };
    if let Some(st) = &s.status {
        line(f, 0, &format!(" {st}"), pal.text());
        return;
    }
    if fr.parts == Parts::Three {
        return;
    }
    let Some(d) = detail else { return };
    let (help, facts) = terminal::foot(d);
    let more = format!(" {}", words::I_MORE);
    let room = w.saturating_sub(1 + more.width() + 1);
    let help = if help.width() > w.saturating_sub(2) {
        format!(" {}{more}", cut(&help, room, chrome.ascii))
    } else {
        format!(" {help}")
    };
    line(f, 0, &help, pal.muted());
    let mark = if d.notes.iter().any(|n| n.contains(words::CHANGED)) {
        format!("{} ", g(chrome.ascii, "●", "*"))
    } else {
        String::new()
    };
    line(f, 1, &format!(" {mark}{facts}"), pal.muted());
}

fn hints(s: &Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let arrows = g(chrome.ascii, "↑↓", "up/down");
    let enter = match s.term.page {
        Page::Section(low_view::app::settings::Section::General) => "choose",
        _ => "change",
    };
    let parts: Vec<String> = match (&s.popup, s.focus) {
        (Some(Popup::Confirm { .. }), _) => vec!["y yes".into(), "any other key cancels".into()],
        (Some(Popup::Field { .. }), _) => vec![
            "Enter save".into(),
            format!("{arrows} one more or less"),
            "Esc cancel".into(),
        ],
        (Some(Popup::Choice { .. }), _) => {
            vec![
                format!("{arrows} move"),
                "Enter choose".into(),
                "Esc cancel".into(),
            ]
        }
        (Some(Popup::Text { .. }), _) => vec!["any key closes".into()],
        (None, Focus::Search) => vec![
            "type to search".into(),
            format!("{arrows} move"),
            "Enter go there".into(),
            "Esc back".into(),
        ],
        (None, _) => {
            let mut v = vec![
                format!("{arrows} move"),
                format!("Enter {enter}"),
                "r reset".into(),
                "s scope".into(),
                "e open config.toml".into(),
            ];
            if area.width >= layout::THREE_PARTS {
                v.push("/ search".into());
            }
            v.push("? keys".into());
            v.push("Esc back".into());
            v
        }
    };
    let text = format!(" {}", parts.join("  "));
    f.render_widget(
        Paragraph::new(cut(&text, area.width as usize, chrome.ascii)).style(pal.muted()),
        area,
    );
}
