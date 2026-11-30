//! Web searches in the transcript: the words and the cells both apps and the terminal draw
//! for a search the provider ran ([`low_types::WebSearch`], parsed from the answer's
//! opaque blocks for display only), and the "Sources" row of an answer that cited pages.
//!
//! A search is a tool cell of the step it belongs to (verb [`VERB`], the query as its
//! argument), so it keeps the steps' rhythm: "Searched the web · rust 2027 edition · 5
//! results", which opens to the results as links with their domain. A failed one reads
//! "Web search failed · search limit reached". The terminal draws one line:
//! "⌕ searched the web · rust 2027 edition · 5 results".

use crate::state::{Cell, CellKind};
use low_types::{ToolSummary, WebSearch, WebSource};

/// The verb of a search's tool cell (its title is `web_search <query>`): the name the
/// permission rules and the profiles give the tool.
pub const VERB: &str = "web_search";

/// What a search that worked is called on its row.
pub const SEARCHED: &str = "Searched the web";

/// What a search that failed is called on its row.
pub const FAILED: &str = "Web search failed";

/// The label of the row of pages an answer cited.
pub const SOURCES: &str = "Sources";

/// The terminal's glyph for a search.
pub const GLYPH: &str = "⌕";

/// Accessible names (ui-spec.md 8.3): a search's row, one of its results, the Sources row
/// and one of its links.
pub const A11Y_ROW: &str = "Web search: {query}";
pub const A11Y_RESULT: &str = "{title}, {domain}";
pub const A11Y_SOURCES: &str = SOURCES;
pub const A11Y_SOURCE: &str = "Source {domain}";

/// "5 results", "1 result", "no results"; empty when the provider did not list them.
pub fn count(s: &WebSearch) -> String {
    match s.results.as_ref().map(Vec::len) {
        None => String::new(),
        Some(0) => "no results".into(),
        Some(1) => "1 result".into(),
        Some(n) => format!("{n} results"),
    }
}

/// What a search's row says after its name: the count, or why it failed ("" when the
/// provider gave no reason).
pub fn details(s: &WebSearch) -> String {
    match &s.error {
        Some(reason) => reason.clone(),
        None => count(s),
    }
}

/// The row's name: [`SEARCHED`] or [`FAILED`].
pub fn name(s: &WebSearch) -> &'static str {
    if s.failed() { FAILED } else { SEARCHED }
}

/// The row as one line: "Searched the web · query · 5 results", "Web search failed ·
/// reason". Empty parts are left out.
pub fn line(s: &WebSearch) -> String {
    let query = if s.failed() { "" } else { s.query.trim() };
    join(&[name(s), query, &details(s)])
}

/// The terminal's line: "⌕ searched the web · query · 5 results", "⌕ web search failed ·
/// reason".
pub fn tui_line(s: &WebSearch) -> String {
    let mut l = line(s);
    if let Some(first) = l.get(..1) {
        let lower = first.to_lowercase();
        l.replace_range(..1, &lower);
    }
    format!("{GLYPH} {l}")
}

/// A result as its link reads: its title, else its URL.
pub fn result_title(r: &WebSource) -> &str {
    if r.title.trim().is_empty() {
        &r.url
    } else {
        r.title.trim()
    }
}

/// The accessible name of a search's row.
pub fn a11y_row(s: &WebSearch) -> String {
    A11Y_ROW.replace("{query}", s.query.trim())
}

/// The accessible name of a result's link.
pub fn a11y_result(r: &WebSource) -> String {
    A11Y_RESULT
        .replace("{title}", result_title(r))
        .replace("{domain}", r.domain())
}

/// The accessible name of a source's link.
pub fn a11y_source(r: &WebSource) -> String {
    A11Y_SOURCE.replace("{domain}", r.domain())
}

/// The domains of an answer's sources, once each, in order, with the first page of each:
/// the "Sources" row links one per domain.
pub fn source_domains(sources: &[WebSource]) -> Vec<(&str, &WebSource)> {
    let mut out: Vec<(&str, &WebSource)> = Vec::new();
    for s in sources {
        let d = s.domain();
        if !d.is_empty() && !out.iter().any(|(o, _)| *o == d) {
            out.push((d, s));
        }
    }
    out
}

fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The tool cell of a search: titled `web_search <query>`, finished, with the search
/// itself in [`Cell::search`] and its results as text (one per line, the title and the
/// URL) for a view that draws only text.
pub fn cell(s: &WebSearch) -> Cell {
    let text: String = s
        .results
        .iter()
        .flatten()
        .map(|r| format!("{} — {}\n", result_title(r), r.url))
        .collect();
    let mut c = Cell::new(CellKind::Tool, text);
    let query = s.query.trim();
    c.title = if query.is_empty() {
        VERB.to_string()
    } else {
        format!("{VERB} {query}")
    };
    c.lines = s.results.as_ref().map_or(0, |r| r.len() as u32);
    c.call = (!s.id.is_empty()).then(|| s.id.clone());
    c.summary = Some(ToolSummary {
        ok: !s.failed(),
        title: c.title.clone(),
        detail: Some(details(s)).filter(|d| !d.is_empty()),
        ..Default::default()
    });
    c.search = Some(s.clone());
    c
}

/// Whether a cell is a search's.
pub fn is_search(c: &Cell) -> bool {
    c.search.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(n: usize) -> WebSearch {
        WebSearch {
            id: "srvtoolu_1".into(),
            query: "rust 2027 edition".into(),
            results: Some(
                (0..n)
                    .map(|i| {
                        WebSource::new(format!("https://www.site{i}.org/p"), format!("Page {i}"))
                    })
                    .collect(),
            ),
            error: None,
        }
    }

    #[test]
    fn a_search_reads_as_a_step_row() {
        assert_eq!(
            line(&found(5)),
            "Searched the web · rust 2027 edition · 5 results"
        );
        assert_eq!(
            line(&found(1)),
            "Searched the web · rust 2027 edition · 1 result"
        );
        assert_eq!(
            line(&found(0)),
            "Searched the web · rust 2027 edition · no results"
        );
        let unlisted = WebSearch {
            results: None,
            ..found(0)
        };
        assert_eq!(line(&unlisted), "Searched the web · rust 2027 edition");
        let failed = WebSearch {
            results: None,
            error: Some("search limit reached".into()),
            ..found(0)
        };
        assert_eq!(line(&failed), "Web search failed · search limit reached");
        let silent = WebSearch {
            error: Some(String::new()),
            ..failed
        };
        assert_eq!(line(&silent), "Web search failed");
        assert_eq!(
            tui_line(&found(5)),
            "⌕ searched the web · rust 2027 edition · 5 results"
        );
    }

    #[test]
    fn the_cell_is_a_finished_tool_cell_titled_by_its_query() {
        let c = cell(&found(2));
        assert_eq!(c.kind, CellKind::Tool);
        assert_eq!(c.title, "web_search rust 2027 edition");
        assert_eq!(c.call.as_deref(), Some("srvtoolu_1"));
        let s = c.summary.as_ref().unwrap();
        assert!(s.ok);
        assert_eq!(s.detail.as_deref(), Some("2 results"));
        assert_eq!(
            c.text,
            "Page 0 — https://www.site0.org/p\nPage 1 — https://www.site1.org/p\n"
        );
        assert!(is_search(&c));
        let failed = cell(&WebSearch {
            error: Some("too many requests".into()),
            ..found(0)
        });
        assert!(!failed.summary.unwrap().ok);
    }

    #[test]
    fn names_and_sources_by_domain() {
        let r = WebSource::new("https://www.rust-lang.org/learn", "Learn Rust");
        assert_eq!(a11y_result(&r), "Learn Rust, rust-lang.org");
        assert_eq!(a11y_source(&r), "Source rust-lang.org");
        assert_eq!(a11y_row(&found(1)), "Web search: rust 2027 edition");
        let list = vec![
            WebSource::new("https://a.org/1", ""),
            WebSource::new("https://www.a.org/2", ""),
            WebSource::new("https://b.org/", ""),
        ];
        let d: Vec<&str> = source_domains(&list).into_iter().map(|(d, _)| d).collect();
        assert_eq!(d, ["a.org", "b.org"]);
    }
}
