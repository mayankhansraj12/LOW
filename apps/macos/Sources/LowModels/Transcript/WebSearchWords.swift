import Foundation
import LowProtocol

// Web searches in the transcript, the Swift twin of `low_view::search`: a search is a tool
// cell of its step (verb `web_search`, the query as its argument), so it keeps the steps'
// rhythm: "Searched the web · rust 2027 edition · 5 results", which opens to the results
// as links with their domain; a failed one reads "Web search failed · search limit
// reached". An answer that cited pages has a "Sources" row under it.

/// The words of a web search's row and of an answer's sources.
public enum WebSearchWords {
    /// The verb of a search's tool cell (its title is `web_search <query>`).
    public static let verb = "web_search"
    /// What a search that worked is called on its row.
    public static let searched = "Searched the web"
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
