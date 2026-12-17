import Foundation
import LowClient
import LowModels
import LowProtocol
import Observation
import Testing

/// A clock the test moves by hand.
final class TranscriptClock: WallClock, @unchecked Sendable {
    private let lock = NSLock()
    private var date: Date

    init(_ date: Date = Date(timeIntervalSinceReferenceDate: 0)) {
        self.date = date
    }

    func now() -> Date { lock.withLock { date } }

    func advance(_ seconds: TimeInterval) {
        lock.withLock { date = date.addingTimeInterval(seconds) }
    }
}

/// A session attached to a fixture's session, and the fixture's updates for it, applied
/// one at a time by the test.
@MainActor
struct Replay {
    let host: FakeHost
    let model: SessionModel
    let updates: [SessionUpdate]

    init(_ name: String, id: SessionID, window: Int = 200, env: AppEnvironment = .testing())
        async throws
    {
        let fixture = try Fixture.named(name)
        host = FakeHost()
        FixturePlayer.install(fixture, on: host)
        model = SessionModel(id: id, client: host, env: env)
        try await model.attach(window: window)
        var updates: [SessionUpdate] = []
        for case .session(let u) in try fixture.events() where u.id == id { updates.append(u) }
        self.updates = updates
    }

    var transcript: TranscriptModel { model.transcript }

    /// Apply the updates up to and including `seq`.
    func play(through seq: Int = .max) {
        for u in updates where u.seq > model.seq && u.seq <= seq { model.apply(u) }
    }
}

@MainActor
@Suite("Transcript rows, open cards, paging and following")
struct TranscriptRowsTests {
    let tools: SessionID = "20261127-0931-r7c2xd"
    let basic: SessionID = "20261127-0915-k3f9aq"
    let paged: SessionID = "20261126-1702-p8w2mz"

    @Test("the tools fixture: each tool's state and card as the turn goes")
    func toolsFixture() async throws {
        let r = try await Replay("chat_tools_approval", id: tools)
        let t = r.transcript
        #expect(t.isLoaded)
        #expect(t.rows.isEmpty)
        r.play(through: 3)
        let edit = try #require(t.cell(at: 4))
        #expect(t.toolState(edit) == .waiting)
        #expect(!t.isOpen(edit))
        r.play(through: 4)
        #expect(t.toolState(edit) == .running)
        r.play(through: 5)
        #expect(t.toolState(edit) == .done)
        // `edit` stays closed even with output.
        #expect(edit.textLen > 0 && !t.isOpen(edit))

        r.play(through: 6)
        let ask = try #require(t.cell(at: 5))
        #expect(t.toolState(ask) == .running)
        #expect(t.firstPending?.id == 2)
        r.play(through: 11)
        let bash = try #require(t.cell(at: 6))
        // A running tool that prints output shows its card.
        #expect(t.toolState(bash) == .running)
        #expect(t.isOpen(bash))
        r.play(through: 13)
        // It ended well: the card closes to a row.
        #expect(t.toolState(bash) == .done)
        #expect(!t.isOpen(bash))
        r.play(through: 14)
        #expect(t.toolState(try #require(t.cell(at: 8))) == .waiting)
        r.play()
        let push = try #require(t.cell(at: 8))
        #expect(t.toolState(push) == .denied)
        #expect(
            t.cells.map(\.kind) == [
                .user, .notice, .tool, .assistant, .tool, .tool, .tool, .tool, .tool, .assistant,
            ])
        // As steps: the plan's call, then the text that narrates the rest, its step, and the
        // answer.
        #expect(t.rows.map(\.firstIndex) == [0, 1, 2, 3, 4, 9])
        guard case .step(let step) = t.rows[4] else {
            Issue.record("a step")
            return
        }
        #expect(step.narration == .text(3) && step.cells == Array(4...8))
        #expect(step.actions == 5 && step.state == .done && !t.isOpen(step: step))
        #expect(t.railToBelow.isEmpty && t.railFromAbove.isEmpty)
        // Each on its own row: every cell is a row.
        t.toolSteps = .separate
        #expect(t.rows == (0...9).map(TranscriptRow.cell))
        #expect(t.replyEnds == [9])
        #expect(t.latestReplyEnd == 9)
        #expect(t.changedPaths == ["src/parse.rs"])
        #expect(t.cell(at: 9)?.blocks.count == 8)
    }

    @Test("the basic fixture: a reply line after each finished turn")
    func basicFixture() async throws {
        let r = try await Replay("chat_basic", id: basic)
        let t = r.transcript
        #expect(t.replyEnds == [1])
        #expect(t.latestReplyEnd == 1)
        r.play(through: 5)
        // The new turn runs: its reply is not finished yet.
        #expect(t.busy)
        #expect(t.replyEnds == [1])
        #expect(t.latestReplyEnd == nil)
        let thinking = try #require(t.cell(at: 3))
        #expect(thinking.elapsedMs == 880)
        #expect(thinking.wordCount == 16)
        r.play()
        #expect(t.replyEnds == [1, 4])
        #expect(t.latestReplyEnd == 4)
        #expect(t.lastTurn?.wallMs == 5240)
        #expect(t.isLocal)
        #expect(t.readTps == 400)
        #expect(t.modelName == "local/granite-4.2-3b")
    }

    @Test("show earlier pages back; expanding a cut tool card fetches its whole output once")
    func pagingAndFullText() async throws {
        let r = try await Replay("paging", id: paged, window: 3)
        let t = r.transcript
        t.toolSteps = .separate
        #expect(t.rows == [.cell(7), .cell(8), .cell(9)])
        #expect(t.hasEarlier)
        try await t.loadEarlier(limit: 3)
        #expect(t.rows.map(\.id) == Array(4...9))
        try await t.loadEarlier(limit: 3)
        try await t.loadEarlier(limit: 3)
        #expect(!t.hasEarlier)
        #expect(t.rows.map(\.firstIndex) == Array(0...9))
        // Replayed from the log: `read` keeps ok, so a single read stays its own row.
        #expect(t.toolState(try #require(t.cell(at: 1))) == .done)

        let write = try #require(t.cell(at: 7))
        t.setOpen(write, true)
        let bench = try #require(t.cell(at: 8))
        #expect(bench.isCut)
        #expect(!t.isOpen(bench))
        t.setOpen(bench, true)
        for _ in 0..<200 where bench.fullTextState != .loaded {
            try await Task.sleep(for: .milliseconds(2))
        }
        #expect(bench.fullTextState == .loaded)
        #expect(bench.fullText?.utf8.count == bench.textLen)
        #expect(bench.fullText?.hasSuffix(bench.text) == true)
        await t.loadFullText(bench)
        // Once: an output that was not cut, and a second expand, ask nothing.
        #expect(r.host.params(of: "session.cell_text").count == 1)

        // A rewind truncates; the divider takes the index.
        r.play()
        #expect(t.rows == [.cell(0), .cell(1), .cell(2), .cell(3)])
        #expect(t.cell(at: 3)?.kind == .divider)
    }

    @Test("the failure rule: a failed call opens by itself only when its turn ended in failure")
    func failureRule() {
        func tool(_ i: Int, byUser: Bool = false) -> Cell {
            Cell(
                index: i, version: 1, kind: .tool, title: "bash cargo test", text: "FAILED\n",
                summary: ToolSummary(
                    ok: false, title: "bash cargo test", detail: "exit 101", byUser: byUser))
        }
        func session(_ after: [Cell], byUser: Bool = false) -> TranscriptModel {
            let s = SessionModel(id: "s", client: FakeHost(), env: .testing())
            let cells =
                [
                    Cell(index: 0, version: 1, kind: .user, text: "go", item: 1),
                    tool(1, byUser: byUser),
                ]
                + after
            s.reset(
                SessionState(
                    id: "s", cwd: "/p", totalCells: cells.count, cells: cells,
                    status: Status(model: "m")))
            return s.transcript
        }
        // The turn went on: a log line, closed.
        let went = session([
            Cell(index: 2, version: 1, kind: .assistant, blocks: [Block(.paragraph, [Span("ok")])])
        ])
        #expect(went.isOpen(try! #require(went.cell(at: 1))) == false)
        // Still the last thing, the turn not over: closed.
        let last = session([])
        #expect(last.isOpen(try! #require(last.cell(at: 1))) == false)
        // The turn's error came next: it opens.
        let failed = session([
            Cell(index: 2, version: 1, kind: .notice, level: .info, text: "retrying"),
            Cell(index: 3, version: 1, kind: .notice, level: .error, text: "turn failed"),
        ])
        #expect(failed.isOpen(try! #require(failed.cell(at: 1))))
        // The user's own `!command` (its summary says so): it opens though the turn went on.
        let mine = session(
            [
                Cell(
                    index: 2, version: 1, kind: .assistant,
                    blocks: [Block(.paragraph, [Span("ok")])])
            ],
            byUser: true)
        #expect(mine.isOpen(try! #require(mine.cell(at: 1))))
    }

    @Test("an upward scroll stops following; new content, a question and sending say so")
    func following() async throws {
        let r = try await Replay("chat_tools_approval", id: tools)
        let t = r.transcript
        #expect(t.follow.following)
        #expect(t.pill == nil)
        r.play(through: 2)
        t.userScrolled(.up, distanceFromEnd: 300)
        #expect(t.pill == .scrolledUp)
        r.play(through: 3)
        // The edit's approval arrived below: the view stays, the pill says so.
        #expect(!t.follow.following)
        #expect(t.pill == .approval)
        r.play(through: 4)
        #expect(t.pill == .newContent)
        r.play(through: 6)
        #expect(t.pill == .question)
        t.userScrolled(.down, distanceFromEnd: 12)
        #expect(t.pill == nil)

        // Sending follows again and asks the view to go to the end.
        t.userScrolled(.up, distanceFromEnd: 500)
        let requests = t.endRequests
        let other = try await Replay("chat_basic", id: basic)
        other.transcript.userScrolled(.up, distanceFromEnd: 500)
        let before = other.transcript.endRequests
        other.play(through: 1)
        #expect(other.transcript.follow.following)
        #expect(other.transcript.endRequests == before + 1)
        // A jump (the pill, End, ⌘↓) asks the view to go to the end too.
        t.jumpToLatest()
        #expect(t.follow.following)
        #expect(t.endRequests == requests + 1)
        t.didSend()
        #expect(t.endRequests == requests + 2)
    }

    @Test("reports start open and close when the next message is sent")
    func reports() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("composer"), on: host)
        let model = SessionModel(id: basic, client: host, env: .testing())
        try await model.attach()
        var updates: [SessionUpdate] = []
        for case .session(let u) in try Fixture.named("composer").events() { updates.append(u) }
        for u in updates where u.seq <= 7 { model.apply(u) }
        let t = model.transcript
        let context = try #require(t.cell(at: 3))
        #expect(context.kind == .report)
        #expect(t.isOpen(context))
        t.setOpen(context, true)
        for u in updates where u.seq > 7 && u.seq <= 16 { model.apply(u) }
        #expect(t.cell(at: 15)?.kind == .user)
        #expect(!t.isOpen(context))
        #expect(!t.isOpen(try #require(t.cell(at: 4))))
        t.toggle(context)
        #expect(t.isOpen(context))
    }

    @Test("reasoning rows start open with Show reasoning; Ctrl+T and Ctrl+O toggle")
    func toggles() async throws {
        let r = try await Replay("chat_basic", id: basic)
        r.play()
        let t = r.transcript
        let thinking = try #require(t.cell(at: 3))
        #expect(!t.showThinking)
        #expect(!t.isOpen(thinking))
        t.toggle(thinking)
        #expect(t.isOpen(thinking))
        t.toggleThinking()
        #expect(t.showThinking)
        #expect(thinking.isOpen == nil)
        #expect(t.isOpen(thinking))
        t.toggleThinking()
        #expect(!t.isOpen(thinking))

        let replay = try await Replay("chat_tools_approval", id: tools)
        replay.play()
        let u = replay.transcript
        let last = try #require(u.cell(at: 8))
        #expect(!u.isOpen(last))
        u.toggleLastTool()
        #expect(u.isOpen(last))
        u.toggleLastTool()
        #expect(!u.isOpen(last))

        u.toolSteps = .open
        #expect(u.isOpen(try #require(u.cell(at: 7))))
    }

    @Test("a reasoning row's word count changes at most four times a second")
    func words() async throws {
        let clock = TranscriptClock()
        var env = AppEnvironment.testing()
        env.clock = clock
        let model = SessionModel(id: "s", client: FakeHost(), env: env)
        model.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 1,
                cells: [Cell(index: 0, version: 1, kind: .thinking, text: "One", streaming: true)],
                status: Status(model: "local/m")))
        let cell = try #require(model.transcript.cell(at: 0))
        #expect(cell.shownWords == 1)
        var seq = 0
        func append(_ text: String, after seconds: TimeInterval) {
            clock.advance(seconds)
            seq += 1
            model.apply(
                SessionUpdate(
                    id: "s", seq: seq, cells: [.append(index: 0, version: seq + 1, text: text)]))
        }
        append(" two", after: 0.01)
        #expect(cell.shownWords == 2)
        append(" three", after: 0.1)
        append(" four", after: 0.1)
        #expect(cell.wordCount == 4)
        #expect(cell.shownWords == 2)
        append(" five", after: 0.06)
        #expect(cell.shownWords == 5)
        clock.advance(1)
        seq += 1
        model.apply(
            SessionUpdate(
                id: "s", seq: seq,
                cells: [.meta(index: 0, version: 99, streaming: false, elapsedMs: 1400)]))
        #expect(cell.shownWords == 5)
        #expect(cell.elapsedMs == 1400)
    }

    @Test("streamed text is drawn at most 30 times a second; the data is always current")
    func throttle() async throws {
        var env = AppEnvironment.testing()
        env.clock = SystemClock()
        let model = SessionModel(id: "s", client: FakeHost(), env: env)
        model.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 1,
                cells: [
                    Cell(index: 0, version: 1, kind: .tool, title: "bash yes", streaming: true)
                ],
                status: Status(model: "local/m")))
        let cell = try #require(model.transcript.cell(at: 0))
        let first = cell.displayVersion
        let start = Date()
        var seq = 0
        while seq < 150 {
            seq += 1
            model.apply(
                SessionUpdate(
                    id: "s", seq: seq, cells: [.append(index: 0, version: seq + 1, text: "y\n")]))
            #expect(cell.textLen == 2 * seq)
            try await Task.sleep(for: .milliseconds(2))
        }
        let elapsed = Date().timeIntervalSince(start)
        try await Task.sleep(for: .milliseconds(80))
        let draws = cell.displayVersion - first
        print(
            "[transcript] \(seq) deltas in \(String(format: "%.2f", elapsed)) s drawn "
                + "\(draws) times, at most \(String(format: "%.1f", Double(draws - 1) / elapsed)) a second"
        )
        #expect(seq == 150)
        #expect(Double(draws) <= elapsed * 30 + 2, "\(draws) redraws for \(seq) updates")
        #expect(draws >= 2 && draws < seq)
        // The last delta was drawn: nothing waits.
        let settled = cell.displayVersion
        try await Task.sleep(for: .milliseconds(80))
        #expect(cell.displayVersion == settled)
    }

    @Test("file chips open the diff of a changed file, else the file; rewind asks first")
    func actions() async throws {
        let env = AppEnvironment.testing()
        let r = try await Replay("chat_tools_approval", id: tools, env: env)
        r.play()
        let t = r.transcript
        // The requests themselves, without the session that serves them (`WiringTests`).
        t.onRequest = nil
        t.openFile("src/parse.rs")
        #expect(t.takeRequest() == .showDiff(path: "src/parse.rs"))
        #expect(t.request == nil)
        t.fileExists = { _ in true }
        t.openFile("src/lib.rs")
        let opened = try #require(env.urls as? RecordingURLOpener)
        #expect(opened.opened.map(\.path) == ["/Users/demo/code/parsekit/src/lib.rs"])
        t.showInFolder("src/lib.rs")
        #expect(opened.opened.last?.path == "/Users/demo/code/parsekit/src")
        t.mention("src/lib.rs")
        #expect(t.takeRequest() == .mention(path: "src/lib.rs"))
        t.rewind(to: try #require(t.cell(at: 0)))
        #expect(
            t.takeRequest()
                == .rewind(
                    item: 1,
                    firstLine:
                        "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it."))
        t.suggest("Plan a change without touching files", plan: true)
        #expect(
            t.takeRequest() == .compose(text: "Plan a change without touching files", plan: true))

        // Copy reply: the markdown of the turn's replies; without the source, their text.
        r.host.fail("session.cell_text", .badParams, "no source")
        await t.copyReply(endingAt: 9)
        let clipboard = try #require(env.clipboard as? MemoryClipboard)
        let copied = try #require(clipboard.contents)
        #expect(copied.hasPrefix("number rejects a leading zero on purpose"))
        #expect(copied.contains("\n\nWhat changed\n1. number no longer rejects"))
        #expect(copied.contains("\n  • including number_accepts_leading_zeros."))
        t.copy("x")
        #expect(clipboard.contents == "x")
    }

    @Test("10,000 cells: rows are built quickly and in order")
    func manyCells() {
        let model = SessionModel(id: "s", client: FakeHost(), env: .testing())
        let cells = (0..<10_000).map { i in
            i % 3 == 0
                ? Cell(index: i, version: 1, kind: .user, text: "message \(i)")
                : Cell(
                    index: i, version: 1, kind: .tool, title: "read src/f\(i).rs",
                    summary: ToolSummary(ok: true, title: "read src/f\(i).rs", tokens: 10))
        }
        let start = Date()
        model.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 10_000, cells: cells, status: Status(model: "m")))
        let ms = Date().timeIntervalSince(start) * 1000
        print("[transcript] 10,000 cells attached and grouped in \(String(format: "%.1f", ms)) ms")
        let t = model.transcript
        #expect(t.rows.count == 6_667)
        guard case .step(let step) = t.rows[1] else {
            Issue.record("a step")
            return
        }
        #expect(step.cells == [1, 2] && step.title == "Explored 2 files")
        #expect(ms < 2000, "\(ms) ms")
    }

    @Test("a cell the inspector shows: the row that draws it is the target, its step opened")
    func reveal() async {
        let model = SessionModel(id: "s", client: FakeHost(), env: .testing())
        func read(_ i: Int) -> Cell {
            Cell(
                index: i, version: 1, kind: .tool, title: "read src/f\(i).rs",
                summary: ToolSummary(ok: true, title: "read src/f\(i).rs", tokens: 10))
        }
        let cells = [
            Cell(index: 0, version: 1, kind: .user, text: "first"), read(1), read(2),
            Cell(index: 3, version: 1, kind: .user, text: "second"),
        ]
        model.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 4, cells: cells, status: Status(model: "m")))
        let t = model.transcript
        guard case .step(let step) = t.rows[1] else {
            Issue.record("a step")
            return
        }
        #expect(!t.isOpen(step: step) && t.follow.following)
        // A Plan row's "Show in the conversation" goes through the session's wiring.
        model.inspector.showStep(Todo(id: 0, text: "x", status: .pending))
        #expect(t.cellRequest == nil)
        model.inspector.onShowCell?(2)
        await model.settle()
        #expect(t.cellRequest?.index == 2 && t.cellRequest?.row == t.rows[1].id)
        #expect(t.isOpen(step: step) && t.shownTrace(step) == [1, 2])
        #expect(!t.follow.following)
        // A cell with a row of its own is the row; one the transcript lacks moves nothing.
        let serial = t.cellRequest?.serial
        await t.reveal(cell: 3)
        #expect(t.cellRequest?.row == 3 && t.cellRequest?.serial != serial)
        await t.reveal(cell: 99)
        #expect(t.cellRequest?.row == 3)
    }
}
