//! The fuzzy scorer that ranks the command palette (ui-spec.md 6.6), the sidebar search
//! (6.1.1) and file completion (5.17). The macOS app has the same scorer
//! (`LowModels/Fuzzy.swift`); `tests/fixtures/ui/fuzzy.json` holds the vectors both pass.
//!
//! A query matches a candidate when its characters appear in it in order, ignoring case.
//! The score is that of the best alignment, found as fzy finds it, in whole numbers:
//!
//! - A matched character right after the previous match scores [`CONSECUTIVE`]; any other
//!   matched letter or digit scores the bonus of its place: [`SLASH`] at the start or after
//!   `/`, [`DOT`] after `.`, [`WORD`] after any other character that is not a letter or
//!   digit, [`CAPITAL`] for a capital after a small letter, else 0. Other matched
//!   characters score 0.
//! - Each unmatched character costs [`GAP_LEADING`] before the first match,
//!   [`GAP_TRAILING`] after the last, and [`GAP_INNER`] between matches.
//! - An empty query matches everything with 0. A query that matches a candidate of its own
//!   length scores [`EXACT`].
//!
//! Characters are Unicode scalars (`char`), each lowercased on its own (a scalar whose
//! lowercase is several scalars stays as it is); positions count scalars from 0. Lists keep
//! their order among equal scores.

pub const CONSECUTIVE: i64 = 1000;
pub const SLASH: i64 = 900;
pub const WORD: i64 = 800;
pub const CAPITAL: i64 = 700;
pub const DOT: i64 = 600;
pub const GAP_LEADING: i64 = -5;
pub const GAP_TRAILING: i64 = -5;
pub const GAP_INNER: i64 = -10;
pub const EXACT: i64 = 1_000_000_000;

/// No alignment ends here; far enough from zero that adding penalties stays below
/// [`UNREACHABLE`].
const NONE: i64 = i64::MIN / 2;
const UNREACHABLE: i64 = i64::MIN / 4;

/// A match: its score, and the positions of the matched characters in the candidate
/// (counted in `char`s, not bytes).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Match {
    pub score: i64,
    pub positions: Vec<usize>,
}

/// The best match of `query` in `candidate`, or `None` when it does not match.
pub fn find(query: &str, candidate: &str) -> Option<Match> {
    let needle: Vec<char> = query.chars().map(lower).collect();
    let hay: Vec<char> = candidate.chars().collect();
    let folded: Vec<char> = hay.iter().copied().map(lower).collect();
    let (n, m) = (needle.len(), hay.len());
    if n == 0 {
        return Some(Match::default());
    }
    let mut k = 0;
    for &c in &folded {
        if k < n && c == needle[k] {
            k += 1;
        }
    }
    if k < n {
        return None;
    }
    if n == m {
        return Some(Match {
            score: EXACT,
            positions: (0..m).collect(),
        });
    }

    let mut bonus = vec![0; m];
    let mut last = '/';
    for (j, &c) in hay.iter().enumerate() {
        bonus[j] = place(last, c);
        last = c;
    }
    // d: the best score with needle[i] matched at hay[j]; b: the best with needle[..=i]
    // matched within hay[..=j], gaps after the match counted.
    let mut d = vec![NONE; n * m];
    let mut b = vec![NONE; n * m];
    for i in 0..n {
        let gap = if i == n - 1 { GAP_TRAILING } else { GAP_INNER };
        let mut best = NONE;
        for j in 0..m {
            let mut score = NONE;
            if folded[j] == needle[i] {
                if i == 0 {
                    score = j as i64 * GAP_LEADING + bonus[j];
                } else if j > 0 {
                    let before = (i - 1) * m + j - 1;
                    score = (b[before] + bonus[j]).max(d[before] + CONSECUTIVE);
                }
            }
            d[i * m + j] = score;
            best = score.max(best + gap);
            b[i * m + j] = best;
        }
    }

    // Walk back from the end: the rightmost match that gives each row's best, and the one
    // just before it whenever the score came from a consecutive match.
    let mut positions = vec![0; n];
    let mut must_follow = false;
    let mut j = m as isize - 1;
    for i in (0..n).rev() {
        while j >= 0 {
            let at = i * m + j as usize;
            if d[at] > UNREACHABLE && (must_follow || d[at] == b[at]) {
                must_follow = i > 0 && j > 0 && d[at] == d[at - m - 1] + CONSECUTIVE;
                positions[i] = j as usize;
                j -= 1;
                break;
            }
            j -= 1;
        }
    }
    Some(Match {
        score: b[n * m - 1],
        positions,
    })
}

/// One item that matched, with its match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ranked<T> {
    pub item: T,
    pub found: Match,
}

/// The items that match, best first; items with equal scores keep their order.
pub fn rank<T>(
    query: &str,
    items: impl IntoIterator<Item = T>,
    text: impl Fn(&T) -> &str,
) -> Vec<Ranked<T>> {
    let mut out: Vec<Ranked<T>> = items
        .into_iter()
        .filter_map(|item| {
            let found = find(query, text(&item))?;
            Some(Ranked { item, found })
        })
        .collect();
    // A stable sort keeps the given order among equal scores.
    out.sort_by_key(|r| std::cmp::Reverse(r.found.score));
    out
}

/// The bonus of a letter or digit `c` that follows `last`.
fn place(last: char, c: char) -> i64 {
    if !is_word(c) {
        return 0;
    }
    if !is_word(last) {
        return match last {
            '/' => SLASH,
            '.' => DOT,
            _ => WORD,
        };
    }
    if c.is_uppercase() && last.is_lowercase() {
        CAPITAL
    } else {
        0
    }
}

/// A letter (the Unicode Alphabetic property) or a digit from 0 to 9.
fn is_word(c: char) -> bool {
    c.is_alphabetic() || c.is_ascii_digit()
}

/// The lowercase of one scalar, or the scalar itself when its lowercase is several.
fn lower(c: char) -> char {
    let mut it = c.to_lowercase();
    match (it.next(), it.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const VECTORS: &str = include_str!("../../../tests/fixtures/ui/fuzzy.json");

    fn vectors() -> Value {
        serde_json::from_str(VECTORS).expect("fuzzy.json parses")
    }

    fn strings(v: &Value) -> Vec<String> {
        v.as_array()
            .expect("a list")
            .iter()
            .map(|s| s.as_str().expect("a string").to_string())
            .collect()
    }

    #[test]
    fn the_shared_order_vectors_pass() {
        let v = vectors();
        let cases = v["order"].as_array().expect("order");
        assert!(!cases.is_empty());
        for case in cases {
            let query = case["query"].as_str().unwrap();
            let candidates = strings(&case["candidates"]);
            let expected = strings(&case["expected"]);
            let got: Vec<String> = rank(query, candidates.iter(), |s| s.as_str())
                .into_iter()
                .map(|r| r.item.clone())
                .collect();
            assert_eq!(got, expected, "{query:?}: {}", case["about"]);
        }
    }

    #[test]
    fn the_shared_position_vectors_pass() {
        let v = vectors();
        for case in v["positions"].as_array().expect("positions") {
            let query = case["query"].as_str().unwrap();
            let candidate = case["candidate"].as_str().unwrap();
            let expected: Vec<usize> = case["positions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_u64().unwrap() as usize)
                .collect();
            let got = find(query, candidate).expect("matches");
            assert_eq!(got.positions, expected, "{query:?} in {candidate:?}");
        }
    }

    #[test]
    fn the_shared_score_vectors_pass() {
        let v = vectors();
        for case in v["scores"].as_array().expect("scores") {
            let query = case["query"].as_str().unwrap();
            let candidate = case["candidate"].as_str().unwrap();
            let expected = case["score"].as_i64();
            let got = find(query, candidate).map(|m| m.score);
            assert_eq!(got, expected, "{query:?} in {candidate:?}");
        }
    }

    #[test]
    fn positions_count_chars_not_bytes() {
        let m = find("co", "Écosse").unwrap();
        assert_eq!(m.positions, [1, 2]);
        let m = find("ß", "straße").unwrap();
        assert_eq!(m.positions, [4]);
    }

    #[test]
    fn an_empty_query_keeps_every_item_in_order() {
        let items = ["b", "a", "c"];
        let got: Vec<&str> = rank("", items, |s| *s)
            .into_iter()
            .map(|r| r.item)
            .collect();
        assert_eq!(got, ["b", "a", "c"]);
    }
}
