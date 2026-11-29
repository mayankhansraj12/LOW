//! The header's mark (plan 2.3): LOW's two bars drawn as Braille dots from the brand's
//! geometry (`low_view::brand::MARK`), then the light, then "low". `⠭⠭⠭⠤⠤◦ low`; in
//! ASCII (`LOW_ASCII=1`, or a locale that is not UTF-8) `=-o low`.

use low_view::brand::MARK;

/// Braille cells the lower bar spans.
pub const CELLS: usize = 5;

/// The light's state: off, working, waiting for the user, or after a failed turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Idle,
    Busy,
    Waiting,
    Failed,
}

/// The two bars, `cells` Braille cells wide (two dots a cell): the upper bar on the
/// cell's top row of dots, the lower bar on its third, each dot lit where its centre is
/// inside the bar in the mark's own box.
pub fn bars(cells: usize) -> String {
    let dots = 2 * cells;
    let lit = |bar: &low_view::brand::Bar, k: usize| {
        let x = (k as f32 + 0.5) / dots as f32 * MARK.mark.width;
        bar.x0 <= x && x <= bar.x1
    };
    (0..cells)
        .map(|c| {
            let (l, r) = (2 * c, 2 * c + 1);
            // Braille: dot 1 (0x01) and dot 4 (0x08) are the top row, dots 3 (0x04) and
            // 6 (0x20) the third.
            let mut bits = 0u32;
            if lit(&MARK.upper, l) {
                bits |= 0x01;
            }
            if lit(&MARK.upper, r) {
                bits |= 0x08;
            }
            if lit(&MARK.lower, l) {
                bits |= 0x04;
            }
            if lit(&MARK.lower, r) {
                bits |= 0x20;
            }
            char::from_u32(0x2800 + bits).unwrap_or(' ')
        })
        .collect()
}

/// The working light: the bars `cells` wide with the dot at `phase` (0 to 1) along the
/// lower bar, one half-cell thicker there (Braille dots 7 and 8 under dots 3 and 6), and
/// the cell it is in, which is drawn in `accent`.
pub fn working(cells: usize, phase: f32) -> (String, usize) {
    let halves = 2 * cells.max(1);
    let at = ((phase.clamp(0.0, 1.0) * (halves - 1) as f32).round() as usize).min(halves - 1);
    let out = bars(cells)
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if i != at / 2 {
                return c;
            }
            let bit = if at.is_multiple_of(2) { 0x40 } else { 0x80 };
            char::from_u32(c as u32 | bit).unwrap_or(c)
        })
        .collect();
    (out, at / 2)
}

/// The light as one glyph: a ring at rest, a dot otherwise (its colour says which).
pub fn light(state: Light, ascii: bool) -> &'static str {
    match (state, ascii) {
        (Light::Idle, false) => "◦",
        (_, false) => "●",
        (Light::Idle, true) => "o",
        (_, true) => "*",
    }
}

/// The bars in ASCII: the upper one over the lower, as one column each.
pub const ASCII_BARS: &str = "=-";

/// Whether to draw the mark in ASCII: `LOW_ASCII=1`, or the locale says it is not UTF-8.
pub fn ascii_from_env(var: impl Fn(&str) -> Option<String>) -> bool {
    if var("LOW_ASCII").is_some_and(|v| v.trim() == "1") {
        return true;
    }
    // The first of these that is set names the character set.
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(&var)
        .find(|v| !v.is_empty());
    match locale {
        Some(l) => {
            let l = l.to_ascii_lowercase();
            // "C" and "POSIX" are ASCII; anything that names UTF-8 is not.
            !(l.contains("utf-8") || l.contains("utf8"))
        }
        // Nothing set (an app's embedded view, most terminals on macOS): UTF-8.
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_come_from_the_mark() {
        assert_eq!(bars(CELLS), "⠭⠭⠭⠤⠤");
        // Wider, the same proportions: the upper bar is about 0.63 of the lower.
        let wide = bars(10);
        assert_eq!(wide.chars().count(), 10);
        let upper = wide
            .chars()
            .map(|c| (c as u32 - 0x2800).count_ones() - ((c as u32 - 0x2800) & 0x24).count_ones())
            .sum::<u32>();
        assert_eq!(upper, 13, "{wide}");
    }

    #[test]
    fn the_working_dot_glides_along_the_lower_bar() {
        let (s, at) = working(CELLS, 0.0);
        assert_eq!((s.as_str(), at), ("⡭⠭⠭⠤⠤", 0));
        let (s, at) = working(CELLS, 1.0);
        assert_eq!((s.as_str(), at), ("⠭⠭⠭⠤⢤", 4));
        let (s, at) = working(CELLS, 0.5);
        assert_eq!(at, 2);
        assert_eq!(s.chars().count(), CELLS);
    }

    #[test]
    fn the_light_and_ascii() {
        assert_eq!(light(Light::Idle, false), "◦");
        assert_eq!(light(Light::Busy, false), "●");
        assert_eq!(light(Light::Idle, true), "o");
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert!(!ascii_from_env(env(&[])));
        assert!(!ascii_from_env(env(&[("LANG", "en_GB.UTF-8")])));
        assert!(ascii_from_env(env(&[("LANG", "C")])));
        assert!(ascii_from_env(env(&[
            ("LC_ALL", "POSIX"),
            ("LANG", "en_US.UTF-8")
        ])));
        assert!(!ascii_from_env(env(&[
            ("LC_ALL", ""),
            ("LANG", "en_US.utf8")
        ])));
        assert!(ascii_from_env(env(&[
            ("LOW_ASCII", "1"),
            ("LANG", "en_US.UTF-8")
        ])));
    }
}
