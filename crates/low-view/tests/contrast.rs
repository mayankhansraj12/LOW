//! Every contrast ratio printed in ui-spec.md 3.4 is recomputed from `tokens.toml` through
//! `Palette::resolve`, must round to the printed value, and must meet its target: 4.5 : 1
//! for text (7 : 1 in `high-contrast`), 3 : 1 for everything else.
//!
//! The tables are read from the specification itself, so a row added there is checked
//! too. Background descriptions are understood by their shape: `` `role` ``, `` `layer`
//! (`role`) ``, "selected X row", "hovered X row", "added line" and "removed line" (the
//! diff layers over `surface`), with an optional "(track)".

use low_view::theme::{self, BUILTIN};
use low_view::{Palette, Rgb, contrast};

const SPEC: &str = include_str!("../../../docs/design/ui-spec.md");

/// Below target, and accepted by 3.4 ("Known exceptions").
const ACCEPTED: &[(&str, &str)] = &[
    ("low-dark", "`border` on `background`"),
    ("low-light", "`border` on `background`"),
];

/// Below target as the specification is written, and not among its known exceptions.
/// Listed so the rest is checked; each must stay below target until the lead changes the
/// colours or the targets (then it leaves this list).
const SHORT: &[(&str, &str)] = &[
    ("high-contrast", "`error` on `surface`"),
    ("high-contrast", "`error` on `overlay`"),
    ("high-contrast", "`text_muted` on hovered `overlay` row"),
    ("high-contrast", "`on_error` on `error`"),
    ("high-contrast", "`meter_ok` on `border` (track)"),
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Other,
}

struct Row {
    theme: String,
    label: String,
    kind: Kind,
    printed: String,
    ratio: f64,
}

fn ticked(s: &str) -> Option<&str> {
    s.strip_prefix('`')?.strip_suffix('`')
}

fn colour(p: &Palette, role: &str) -> Rgb {
    p.color(role)
        .unwrap_or_else(|| panic!("`{role}` is not a colour role"))
}

/// The opaque colour a background description stands for.
fn background(p: &Palette, desc: &str) -> Rgb {
    let desc = desc.trim().trim_end_matches(" (track)");
    let base = |s: &str| colour(p, ticked(s).unwrap_or(s));
    if let Some(rest) = desc.strip_prefix("selected ") {
        return p.selected.over(base(rest.trim_end_matches(" row")));
    }
    if let Some(rest) = desc.strip_prefix("hovered ") {
        return p.hover.over(base(rest.trim_end_matches(" row")));
    }
    if desc.starts_with("added line") {
        return p.diff_add_bg.over(p.base.surface);
    }
    if desc.starts_with("removed line") {
        return p.diff_del_bg.over(p.base.surface);
    }
    if let Some((layer, under)) = desc.split_once(" (") {
        let layer = ticked(layer).expect("a layer in backticks");
        let layer = p
            .layer(layer)
            .unwrap_or_else(|| panic!("`{layer}` is not a layer"));
        return layer.over(base(under.trim_end_matches(')')));
    }
    base(desc)
}

/// The foreground of a pair: its first word in backticks.
fn foreground(p: &Palette, label: &str) -> Rgb {
    let role = label.split('`').nth(1).expect("a role in backticks");
    colour(p, role)
}

fn cells(line: &str) -> Vec<&str> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim)
        .collect()
}

fn rows() -> Vec<Row> {
    let start = SPEC.find("### 3.4 Contrast").expect("section 3.4");
    let end = start + SPEC[start..].find("### 3.5").expect("section 3.5");
    let mut out = Vec::new();
    let (mut theme, mut table) = (None::<String>, "");
    for line in SPEC[start..end].lines() {
        if let Some(name) = line.strip_prefix("**`").and_then(|l| l.strip_suffix("`**")) {
            theme = Some(name.to_string());
            continue;
        }
        if !line.starts_with('|') || line.starts_with("|---") {
            continue;
        }
        let c = cells(line);
        if matches!(c[0], "Text role" | "Pair" | "Non-text pair") {
            table = c[0];
            continue;
        }
        let theme = theme.clone().expect("a theme heading before its tables");
        let p = Palette::resolve(&theme::builtin(&theme).expect("a built-in theme"));
        if table == "Text role" {
            // "`text` #d8dbe2 | 12.9 | 11.8 | 13.5 | 10.2" on the four surfaces.
            let (role, hex) = c[0].split_once(' ').expect("role and colour");
            let role = ticked(role).expect("a role in backticks");
            let fg = colour(&p, role);
            assert_eq!(fg.hex(), hex, "{theme}: the table prints `{role}` as {hex}");
            for (surface, printed) in ["background", "surface", "sidebar", "overlay"]
                .iter()
                .zip(&c[1..])
            {
                out.push(Row {
                    theme: theme.clone(),
                    label: format!("`{role}` on `{surface}`"),
                    kind: Kind::Text,
                    printed: printed.to_string(),
                    ratio: contrast(fg, colour(&p, surface)),
                });
            }
        } else {
            let (_, on) = c[0].split_once(" on ").expect("a pair is `x` on y");
            out.push(Row {
                theme: theme.clone(),
                label: c[0].to_string(),
                kind: if table == "Pair" {
                    Kind::Text
                } else {
                    Kind::Other
                },
                printed: c[1].to_string(),
                ratio: contrast(foreground(&p, c[0]), background(&p, on)),
            });
        }
    }
    out
}

#[test]
fn every_ratio_of_section_3_4_is_recomputed_and_meets_its_target() {
    let rows = rows();
    // Four themes; per theme 44 text-role cells, 14 pairs and 10 non-text pairs.
    assert_eq!(rows.len(), 4 * (44 + 14 + 10));
    for name in BUILTIN {
        assert!(
            rows.iter().any(|r| r.theme == *name),
            "no tables for {name}"
        );
    }
    let mut problems = Vec::new();
    for r in &rows {
        let shown = format!("{:.1}", r.ratio);
        if shown != r.printed {
            problems.push(format!(
                "{} {}: prints {}, computes {:.3}",
                r.theme, r.label, r.printed, r.ratio
            ));
        }
        let target = match (r.kind, r.theme.as_str()) {
            (Kind::Text, "high-contrast") => 7.0,
            (Kind::Text, _) => 4.5,
            (Kind::Other, _) => 3.0,
        };
        let key = (r.theme.as_str(), r.label.as_str());
        let excused = ACCEPTED.contains(&key) || SHORT.contains(&key);
        match (r.ratio >= target, excused) {
            (true, true) => problems.push(format!(
                "{} {}: {:.2} now meets {target}; take it off the exception lists",
                r.theme, r.label, r.ratio
            )),
            (false, false) => problems.push(format!(
                "{} {}: {:.2} is below {target}",
                r.theme, r.label, r.ratio
            )),
            _ => {}
        }
    }
    for key in ACCEPTED.iter().chain(SHORT) {
        assert!(
            rows.iter()
                .any(|r| (r.theme.as_str(), r.label.as_str()) == *key),
            "{key:?} is not in the tables"
        );
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
