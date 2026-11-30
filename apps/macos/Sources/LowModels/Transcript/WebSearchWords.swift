import Foundation
import LowProtocol

// Web searches in the transcript, the Swift twin of `low_view::search`: a search is a tool
// cell of its step (verb `web_search`, the query as its argument), so it keeps the steps'
// rhythm: "Searched the web · rust 2027 edition · 5 results", which opens to the results
// as links with their domain; a failed one reads "Web search failed · search limit
// reached". An answer that cited pages has a "Sources" row under it.
//
// While the provider runs it (its cell streams, with no summary) the row is live, in the
// present tense: "Searching the web · rust 2027 edition…" ("Searching the web…" until the
// query comes), "Opening docs.rs…", "Finding "fn main" on docs.rs…". Done, the same row
// reads "Searched the web · rust 2027 edition · 5 results", "Opened docs.rs", "Looked for
// "fn main" on docs.rs".

/// A search's row in parts (`low_view::search::Words`): its name, its argument and its
/// details; `phrase` when the name and the argument read as one phrase ("Opened docs.rs").
public struct WebSearchRowWords: Hashable, Sendable {
    public var name: String
    public var argument: String
    public var details: String
    public var phrase: Bool
}

/// The words of a web search's row and of an answer's sources.
public enum WebSearchWords {
    /// The verb of a search's tool cell (its title is `web_search <query>`).
    public static let verb = "web_search"
    /// What a search that worked is called on its row.
    public static let searched = "Searched the web"
    /// What a search still running is called on its row.
    public static let searching = "Searching the web"
    /// What a search that failed is called on its row.
    public static let failed = "Web search failed"
    /// The label of the row of pages an answer cited.
    public static let sources = "Sources"

    /// "5 results", "1 result", "no results"; empty when the provider did not list them.
    public static func count(_ s: WebSearch) -> String {
        guard let results = s.results else { return "" }
        switch results.count {
        case 0: return "no results"
        case 1: return "1 result"
        case let n: return "\(n) results"
        }
    }

    /// What the row says after its name: the count, or why it failed ("" when the
    /// provider gave no reason).
    public static func details(_ s: WebSearch) -> String {
        s.error ?? count(s)
    }

    /// The row's name: "Searched the web" or "Web search failed".
    public static func name(_ s: WebSearch) -> String {
        s.failed ? failed : searched
    }

    /// The query as the row shows it: left out when the search failed.
    public static func query(_ s: WebSearch) -> String {
        s.failed ? "" : s.query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The row as one line: "Searched the web · query · 5 results", "Web search failed ·
    /// reason". Empty parts are left out.
    public static func line(_ s: WebSearch) -> String {
        [name(s), query(s), details(s)]
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
            .joined(separator: " \u{00b7} ")
    }

    /// The page of an open or a find, by its domain; empty when the provider did not say.
    static func page(_ s: WebSearch) -> String {
        let trim = { (t: String) in t.trimmingCharacters(in: .whitespacesAndNewlines) }
        let url = trim(s.url).isEmpty ? trim(s.query) : trim(s.url)
        return url.contains("://") || url.contains(".") ? domain(url) : ""
    }

    /// A search's row in parts, `live` while the provider runs it.
    public static func words(_ s: WebSearch, live: Bool) -> WebSearchRowWords {
        var w = WebSearchRowWords(name: "", argument: "", details: "", phrase: false)
        if s.failed && !live {
            w.name = failed
            w.details = details(s)
            return w
        }
        switch s.action {
        case .search:
            w.name = live ? searching : searched
            w.argument = s.query.trimmingCharacters(in: .whitespacesAndNewlines)
            if !live { w.details = count(s) }
        case .openPage:
            w.phrase = true
            w.name = live ? "Opening" : "Opened"
            let d = page(s)
            w.argument = d.isEmpty ? "a page" : d
        case .findInPage:
            w.phrase = true
            let pattern = s.pattern.trimmingCharacters(in: .whitespacesAndNewlines)
            switch (live, pattern.isEmpty) {
            case (true, false): w.name = "Finding"
            case (true, true): w.name = "Looking in"
            case (false, false): w.name = "Looked for"
            case (false, true): w.name = "Looked in"
            }
            let d = page(s)
            let on: String
            if d.isEmpty {
                on = pattern.isEmpty ? "a page" : ""
            } else {
                on = pattern.isEmpty ? d : "on \(d)"
            }
            w.argument =
                pattern.isEmpty
                ? on : ["\"\(pattern)\"", on].filter { !$0.isEmpty }.joined(separator: " ")
        }
        if live {
            if w.argument.isEmpty { w.name += "\u{2026}" } else { w.argument += "\u{2026}" }
        }
        return w
    }

    /// The row as one line, `live` while it runs: "Searching the web · query…", "Opened
    /// docs.rs", "Searched the web · query · 5 results". Empty parts are left out.
    public static func line(_ s: WebSearch, live: Bool) -> String {
        let w = words(s, live: live)
        let head =
            w.phrase
            ? [w.name, w.argument].filter { !$0.isEmpty }.joined(separator: " ")
            : [w.name, w.argument].filter { !$0.isEmpty }.joined(separator: " \u{00b7} ")
        return [head, w.details].filter { !$0.isEmpty }.joined(separator: " \u{00b7} ")
    }

    /// What a screen reader says of the row after its name: "5 results", "failed, search
    /// limit reached", "failed".
    public static func spoken(_ s: WebSearch) -> String {
        guard let reason = s.error else { return count(s) }
        let r = reason.trimmingCharacters(in: .whitespacesAndNewlines)
        return r.isEmpty ? "failed" : "failed, \(r)"
    }

    /// A result as its link reads: its title, else its URL.
    public static func title(_ page: WebSource) -> String {
        let t = page.title.trimmingCharacters(in: .whitespacesAndNewlines)
        return t.isEmpty ? page.url : t
    }

    /// A page's host without its scheme, port, path and `www.`:
    /// `https://www.rust-lang.org/learn` -> `rust-lang.org` (`low_types::search::domain`).
    public static func domain(_ url: String) -> String {
        var rest = Substring(url)
        if let scheme = rest.range(of: "://") { rest = rest[scheme.upperBound...] }
        var host = rest.prefix { $0 != "/" && $0 != "?" && $0 != "#" }
        if let at = host.lastIndex(of: "@") { host = host[host.index(after: at)...] }
        if let colon = host.lastIndex(of: ":") {
            let port = host[host.index(after: colon)...]
            if port.allSatisfy({ $0.isASCII && $0.isNumber }) { host = host[..<colon] }
        }
        if host.hasPrefix("www.") { host = host.dropFirst(4) }
        return String(host)
    }

    /// The domains of an answer's sources, once each, in order, with the first page of
    /// each: the "Sources" row links one per domain.
    public static func sourceDomains(_ sources: [WebSource]) -> [(domain: String, page: WebSource)]
    {
        var out: [(domain: String, page: WebSource)] = []
        for page in sources {
            let d = domain(page.url)
            if !d.isEmpty, !out.contains(where: { $0.domain == d }) { out.append((d, page)) }
        }
        return out
    }
}
