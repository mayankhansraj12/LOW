//! Web searches a provider ran itself, read for display only: Anthropic's `web_search`
//! server tool (a `server_tool_use` block, then its `web_search_tool_result`) and OpenAI
//! Responses' built-in `web_search` (a `web_search_call` item). Both arrive as
//! [`ContentBlock::Opaque`] blocks, which are what goes back to the provider, byte for
//! byte; [`web_searches`] only reads them.
//!
//! The pages an answer cited (Anthropic's `citations` on text, OpenAI's `url_citation`
//! annotations) come from the provider's stream as [`crate::StreamEvent::Sources`] and are
//! kept with the answer in [`crate::Shown::sources`], never sent back.

use crate::ContentBlock;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A page: a search's result, or a source an answer cited.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WebSource {
    pub url: String,
    /// The page's title, when the provider gave one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
}

impl WebSource {
    pub fn new(url: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            title: title.into(),
        }
    }

    /// The page's host without `www.` ([`domain`]).
    pub fn domain(&self) -> &str {
        domain(&self.url)
    }
}

/// What a provider's web call did: OpenAI's `web_search_call` actions (Anthropic's
/// `web_search` is always a search).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebAction {
    /// A web search (`search`).
    #[default]
    Search,
    /// A page opened (`open_page`): its `url`.
    OpenPage,
    /// Text looked for in a page (`find_in_page`): its `pattern`, and the page's `url`.
    FindInPage,
}

impl WebAction {
    pub fn is_search(&self) -> bool {
        *self == WebAction::Search
    }

    /// The action of an OpenAI `action.type`; an unknown or missing one is a search.
    pub fn of(kind: &str) -> Self {
        match kind {
            "open_page" => WebAction::OpenPage,
            "find_in_page" => WebAction::FindInPage,
            _ => WebAction::Search,
        }
    }
}

/// One web search the provider ran.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WebSearch {
    /// The provider's id of the call (`srvtoolu_…`, `ws_…`).
    pub id: String,
    /// What was searched for; for OpenAI's other actions, the page opened or the text
    /// looked for in it. Empty when the provider did not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub query: String,
    /// What the call did; left out for a search.
    #[serde(default, skip_serializing_if = "WebAction::is_search")]
    pub action: WebAction,
    /// The page opened or looked in (`open_page`, `find_in_page`); empty otherwise or when
    /// the provider did not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// The text looked for in the page (`find_in_page`); empty otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    /// The results, in the provider's order; `None` when the provider did not list them
    /// (OpenAI lists them only when asked to, and LOW does not ask).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub results: Option<Vec<WebSource>>,
    /// Why it failed, in words (`search limit reached`); empty when the provider gave no
    /// reason. `None` when it did not fail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl WebSearch {
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }
}

/// The host of `url` without its scheme, port, path or a leading `www.`:
/// `https://www.rust-lang.org/learn` → `rust-lang.org`. The text itself when it is not a
/// URL.
pub fn domain(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    host.strip_prefix("www.").unwrap_or(host)
}

/// Add `source` to `list` unless a source with its URL is there already (the first title
/// stays); an empty URL is left out.
pub fn add_source(list: &mut Vec<WebSource>, source: WebSource) {
    if source.url.is_empty() {
        return;
    }
    match list.iter_mut().find(|s| s.url == source.url) {
        Some(s) if s.title.is_empty() => s.title = source.title,
        Some(_) => {}
        None => list.push(source),
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The words for an Anthropic `web_search_tool_result_error` code.
fn error_words(code: &str) -> String {
    match code {
        "max_uses_exceeded" => "search limit reached".into(),
        "too_many_requests" => "too many requests".into(),
        "query_too_long" => "the query is too long".into(),
        "invalid_input" | "invalid_tool_input" => "the query was not valid".into(),
        "unavailable" => "the search is unavailable".into(),
        "" => String::new(),
        other => other.replace('_', " "),
    }
}

/// An OpenAI `web_search_call` item as a search, as far as it says: the whole item at
/// `response.output_item.done`, or the item as it starts (often without its `action`).
pub fn openai_call(v: &Value) -> WebSearch {
    let action = v.get("action").unwrap_or(&Value::Null);
    let mut query = str_of(action, "query").to_string();
    if query.is_empty()
        && let Some(qs) = action.get("queries").and_then(Value::as_array)
    {
        let qs: Vec<&str> = qs.iter().filter_map(Value::as_str).collect();
        query = qs.join(" · ");
    }
    if query.is_empty() {
        query = [str_of(action, "pattern"), str_of(action, "url")]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
    }
    let results = action
        .get("sources")
        .and_then(Value::as_array)
        .map(|items| {
            let mut list = Vec::new();
            for r in items {
                add_source(
                    &mut list,
                    WebSource::new(str_of(r, "url"), str_of(r, "title")),
                );
            }
            list
        });
    let error = match str_of(v, "status") {
        "failed" | "incomplete" => Some(String::new()),
        _ => None,
    };
    WebSearch {
        id: str_of(v, "id").to_string(),
        query,
        action: WebAction::of(str_of(action, "type")),
        url: str_of(action, "url").to_string(),
        pattern: str_of(action, "pattern").to_string(),
        results,
        error,
    }
}

/// Read an Anthropic `web_search_tool_result` block into its search: the results, or why
/// it failed.
pub fn anthropic_result(v: &Value, s: &mut WebSearch) {
    match v.get("content") {
        Some(Value::Array(items)) => {
            let mut results = Vec::new();
            for r in items {
                if str_of(r, "type") == "web_search_result" {
                    add_source(
                        &mut results,
                        WebSource::new(str_of(r, "url"), str_of(r, "title")),
                    );
                }
            }
            s.results = Some(results);
        }
        Some(e) => s.error = Some(error_words(str_of(e, "error_code"))),
        None => s.results = Some(Vec::new()),
    }
}

/// Where a provider's web call is, as it runs ([`HostedCall`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostedPhase {
    /// The provider started the call (OpenAI's `output_item.added` and `in_progress`,
    /// Anthropic's `server_tool_use` start); its query may still be coming.
    #[default]
    Started,
    /// The provider runs it (OpenAI's `searching`; Anthropic's query is whole).
    Running,
    /// It is over: the search as the answer will keep it.
    Done,
    /// It failed: `search.error` says why, maybe in no words.
    Failed,
}

impl HostedPhase {
    /// Started or running: the row is in the present tense.
    pub fn live(&self) -> bool {
        matches!(self, HostedPhase::Started | HostedPhase::Running)
    }
}

/// A web call the provider runs itself, told as it runs, for display only: an adapter
/// sends one whenever the provider says something new of it, the query as it is typed
/// included, and the same call's block still comes at `BlockStop` as the
/// [`ContentBlock::Opaque`] it always was (that block is what goes back). At [`HostedPhase::Done`]
/// and [`HostedPhase::Failed`], `search` is what [`web_searches`] reads from the finished
/// blocks, so the committed step is the live one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HostedCall {
    /// The block the call is (OpenAI's `output_index`, Anthropic's block index).
    pub index: u32,
    pub phase: HostedPhase,
    /// The call as far as it is known: its `id` always, its `query` (or page, or pattern)
    /// once the provider says it, its `results` once done.
    pub search: WebSearch,
}

/// The value of the string field `key` of a JSON object that is still streaming, as far as
/// it came: `{"query": "rust 20` → `rust 20`. `None` until the field's value starts. Escapes
/// are read; one cut in half is left out.
pub fn partial_string(json: &str, key: &str) -> Option<String> {
    let quoted = format!("\"{key}\"");
    let at = json.find(&quoted)? + quoted.len();
    let rest = json[at..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('b') | Some('f') => {}
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        Some(ch) if hex.len() == 4 => out.push(ch),
                        _ => return Some(out),
                    }
                }
                Some(other) => out.push(other),
                None => return Some(out),
            },
            c => out.push(c),
        }
    }
    Some(out)
}

/// The web searches in an answer's blocks, in order, each with the index of the block it
/// starts at. Blocks that are not searches are skipped; nothing is changed.
pub fn web_searches(content: &[ContentBlock]) -> Vec<(usize, WebSearch)> {
    let mut out: Vec<(usize, WebSearch)> = Vec::new();
    for (at, b) in content.iter().enumerate() {
        let ContentBlock::Opaque { raw, .. } = b else {
            continue;
        };
        // Cheap before parsing: reasoning and other opaque blocks are common.
        if !raw.contains("web_search") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        match str_of(&v, "type") {
            "server_tool_use" if str_of(&v, "name") == "web_search" => {
                let query = v
                    .pointer("/input/query")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                out.push((
                    at,
                    WebSearch {
                        id: str_of(&v, "id").to_string(),
                        query,
                        ..Default::default()
                    },
                ));
            }
            "web_search_tool_result" => {
                let id = str_of(&v, "tool_use_id");
                let i = match out.iter().rposition(|(_, s)| !id.is_empty() && s.id == id) {
                    Some(i) => i,
                    None => {
                        out.push((
                            at,
                            WebSearch {
                                id: id.to_string(),
                                ..Default::default()
                            },
                        ));
                        out.len() - 1
                    }
                };
                anthropic_result(&v, &mut out[i].1);
            }
            "web_search_call" => out.push((at, openai_call(&v))),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProviderKind;

    fn opaque(origin: ProviderKind, raw: Value) -> ContentBlock {
        ContentBlock::Opaque {
            origin,
            raw: raw.to_string(),
        }
    }

    #[test]
    fn domains_drop_the_scheme_path_port_and_www() {
        assert_eq!(domain("https://www.rust-lang.org/learn"), "rust-lang.org");
        assert_eq!(domain("http://docs.rs:8080/serde?x#y"), "docs.rs");
        assert_eq!(domain("https://user@example.com/a"), "example.com");
        assert_eq!(domain("example.com/path"), "example.com");
    }

    #[test]
    fn anthropic_calls_pair_with_their_results_and_errors() {
        let blocks = vec![
            ContentBlock::Text {
                text: "Let me look.".into(),
            },
            opaque(
                ProviderKind::Anthropic,
                serde_json::json!({"type": "server_tool_use", "id": "srvtoolu_1",
                    "name": "web_search", "input": {"query": "rust 2027 edition"}}),
            ),
            opaque(
                ProviderKind::Anthropic,
                serde_json::json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
                "content": [
                    {"type": "web_search_result", "url": "https://blog.rust-lang.org/a",
                     "title": "Rust 2027", "encrypted_content": "x"},
                    {"type": "web_search_result", "url": "https://blog.rust-lang.org/a",
                     "title": "again"},
                    {"type": "web_search_result", "url": "https://lwn.net/b", "title": "LWN"}
                ]}),
            ),
            opaque(
                ProviderKind::Anthropic,
                serde_json::json!({"type": "server_tool_use", "id": "srvtoolu_2",
                    "name": "web_search", "input": {"query": "more"}}),
            ),
            opaque(
                ProviderKind::Anthropic,
                serde_json::json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_2",
                    "content": {"type": "web_search_tool_result_error",
                        "error_code": "max_uses_exceeded"}}),
            ),
            opaque(
                ProviderKind::Anthropic,
                serde_json::json!({"type": "redacted_thinking", "data": "abc"}),
            ),
        ];
        let found = web_searches(&blocks);
        assert_eq!(found.len(), 2);
        let (at, first) = &found[0];
        assert_eq!(*at, 1);
        assert_eq!(first.query, "rust 2027 edition");
        let results = first.results.as_ref().unwrap();
        assert_eq!(results.len(), 2, "one result per URL");
        assert_eq!(results[0].title, "Rust 2027");
        assert_eq!(results[1].domain(), "lwn.net");
        assert!(!first.failed());
        assert_eq!(found[1].1.error.as_deref(), Some("search limit reached"));
    }

    #[test]
    fn openai_calls_read_their_action_and_status() {
        let blocks = vec![
            opaque(
                ProviderKind::OpenAiResponses,
                serde_json::json!({"type": "web_search_call", "id": "ws_1", "status": "completed",
                    "action": {"type": "search", "query": "weather paris",
                        "sources": [{"type": "url", "url": "https://meteo.fr/paris"}]}}),
            ),
            opaque(
                ProviderKind::OpenAiResponses,
                serde_json::json!({"type": "web_search_call", "id": "ws_2", "status": "completed",
                    "action": {"type": "open_page", "url": "https://example.com/x"}}),
            ),
            opaque(
                ProviderKind::OpenAiResponses,
                serde_json::json!({"type": "web_search_call", "id": "ws_3", "status": "failed",
                    "action": {"type": "search", "query": "q"}}),
            ),
        ];
        let found = web_searches(&blocks);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].1.query, "weather paris");
        assert_eq!(found[0].1.results.as_ref().unwrap()[0].domain(), "meteo.fr");
        assert_eq!(found[1].1.query, "https://example.com/x");
        assert_eq!(found[1].1.results, None, "not listed");
        assert_eq!(found[2].1.error.as_deref(), Some(""));
    }

    #[test]
    fn openai_actions_keep_their_kind_page_and_pattern() {
        let v = serde_json::json!({"type": "web_search_call", "id": "ws_4", "status": "completed",
            "action": {"type": "find_in_page", "url": "https://docs.rs/x", "pattern": "fn main"}});
        let s = openai_call(&v);
        assert_eq!(s.action, WebAction::FindInPage);
        assert_eq!(
            (s.url.as_str(), s.pattern.as_str()),
            ("https://docs.rs/x", "fn main")
        );
        assert_eq!(s.query, "fn main", "the query is what older readers show");
        // As the item starts: no action yet.
        let started = openai_call(&serde_json::json!({"type": "web_search_call", "id": "ws_5",
            "status": "in_progress"}));
        assert_eq!(started.action, WebAction::Search);
        assert_eq!((started.query.as_str(), &started.results), ("", &None));
        assert!(!started.failed());
        // A search's wire form is what it was.
        let plain = serde_json::to_value(WebSearch {
            id: "ws_1".into(),
            query: "q".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(plain, serde_json::json!({"id": "ws_1", "query": "q"}));
    }

    #[test]
    fn a_streaming_query_reads_as_far_as_it_came() {
        assert_eq!(partial_string("", "query"), None);
        assert_eq!(partial_string("{\"que", "query"), None);
        assert_eq!(partial_string("{\"query\": ", "query"), None);
        assert_eq!(
            partial_string("{\"query\": \"", "query").as_deref(),
            Some("")
        );
        assert_eq!(
            partial_string("{\"query\":\"rust 20", "query").as_deref(),
            Some("rust 20")
        );
        assert_eq!(
            partial_string("{\"query\":\"a \\\"b\\\" \\u00e9\"}", "query").as_deref(),
            Some("a \"b\" é")
        );
        assert_eq!(
            partial_string("{\"query\":\"cut \\u00", "query").as_deref(),
            Some("cut ")
        );
        assert_eq!(
            partial_string("{\"query\":\"x\\", "query").as_deref(),
            Some("x")
        );
    }

    #[test]
    fn sources_are_kept_once_per_url() {
        let mut list = Vec::new();
        add_source(&mut list, WebSource::new("https://a.com/x", ""));
        add_source(&mut list, WebSource::new("https://a.com/x", "A"));
        add_source(&mut list, WebSource::new("https://a.com/x", "B"));
        add_source(&mut list, WebSource::new("", "none"));
        assert_eq!(list, [WebSource::new("https://a.com/x", "A")]);
    }
}
