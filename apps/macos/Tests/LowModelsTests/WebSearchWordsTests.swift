import Foundation
import LowModels
import LowProtocol
import Testing

/// A web search's row and an answer's sources, in the words of `low_view::search`, and the
/// cells that carry them.
@MainActor
@Suite("Web search words")
struct WebSearchWordsTests {
    private func found(_ n: Int) -> WebSearch {
        WebSearch(
            id: "srvtoolu_1", query: "rust 2027 edition",
            results: (0..<n).map {
                WebSource(url: "https://www.site\($0).org/p", title: "Page \($0)")
            })
    }

    @Test("a search reads as a step row")
    func line() {
        #expect(WebSearchWords.line(found(5)) == "Searched the web · rust 2027 edition · 5 results")
        #expect(WebSearchWords.line(found(1)) == "Searched the web · rust 2027 edition · 1 result")
        #expect(
            WebSearchWords.line(found(0)) == "Searched the web · rust 2027 edition · no results")
        var unlisted = found(0)
        unlisted.results = nil
        #expect(WebSearchWords.line(unlisted) == "Searched the web · rust 2027 edition")
        var failed = unlisted
        failed.error = "search limit reached"
        #expect(WebSearchWords.line(failed) == "Web search failed · search limit reached")
        #expect(WebSearchWords.spoken(failed) == "failed, search limit reached")
        failed.error = ""
        #expect(WebSearchWords.line(failed) == "Web search failed")
        #expect(WebSearchWords.spoken(failed) == "failed")
        #expect(WebSearchWords.spoken(found(5)) == "5 results")
    }

    @Test("a page's domain and its link's words")
    func domains() {
        #expect(WebSearchWords.domain("https://www.rust-lang.org/learn") == "rust-lang.org")
        #expect(WebSearchWords.domain("http://user@example.com:8080/a?b#c") == "example.com")
        #expect(WebSearchWords.domain("blog.rust-lang.org") == "blog.rust-lang.org")
        #expect(WebSearchWords.domain("https://[::1]:80/") == "[::1]")
        #expect(WebSearchWords.title(WebSource(url: "https://a.org/x")) == "https://a.org/x")
        #expect(WebSearchWords.title(WebSource(url: "https://a.org/x", title: " A ")) == "A")
    }

    @Test("the Sources row links one page a domain, in order")
    func sources() {
        let pages = [
            WebSource(url: "https://blog.rust-lang.org/a", title: "A"),
            WebSource(url: "https://lwn.net/1"),
            WebSource(url: "https://blog.rust-lang.org/b", title: "B"),
            WebSource(url: ""),
        ]
        let domains = WebSearchWords.sourceDomains(pages)
        #expect(domains.map(\.domain) == ["blog.rust-lang.org", "lwn.net"])
        #expect(domains.map(\.page.title) == ["A", ""])
    }

    @Test("a put carries the search and the sources into the cell model")
    func cellModel() {
        let search = Cell(
            index: 1, version: 1, kind: .tool, title: "web_search rust 2027 edition",
            summary: ToolSummary(ok: true, title: "web_search rust 2027 edition"), search: found(2))
        let model = CellModel(search)
        #expect(model.search == found(2))
        #expect(model.cell == search)
        let answer = Cell(
            index: 1, version: 2, kind: .assistant,
            sources: [WebSource(url: "https://lwn.net/1", title: "LWN")])
        model.put(answer)
        #expect(model.search == nil)
        #expect(model.sources?.map(\.url) == ["https://lwn.net/1"])
    }

    @Test("a session's totals count its web searches")
    func usage() {
        #expect(UsageWords.webSearches(0) == nil)
        #expect(UsageWords.webSearches(1) == "1 web search")
        #expect(UsageWords.webSearches(3) == "3 web searches")
    }
}
