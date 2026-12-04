import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// A long session's cells, seven a turn as `low_view::fixtures::long_session` makes them: a
/// user message, reasoning, an answer, three reads, a final answer.
func longCell(_ i: Int) -> Cell {
    switch i % 7 {
    case 0: return Cell(index: i, version: 1, kind: .user, text: "message \(i)")
    case 1: return Cell(index: i, version: 1, kind: .thinking, text: "thinking", elapsedMs: 900)
    case 2:
        return Cell(
            index: i, version: 1, kind: .assistant, blocks: [Block(.paragraph, [Span("Reading.")])])
    case 6:
        return Cell(
            index: i, version: 1, kind: .assistant, blocks: [Block(.paragraph, [Span("Done.")])])
    default:
        let title = "read src/f\(i).rs"
        return Cell(
            index: i, version: 1, kind: .tool, title: title,
            summary: ToolSummary(ok: true, title: title, tokens: 10))
    }
}

/// A host that holds a session's cells and answers `session.cells` from them, at most
/// `most` a page, and holds its answers while `held`.
final class PagingHost: @unchecked Sendable {
    let fake = FakeHost()
    let id: SessionID
    let total: Int
    private let lock = NSLock()
    private var holding = false
    private let most: Int

    init(id: SessionID = "s1", total: Int, most: Int = 500) {
        self.id = id
        self.total = total
        self.most = most
        fake.on(RPC.SessionCells.self) { [self] query in
            while self.lock.withLock({ self.holding }) {
                try await Task.sleep(for: .milliseconds(1))
            }
            let limit = min(query.limit, self.most)
            let from = max(0, query.before - limit)
            return CellList(cells: (from..<max(from, query.before)).map(longCell))
        }
    }

    var held: Bool {
        get { lock.withLock { holding } }
        set { lock.withLock { holding = newValue } }
    }

    /// The state of an attach that holds the last `window` cells.
    func state(window: Int = 200, seq: Int = 0) -> SessionState {
        SessionState(
            id: id, seq: seq, cwd: "/p", totalCells: total,
            cells: (max(0, total - window)..<total).map(longCell), status: Status(model: "m"))
    }

    /// The `session.cells` asked for: (before, limit).
    var pages: [(before: Int, limit: Int)] {
        fake.params(of: "session.cells").map {
            ($0["before"]?.intValue ?? -1, $0["limit"]?.intValue ?? -1)
        }
    }
}

@MainActor
@Suite("Earlier history: the runway, the top, staging and the cut on leaving (3.3)")
struct TranscriptPagingTests {
    private func transcript(_ host: PagingHost, window: Int = 200) -> TranscriptModel {
        let model = TranscriptModel(session: host.id, client: host.fake, env: .testing())
        model.reset(host.state(window: window))
        return model
    }

    /// The rows, rails and reply ends equal the whole transcript grouped at once.
    private func grouped(_ t: TranscriptModel) -> Bool {
        let whole = t.wholeGrouping
        return t.rows == whole.rows && t.railFromAbove == whole.railFromAbove
            && t.railToBelow == whole.railToBelow && t.replyEnds == whole.replyEnds
            && t.latestReplyEnd == whole.latestReplyEnd && t.lastUserIndex == whole.lastUserIndex
    }

    @Test("a row within the runway fetches one page, and the runway is checked again after it")
    func runway() async throws {
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        #expect(t.firstIndex == 800 && t.runway == 150 && t.pageSize == 200)
        t.rowAppeared(990)
        t.rowAppeared(960)
        await t.settle()
        #expect(host.pages.isEmpty, "190 and 160 cells from the first: outside the runway")
        t.rowAppeared(940)
        await t.settle()
        #expect(host.pages.map(\.before) == [800] && host.pages.map(\.limit) == [200])
        #expect(t.firstIndex == 600)
        #expect(t.cells.map(\.index) == Array(600..<1_000))
        #expect(grouped(t))
        // 340 cells from the first now: no second page.
        t.rowAppeared(930)
        await t.settle()
        #expect(host.pages.count == 1)

        // A host that answers short pages: the runway is still short after one, so the next
        // goes without another row appearing.
        let short = PagingHost(total: 1_000, most: 60)
        let s = transcript(short)
        s.rowAppeared(830)
        await s.settle()
        #expect(short.pages.map(\.before) == [800, 740])
        #expect(s.firstIndex == 680, "830 is 150 from it: the runway is full")
        #expect(grouped(s))
    }

    @Test("a second fetch waits for the first")
    func oneAtATime() async throws {
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        host.held = true
        t.rowAppeared(900)
        await eventually { host.pages.count == 1 }
        #expect(t.isLoadingEarlier)
        t.rowAppeared(850)
        t.rowAppeared(810)
        t.topReached()
        #expect(host.pages.count == 1)
        host.held = false
        await t.settle()
        // The top was reached meanwhile: once the page is in, one of 500 goes.
        #expect(host.pages.map(\.before) == [800, 600])
        #expect(host.pages.map(\.limit) == [200, 500])
        #expect(t.firstIndex == 100)
        #expect(!t.isLoadingEarlier)
        #expect(grouped(t))
    }

    @Test("the top of the transcript asks for 500 cells; at the first cell it asks nothing")
    func top() async throws {
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        #expect(t.pageMax == 500)
        t.topReached()
        await t.settle()
        #expect(host.pages.map(\.limit) == [500])
        #expect(t.firstIndex == 300)
        t.topReached()
        await t.settle()
        #expect(t.firstIndex == 0 && !t.hasEarlier)
        t.topReached()
        t.rowAppeared(0)
        await t.settle()
        #expect(host.pages.count == 2)
    }

    @Test("a parked session fetches nothing; shown again it checks the runway")
    func parked() async throws {
        let host = PagingHost(total: 1_000)
        host.fake.reply(RPC.SessionAttach.self, with: host.state())
        let session = SessionModel(id: host.id, client: host.fake, env: .testing())
        try await session.attach()
        let t = session.transcript
        await session.park()
        #expect(session.isParked && session.attachState == .attached)
        t.rowAppeared(810)
        t.topReached()
        await t.settle()
        #expect(host.pages.isEmpty)
        try await session.unpark()
        await t.settle()
        #expect(host.pages.map(\.before) == [800])
        // Detached, the same.
        await session.detach()
        t.rowAppeared(610)
        await t.settle()
        #expect(host.pages.count == 1)
    }

    @Test("with no view a page goes in at once; with one it waits for commitStaged")
    func staging() async throws {
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        t.rowAppeared(850)
        await t.settle()
        #expect(t.staged == 0 && t.firstIndex == 600)

        let viewed = transcript(PagingHost(total: 1_000))
        viewed.commitsThroughView = true
        viewed.rowAppeared(850)
        await viewed.settle()
        #expect(viewed.staged == 1)
        #expect(viewed.firstIndex == 800, "it waits")
        #expect(!viewed.isLoadingEarlier)
        let rows = viewed.rows
        // Nothing more is fetched while a page waits.
        viewed.rowAppeared(801)
        viewed.topReached()
        await viewed.settle()
        #expect(viewed.staged == 1)
        #expect(viewed.commitStaged() == 200)
        #expect(viewed.firstIndex == 600 && viewed.rows.count > rows.count)
        // The turns that were held keep their rows; the one the page joins is whole now.
        let after = { (row: TranscriptRow) in row.firstIndex >= 805 }
        #expect(viewed.rows.filter(after) == rows.filter(after))
        #expect(grouped(viewed))
        #expect(viewed.commitStaged() == 0)
        // The top was reached while the page waited: the next one goes now, and waits too.
        await viewed.settle()
        #expect(viewed.staged == 2 && viewed.firstIndex == 600)
        // A view that goes away puts in what waits.
        viewed.commitsThroughView = false
        #expect(viewed.firstIndex == 100)
        #expect(grouped(viewed))
    }

    @Test("prepare cuts a page's messages before they go in; its results are the cells' drawn")
    func prepare() async throws {
        final class Drawn: Sendable {
            let index: Int
            init(_ index: Int) { self.index = index }
        }
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        t.prepare = { cells in
            var out: [Int: any AnyObject & Sendable] = [:]
            for cell in cells where cell.kind == .assistant { out[cell.index] = Drawn(cell.index) }
            return out
        }
        t.rowAppeared(800)
        await t.settle()
        let page = t.cells.prefix(200)
        let marked = page.filter { $0.drawn != nil }
        #expect(page.count == 200 && marked.count == page.filter { $0.kind == .assistant }.count)
        #expect(
            marked.allSatisfy { $0.kind == .assistant && ($0.drawn as? Drawn)?.index == $0.index })
    }

    @Test("⌥↑ and reveal put a page in at once, after a page that waits for the view")
    func asked() async throws {
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        t.commitsThroughView = true
        t.rowAppeared(820)
        await t.settle()
        #expect(t.staged == 1 && t.firstIndex == 800)
        // The waiting page is the one asked for: it goes in at once.
        try await t.loadEarlier(limit: 50)
        #expect(t.firstIndex == 600)
        #expect(host.pages.map(\.limit) == [200])
        try await t.loadEarlier(limit: 50)
        #expect(t.firstIndex == 550)
        #expect(host.pages.map(\.limit) == [200, 50])
        #expect(t.staged == 1)
        #expect(grouped(t))
        // reveal walks back until it holds the cell.
        await t.reveal(cell: 120)
        #expect(t.firstIndex <= 120)
        #expect(t.cellRequest?.index == 120)
        #expect(grouped(t))
    }

    @Test("a page that comes back after a rewind is dropped")
    func stalePage() async throws {
        let host = PagingHost(total: 1_000)
        let t = transcript(host)
        host.held = true
        t.rowAppeared(820)
        await eventually { t.isLoadingEarlier }
        t.apply(SessionUpdate(id: host.id, seq: 1, truncate: 900))
        #expect(t.firstIndex == 800 && t.cells.count == 100)
        t.apply(SessionUpdate(id: host.id, seq: 2, truncate: 700))
        #expect(t.cells.isEmpty && t.firstIndex == 700)
        host.held = false
        await t.settle()
        #expect(t.cells.isEmpty)
        #expect(t.rows.isEmpty)
    }

    @Test("a session left at its end keeps the attach window; left scrolled up it keeps all")
    func cutOnLeaving() async throws {
        let host = PagingHost(total: 1_000)
        host.fake.reply(RPC.SessionAttach.self, with: host.state())
        let session = SessionModel(id: host.id, client: host.fake, env: .testing())
        try await session.attach()
        let t = session.transcript
        t.cutAfter = .zero
        try await t.loadEarlier()
        try await t.loadEarlier()
        #expect(t.cells.count == 600)
        let opened = try #require(t.cell(at: 995))
        t.setOpen(opened, true)
        #expect(t.follow.following)
        await session.park()
        await t.settle()
        #expect(t.cells.count == 200 && t.firstIndex == 800)
        #expect(t.cell(at: 995) === opened && opened.isOpen == true)
        #expect(grouped(t))
        #expect(host.fake.params(of: "session.visible") == [["id": "s1", "visible": false]])
        try await session.unpark()
        #expect(t.cells.count == 200)

        // Scrolled up, the place read stays held.
        try await t.loadEarlier()
        t.userScrolled(.up, distanceFromEnd: 4_000)
        #expect(!t.follow.following)
        let held = t.cells
        await session.park()
        await t.settle()
        #expect(t.cells.count == 400)
        #expect(zip(t.cells, held).allSatisfy { $0 === $1 })
        try await session.unpark()
        #expect(zip(t.cells, held).allSatisfy { $0 === $1 })

        // Back before the cut is made: nothing is cut.
        t.jumpToLatest()
        t.cutAfter = .seconds(30)
        await session.park()
        try await session.unpark()
        await t.settle()
        #expect(t.cells.count == 400)

        // Low-memory mode cuts to its own window.
        let small = PagingHost(total: 1_000)
        var hello = Hello.shellTest()
        hello.lowMemory = true
        small.fake.reply(RPC.SessionAttach.self, with: small.state(window: 100))
        let lean = SessionModel(id: small.id, client: small.fake, env: .testing(hello: hello))
        try await lean.attach()
        lean.transcript.cutAfter = .zero
        #expect(lean.transcript.pageSize == 100 && lean.transcript.runway == 75)
        try await lean.transcript.loadEarlier()
        #expect(lean.transcript.cells.count == 200)
        await lean.park()
        await lean.transcript.settle()
        #expect(lean.transcript.cells.count == 100)
    }

    @Test("the paging numbers are the token file's")
    func tokens() throws {
        let url = Fixture.directory.deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("docs/design/tokens.toml")
        let toml = try String(contentsOf: url, encoding: .utf8)
        let limits = Self.table("limits", in: toml)
        let lean = Self.table("low_memory", in: toml)
        #expect(limits["transcript_page"] == TranscriptLimits.page)
        #expect(limits["transcript_page_max"] == TranscriptLimits.pageMax)
        #expect(limits["transcript_runway"] == TranscriptLimits.runway)
        #expect(limits["transcript_preload_max"] == TranscriptLimits.preloadMax)
        #expect(limits["transcript_window"] == HostInfo().window)
        #expect(limits["kept_sessions"] == SessionStore.keptSessions)
        #expect(lean["transcript_page"] == TranscriptLimits.pageLowMemory)
        #expect(lean["transcript_runway"] == TranscriptLimits.runwayLowMemory)
        #expect(lean["transcript_preload_max"] == TranscriptLimits.preloadMaxLowMemory)
        #expect(lean["kept_sessions"] == SessionStore.keptSessionsLowMemory)
        #expect(lean["transcript_page_max"] == nil, "the same 500 in low-memory mode")
    }

    /// The integers of a table of the token file: `key = 12  # comment`.
    static func table(_ name: String, in toml: String) -> [String: Int] {
        var out: [String: Int] = [:]
        var inside = false
        for raw in toml.split(separator: "\n") {
            let line = raw.split(separator: "#", maxSplits: 1).first.map(String.init) ?? ""
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("[") {
                inside = trimmed == "[\(name)]"
                continue
            }
            guard inside else { continue }
            let parts = trimmed.split(separator: "=", maxSplits: 1)
            guard parts.count == 2,
                let value = Int(parts[1].trimmingCharacters(in: .whitespaces))
            else { continue }
            out[parts[0].trimmingCharacters(in: .whitespaces)] = value
        }
        return out
    }
}
