//! Small drawings in block characters (plan-tui-settings 2.9, 3.2, 3.15): a bar, a bar of
//! parts, a sparkline, a model's load stages, and the theme preview. Each has an ASCII
//! form.

use super::shell::g;
use crate::style::Palette;
use low_view::theme::Theme;
use ratatui::style::Style;
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

/// A bar `width` cells wide, `fill` of it (0 to 1) full: `██████░░░░`.
pub(crate) fn bar(fill: f32, width: usize, ascii: bool) -> String {
    let full = ((fill.clamp(0.0, 1.0) * width as f32).round() as usize).min(width);
    format!(
        "{}{}",
        g(ascii, "█", "#").repeat(full),
        g(ascii, "░", ".").repeat(width - full)
    )
}

/// A bar of parts, each a fill of its own (`█ ▓ ▒ ░`, in ASCII `# = - .`), the cells adding
/// up to `width`: each part gets its share rounded, the last what is left.
#[allow(dead_code)]
pub(crate) fn split_bar(parts: &[f32], width: usize, ascii: bool) -> String {
    let fills: [&str; 4] = if ascii {
        ["#", "=", "-", "."]
    } else {
        ["█", "▓", "▒", "░"]
    };
    let total: f32 = parts.iter().map(|p| p.max(0.0)).sum();
    if total <= 0.0 || parts.is_empty() {
        return fills[3].repeat(width);
    }
    let mut out = String::new();
    let mut used = 0;
    for (i, p) in parts.iter().enumerate() {
        let cells = if i + 1 == parts.len() {
            width - used
        } else {
            ((p.max(0.0) / total * width as f32).round() as usize).min(width - used)
        };
        out.push_str(&fills[i.min(3)].repeat(cells));
        used += cells;
    }
    out
}

/// The last values as `▁▂▃▄▅▆▇█` (ASCII: `.:-=+*#%`), the newest at the right, `width`
/// cells; fewer values leave the left blank.
#[allow(dead_code)]
pub(crate) fn sparkline(values: &[f64], width: usize, ascii: bool) -> String {
    const UNI: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    const ASC: [char; 8] = ['.', ':', '-', '=', '+', '*', '#', '%'];
    let set = if ascii { ASC } else { UNI };
    let shown: Vec<f64> = values
        .iter()
        .copied()
        .skip(values.len().saturating_sub(width))
        .collect();
    let max = shown.iter().copied().fold(0.0_f64, f64::max);
    let mut out = " ".repeat(width - shown.len());
    for v in shown {
        let i = if max <= 0.0 {
            0
        } else {
            ((v.max(0.0) / max) * 7.0).round() as usize
        };
        out.push(set[i.min(7)]);
    }
    out
}

/// A model's four load stages, each a part of the bar:
/// "[ Start ████│ Read ████│ Load ██░░░░│ Warm ░░░░ ]".
#[allow(dead_code)]
pub(crate) fn stages(done: &[f32; 4], width: usize, ascii: bool) -> String {
    const NAMES: [&str; 4] = ["Start", "Read", "Load", "Warm"];
    let fixed: usize = 4 + NAMES.iter().map(|n| n.len() + 1).sum::<usize>() + 3;
    let cells = width.saturating_sub(fixed) / 4;
    let parts: Vec<String> = NAMES
        .iter()
        .zip(done)
        .map(|(n, d)| format!("{n} {}", bar(*d, cells.max(1), ascii)))
        .collect();
    format!("[ {} ]", parts.join(g(ascii, "│ ", "| ")))
}

/// The width of the preview's box.
const BOX: usize = 50;

/// The theme preview (plan 3.2): a small conversation drawn in `theme`'s colours, in a
/// box, then the swatches that name their roles. A line is its spans.
pub(crate) fn preview(theme: &Theme, ascii: bool) -> Vec<Vec<Span<'static>>> {
    let p = Palette::new(theme.clone());
    let s = |t: &str, st: Style| Span::styled(shown(t, ascii), st);
    let edge = |l: &str, r: &str| {
        Span::styled(
            format!("{l}{}{r}", g(ascii, "─", "-").repeat(BOX - 2)),
            p.border(),
        )
    };
    let side = || Span::styled(g(ascii, "│", "|").to_string(), p.border());
    // One line of the box: its spans, padded to the width.
    let row = |spans: Vec<Span<'static>>| {
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        let mut out = vec![side()];
        out.extend(spans.into_iter().map(|sp| sp.patch_style(p.base())));
        out.push(Span::styled(
            " ".repeat((BOX - 2).saturating_sub(used)),
            p.base(),
        ));
        out.push(side());
        out
    };
    let mark = if ascii {
        "=-*".to_string()
    } else {
        format!("{}●", crate::mark::bars(crate::mark::CELLS))
    };
    let mut out = vec![
        vec![s(&format!("Preview: {}", theme.name), p.text())],
        vec![edge(g(ascii, "┌", "+"), g(ascii, "┐", "+"))],
        row(vec![
            s(" ", p.surface()),
            s(&mark, p.accent()),
            s(" low  ", p.text()),
            s("claude-opus-5-5 · ~/api      ", p.muted()),
            s("● ask ", p.accent()),
        ]),
        row(vec![s(" › Fix the flaky parser test", p.user())]),
        row(vec![
            s("   ● Fixing the token order", p.accent()),
            s("      live · 2 of 5", p.muted()),
        ]),
        row(vec![
            s("   │ ", p.muted()),
            s("✓", p.success()),
            s(" edit src/lexer.rs · +2 −2", p.text()),
        ]),
        row(vec![s("   + let tok = self.next();", p.diff_add())]),
        row(vec![s("   − let tok = self.peek();", p.diff_del())]),
        row(vec![
            s(" ctx ", p.muted()),
            s("███", p.accent()),
            s("░░░░░░░", p.muted()),
            s(" 18.2K/64.0K 28% · 97 % cached", p.muted()),
        ]),
        vec![edge(g(ascii, "└", "+"), g(ascii, "┘", "+"))],
    ];
    let swatch = |name: &str, st: Style| {
        vec![
            Span::styled(g(ascii, "■", "#").to_string(), st),
            Span::raw(format!(" {name} ")),
        ]
    };
    let fg = |st: Style| st.bg.map_or(st, |bg| Style::new().fg(bg));
    let mut a = Vec::new();
    for (n, st) in [
        ("background", fg(p.base())),
        ("surface", fg(p.surface())),
        ("text", p.text()),
        ("accent", p.accent()),
        ("success", p.success()),
    ] {
        a.extend(swatch(n, st));
    }
    let mut b = Vec::new();
    for (n, st) in [
        ("warning", p.warning()),
        ("error", p.error()),
        ("diff_add", p.diff_add()),
        ("diff_del", p.diff_del()),
    ] {
        b.extend(swatch(n, st));
    }
    b.push(Span::raw(" 20 colours"));
    out.push(a);
    out.push(b);
    out
}

fn shown(text: &str, ascii: bool) -> String {
    if ascii {
        super::shell::ascii(text)
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawings_fill_their_width() {
        assert_eq!(
            split_bar(&[3.0, 1.0, 1.0, 5.0], 20, false).chars().count(),
            20
        );
        assert_eq!(split_bar(&[1.0, 1.0], 7, true), "####===");
        assert_eq!(sparkline(&[1.0, 2.0, 4.0], 5, false), "  ▃▅█");
        assert_eq!(sparkline(&[0.0, 8.0], 2, true), ".%");
        assert_eq!(bar(0.5, 4, true), "##..");
        let st = stages(&[1.0, 1.0, 0.5, 0.0], 60, false);
        assert!(st.starts_with("[ Start ") && st.ends_with(" ]"), "{st}");
    }

    #[test]
    fn the_preview_is_its_box_and_its_swatches() {
        let lines = preview(&low_view::theme::low_light(), false);
        assert_eq!(lines.len(), 12);
        let text = |l: &Vec<Span>| l.iter().map(|s| s.content.as_ref()).collect::<String>();
        assert_eq!(text(&lines[0]), "Preview: low-light");
        for l in &lines[1..10] {
            assert_eq!(text(l).width(), BOX, "{}", text(l));
        }
        assert!(text(&lines[10]).contains("■ background"));
        let ascii = preview(&low_view::theme::mono(), true);
        assert!(ascii.iter().all(|l| text(l).is_ascii()));
    }
}
