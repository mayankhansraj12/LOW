//! Web searches in the transcript: the words and the cells both apps and the terminal draw
//! for a search the provider ran ([`low_types::WebSearch`], parsed from the answer's
//! opaque blocks for display only), and the "Sources" row of an answer that cited pages.
//!
//! A search is a tool cell of the step it belongs to (verb [`VERB`], the query as its
//! argument), so it keeps the steps' rhythm: "Searched the web · rust 2027 edition · 5
//! results", which opens to the results as links with their domain. A failed one reads
//! "Web search failed · search limit reached". The terminal draws one line:
//! "⌕ searched the web · rust 2027 edition · 5 results".
//!
//! While the provider runs it ([`low_types::HostedCall`], a live step: its cell streams and
//! has no summary yet) the row is in the present tense, with the working indicator:
//! "Searching the web · rust 2027 edition…" ("Searching the web…" until the query comes:
//! OpenAI says it only once the search is done), "Opening docs.rs…", "Finding "fn main" on
//! docs.rs…". Done, the same cell reads as the step it stays: "Searched the web · rust
//! 2027 edition · 5 results", "Opened docs.rs", "Looked for "fn main" on docs.rs".

use crate::state::{Cell, CellKind};
use low_types::{HostedCall, ToolSummary, WebAction, WebSearch, WebSource};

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

/// What a search still running is called on its row.
pub const SEARCHING: &str = "Searching the web";

/// The row's name: [`SEARCHED`] or [`FAILED`].
pub fn name(s: &WebSearch) -> &'static str {
    if s.failed() { FAILED } else { SEARCHED }
}

/// A search's row in parts: its name ("Searching the web", "Opened"), its argument (the
/// query, a page's domain) and its details (the count, why it failed). A live row's last
/// part that is not empty ends with "…".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub name: String,
    pub argument: String,
    pub details: String,
    /// The name and the argument read as one phrase ("Opened docs.rs"), not as a step
    /// and its query ("Searched the web · query").
    pub phrase: bool,
}

/// The page of an open or find, by its domain; empty when the provider did not say.
fn page(s: &WebSearch) -> &str {
    let url = if s.url.trim().is_empty() {
        s.query.trim()
    } else {
        s.url.trim()
    };
    if url.contains("://") || url.contains('.') {
        low_types::search::domain(url)
    } else {
        ""
    }
}

/// A search's row in parts, `live` while the provider runs it.
pub fn words(s: &WebSearch, live: bool) -> Words {
    let mut w = Words::default();
    if s.failed() && !live {
        w.name = FAILED.into();
        w.details = details(s);
        return w;
    }
    match s.action {
        WebAction::Search => {
            w.name = if live { SEARCHING } else { SEARCHED }.into();
            w.argument = s.query.trim().to_string();
            if !live {
                w.details = count(s);
            }
        }
        WebAction::OpenPage => {
            w.phrase = true;
            w.name = if live { "Opening" } else { "Opened" }.into();
            w.argument = match page(s) {
                "" => "a page".into(),
                d => d.to_string(),
            };
        }
        WebAction::FindInPage => {
            w.phrase = true;
            let pattern = s.pattern.trim();
            w.name = match (live, pattern.is_empty()) {
                (true, false) => "Finding",
                (true, true) => "Looking in",
                (false, false) => "Looked for",
                (false, true) => "Looked in",
            }
            .into();
            let on = match page(s) {
                "" if pattern.is_empty() => "a page".to_string(),
                "" => String::new(),
                d if pattern.is_empty() => d.to_string(),
                d => format!("on {d}"),
            };
            w.argument = match pattern.is_empty() {
                true => on,
                false => join_with(&[&format!("\"{pattern}\""), &on], " "),
            };
        }
    }
    if live {
        if w.argument.is_empty() {
            w.name.push('…');
        } else {
            w.argument.push('…');
        }
    }
    w
}

/// The row as one line, `live` while it runs: "Searching the web · query…", "Searched the
/// web · query · 5 results", "Opened docs.rs", "Web search failed · reason". Empty parts
/// are left out.
pub fn line_of(s: &WebSearch, live: bool) -> String {
    let w = words(s, live);
    let head = if w.phrase {
        join_with(&[&w.name, &w.argument], " ")
    } else {
        join(&[&w.name, &w.argument])
    };
    join(&[&head, &w.details])
}

/// The row of a search that is over as one line ([`line_of`]).
pub fn line(s: &WebSearch) -> String {
    line_of(s, false)
}

/// The terminal's line: "⌕ searched the web · query · 5 results", "⌕ web search failed ·
/// reason".
pub fn tui_line(s: &WebSearch) -> String {
    tui_line_of(s, false)
}

/// The terminal's line, `live` while it runs: "⌕ searching the web · query…".
pub fn tui_line_of(s: &WebSearch, live: bool) -> String {
    let mut l = line_of(s, live);
    if let Some(first) = l.get(..1) {
        let lower = first.to_lowercase();
        l.replace_range(..1, &lower);
    }
    format!("{GLYPH} {l}")
}

/// Whether a cell is a search the provider still runs: its row is live.
pub fn running(c: &Cell) -> bool {
    c.search.is_some() && c.streaming
}

/// A search cell's line ([`line_of`]), live while it runs.
pub fn cell_line(c: &Cell) -> Option<String> {
    c.search.as_ref().map(|s| line_of(s, running(c)))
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
    join_with(parts, " · ")
}

fn join_with(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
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

/// The cell of a web call as the provider runs it: while it runs, a tool cell that
/// streams, titled as [`cell`] titles it, with no summary; once over, [`cell`] itself (what
/// the committed answer gives, so the step does not change when it comes).
pub fn live_cell(call: &HostedCall) -> Cell {
    let mut c = cell(&call.search);
    if call.phase.live() {
        c.text.clear();
        c.lines = 0;
        c.summary = None;
        c.streaming = true;
    }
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
            ..Default::default()
        }
    }

    #[test]
    fn a_live_search_reads_in_the_present_tense() {
        let typing = WebSearch {
            id: "ws_1".into(),
            ..Default::default()
        };
        assert_eq!(line_of(&typing, true), "Searching the web…");
        assert_eq!(
            line_of(&found(0), true),
            "Searching the web · rust 2027 edition…",
            "no count while it runs"
        );
        assert_eq!(
            tui_line_of(&found(0), true),
            "⌕ searching the web · rust 2027 edition…"
        );
        let open = WebSearch {
            action: WebAction::OpenPage,
            url: "https://www.docs.rs/serde/latest".into(),
            query: "https://www.docs.rs/serde/latest".into(),
            ..typing.clone()
        };
        assert_eq!(line_of(&open, true), "Opening docs.rs…");
        assert_eq!(line_of(&open, false), "Opened docs.rs");
        let unknown = WebSearch {
            action: WebAction::OpenPage,
            ..typing.clone()
        };
        assert_eq!(line_of(&unknown, true), "Opening a page…");
        let find = WebSearch {
            action: WebAction::FindInPage,
            pattern: "fn main".into(),
            ..open.clone()
        };
        assert_eq!(line_of(&find, true), "Finding \"fn main\" on docs.rs…");
        assert_eq!(line_of(&find, false), "Looked for \"fn main\" on docs.rs");
        let w = words(&found(0), true);
        assert_eq!(
            (w.name.as_str(), w.argument.as_str(), w.details.as_str()),
            ("Searching the web", "rust 2027 edition…", "")
        );
        // A failure reads the same whatever the action.
        let failed = WebSearch {
            error: Some(String::new()),
            ..open
        };
        assert_eq!(line_of(&failed, false), "Web search failed");
    }

    #[test]
    fn a_live_cell_streams_until_done_then_is_the_step() {
        let mut call = HostedCall {
            index: 2,
            phase: low_types::HostedPhase::Running,
            search: found(3),
        };
        let c = live_cell(&call);
        assert!(c.streaming && c.summary.is_none() && c.text.is_empty());
        assert_eq!(c.title, "web_search rust 2027 edition");
        assert!(running(&c));
        call.phase = low_types::HostedPhase::Done;
        let done = live_cell(&call);
        let step = cell(&found(3));
        assert_eq!(
            (
                &done.title,
                &done.text,
                &done.summary,
                &done.search,
                done.streaming
            ),
            (&step.title, &step.text, &step.summary, &step.search, false)
        );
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
