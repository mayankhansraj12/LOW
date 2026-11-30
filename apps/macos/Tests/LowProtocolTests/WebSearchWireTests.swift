import Foundation
import LowProtocol
import Testing

/// Web searches on the wire (bridge-protocol.md 9.2): a tool cell's `search`, an assistant
/// cell's `sources`, a sign-in account's `search_refused` and a usage's `web_searches` are
/// optional, decode as the host sends them and encode back the same.
@Suite("Wire: web searches")
struct WebSearchWireTests {
    /// `tests/fixtures/ui/screens/search.jsonl`, from this file's path.
    private static let replay: URL = {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { url.deleteLastPathComponent() }
        return url.appendingPathComponent("tests/fixtures/ui/screens/search.jsonl")
    }()

    /// `tests/fixtures/ui/screens/live-search.jsonl`: the same turn, its second search
    /// still running.
    private static let liveReplay: URL = replay.deletingLastPathComponent()
        .appendingPathComponent("live-search.jsonl")

    /// The answer to `session.attach` in the replay.
    private func attached(_ replay: URL = Self.replay) throws -> JSONValue {
        let text = try String(contentsOf: replay, encoding: .utf8)
        let lines = try text.split(separator: "\n").map {
            try Wire.decode(JSONValue.self, from: Data($0.utf8))
        }
        let attach = try #require(
            lines.first { $0["msg"]?["method"]?.stringValue == "session.attach" })
        let id = try #require(attach["msg"]?["id"])
        let answer = try #require(
            lines.first { $0["dir"]?.stringValue == "h2c" && $0["msg"]?["id"] == id })
        return try #require(answer["msg"]?["result"])
    }

    @Test("the search replay's cells carry their searches and the answer's sources")
    func replayCells() throws {
        let raw = try attached()
        let state = try raw.decode(SessionState.self)
        let found = try #require(state.cells[1].search)
        #expect(found.id == "srvtoolu_01")
        #expect(found.query == "rust 2027 edition release")
        #expect(found.results?.count == 5 && found.error == nil)
        #expect(found.results?.first?.title == "Announcing Rust 2027")
        let failed = try #require(state.cells[2].search)
        #expect(failed.failed && failed.error == "search limit reached" && failed.results == nil)
        #expect(state.cells[3].sources?.map(\.url).count == 2)
        #expect(state.cells[0].search == nil && state.cells[0].sources == nil)
        // Encoded back, the cells are the same JSON the host sent.
        #expect(try JSONValue(encoding: state.cells) == raw["cells"])
    }

    @Test("a live search is a streaming tool cell with no summary, the done one finished")
    func liveCells() throws {
        let raw = try attached(Self.liveReplay)
        let state = try raw.decode(SessionState.self)
        let done = state.cells[1]
        #expect(done.search?.id == "srvtoolu_01" && done.search?.results?.count == 5)
        #expect(!done.streaming && done.summary?.ok == true)
        let live = state.cells[2]
        #expect(live.kind == .tool && live.streaming && live.summary == nil)
        #expect(live.title == "web_search rust 2027 gen blocks")
        #expect(
            live.search == WebSearch(id: "srvtoolu_02", query: "rust 2027 gen blocks"))
        #expect(state.cells.count == 3, "no answer yet")
        #expect(try JSONValue(encoding: state.cells) == raw["cells"])
    }

    @Test("the plan's open and find carry their action, page and pattern")
    func actions() throws {
        let find = try Wire.decode(
            WebSearch.self,
            from: Data(
                #"{"id":"ws_3","query":"fn main","action":"find_in_page","url":"https://docs.rs/x","pattern":"fn main"}"#
                    .utf8))
        #expect(find.action == .findInPage && find.url == "https://docs.rs/x")
        #expect(find.pattern == "fn main")
        #expect(
            try JSONValue(encoding: find)
                == JSONValue(encoding: [
                    "id": "ws_3", "query": "fn main", "action": "find_in_page",
                    "url": "https://docs.rs/x", "pattern": "fn main",
                ]))
        let unknown = try Wire.decode(
            WebSearch.self, from: Data(#"{"id":"ws_4","action":"scroll_page"}"#.utf8))
        #expect(unknown.action == .search)
        #expect(try JSONValue(encoding: WebSearch(id: "ws_5"))["action"] == nil)
    }

    @Test("old hosts leave the fields out; empty parts stay out on the way back")
    func optional() throws {
        let cell = try Wire.decode(
            Cell.self,
            from: Data(
                #"{"index":0,"version":1,"kind":"tool","title":"bash ls","text":"","text_len":0,"blocks":[],"streaming":false}"#
                    .utf8))
        #expect(cell.search == nil && cell.sources == nil)

        let bare = try Wire.decode(
            WebSearch.self, from: Data(#"{"id":"ws_1","error":""}"#.utf8))
        #expect(bare.query.isEmpty && bare.results == nil && bare.failed)
        #expect(try JSONValue(encoding: bare) == JSONValue(encoding: ["id": "ws_1", "error": ""]))
        let page = try Wire.decode(WebSource.self, from: Data(#"{"url":"https://a.org"}"#.utf8))
        #expect(page.title.isEmpty)
        #expect(try JSONValue(encoding: page) == JSONValue(encoding: ["url": "https://a.org"]))

        let key = try Wire.decode(
            KeyStatus.self,
            from: Data(
                #"{"provider":"chatgpt","source":"keychain","search_refused":["gpt-6-luna"]}"#.utf8)
        )
        #expect(key.searchRefused == ["gpt-6-luna"])
        let old = try Wire.decode(
            KeyStatus.self, from: Data(#"{"provider":"openai","source":"missing"}"#.utf8))
        #expect(old.searchRefused == nil)

        let usage = try Wire.decode(
            Usage.self,
            from: Data(
                #"{"input":1,"cache_read":0,"cache_write":0,"output":2,"web_searches":3}"#.utf8))
        #expect(usage.webSearches == 3)
        #expect(try JSONValue(encoding: Usage())["web_searches"] == nil)
    }
}
