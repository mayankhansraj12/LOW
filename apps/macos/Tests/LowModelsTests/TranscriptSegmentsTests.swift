import Foundation
import LowClient
import LowProtocol
import Observation
import Testing

@testable import LowModels

/// Seeded, so a failure names its sequence.
struct SplitMix: RandomNumberGenerator {
    var state: UInt64

    init(seed: UInt64) { state = seed }

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}

/// Rows grouped a turn at a time (3.3): they always equal the whole transcript grouped at
/// once, and a change regroups only the turns it touches.
@MainActor
@Suite("Transcript segments: rows regrouped a turn at a time")
struct TranscriptSegmentsTests {
    let id: SessionID = "s1"

    // MARK: The cases of steps.json as a session

    /// A case's cells as wire cells, its sub-agents' nodes with their cells, its requests and
    /// whether it is busy.
    struct Case {
        var name: String
        var cells: [Cell]
        var nodes: [AgentView]
        var pending: [PendingView]
        var busy: Bool
    }

    static func cases() throws -> [Case] {
        let raw = try #require(try TraceStepsTests.fixture()["cases"] as? [[String: Any]])
        return try raw.map { c in
            let cells = try #require(c["cells"] as? [[String: Any]])
            var calls: [String: Int] = [:]
            let wire = cells.enumerated().map { i, v -> Cell in
                let step = TraceStepsTests.cell(v)
                if let call = v["call"] as? String { calls[call] = i }
                return Self.wire(step, index: i)
            }
            let nodes = try TraceStepsTests.agents(c).values.map { node -> AgentView in
                var node = node
                node.cell = calls[node.call]
                return node
            }
            return Case(
                name: c["name"] as? String ?? "?", cells: wire,
                nodes: nodes.sorted { $0.call < $1.call }, pending: TraceStepsTests.pending(c),
                busy: c["busy"] as? Bool ?? false)
        }
    }

    /// A step cell as the wire would carry it.
    static func wire(_ s: StepCell, index: Int, version: Int = 1) -> Cell {
        Cell(
            index: index, version: version, kind: s.kind, title: s.title,
            text: s.kind == .assistant ? "" : s.text,
            blocks: s.kind == .assistant ? [Block(.paragraph, [Span(s.text)])] : [],
            streaming: s.streaming, summary: s.summary, elapsedMs: s.elapsedMs, label: s.label)
    }

    /// The case repeated `times`, each copy's sub-agents under their own calls.
    static func session(_ c: Case, times: Int) -> (cells: [Cell], nodes: [AgentView]) {
        var cells: [Cell] = []
        var nodes: [AgentView] = []
        for k in 0..<times {
            let base = cells.count
            for cell in c.cells {
                var copy = cell
                copy.index = base + cell.index
                cells.append(copy)
            }
            for node in c.nodes {
                var copy = node
                copy.call = "\(node.call)-\(k)"
                copy.cell = node.cell.map { base + $0 }
                nodes.append(copy)
            }
        }
        return (cells, nodes)
    }

    private func check(_ t: TranscriptModel, _ at: @autoclosure () -> String) {
        let whole = t.wholeGrouping
        #expect(t.rows == whole.rows, "\(at()): rows")
        #expect(t.railFromAbove == whole.railFromAbove, "\(at()): rail from above")
        #expect(t.railToBelow == whole.railToBelow, "\(at()): rail to below")
        #expect(t.replyEnds == whole.replyEnds, "\(at()): reply ends")
        #expect(t.latestReplyEnd == whole.latestReplyEnd, "\(at()): latest reply end")
        #expect(t.lastUserIndex == whole.lastUserIndex, "\(at()): last user message")
        for cell in t.cells {
            let linear = t.rows.first { $0.draws(cell.index) }
            #expect(t.row(holding: cell.index) == linear, "\(at()): the row of \(cell.index)")
            let node = t.agentNodes.all.first { $0.cell == cell.index }
            #expect(t.agent(at: cell.index) == node, "\(at()): the node of \(cell.index)")
        }
    }

    @Test("for random changes the rows, rails and reply ends equal a full regroup (steps.json)")
    func property() async throws {
        let cases = try Self.cases()
        #expect(cases.count >= 17)
        let modes = ToolStepsMode.allCases
        for (n, c) in cases.enumerated() {
            for seed in 0..<8 {
                var rng = SplitMix(seed: UInt64(n * 100 + seed))
                let session = Self.session(c, times: 4)
                let all = session.cells
                let host = FakeHost()
                host.on(RPC.SessionCells.self) { q in
                    // Cells appended past the session's own are not the host's to page back.
                    let to = min(q.before, all.count)
                    let from = min(max(0, q.before - q.limit), to)
                    return CellList(cells: Array(all[from..<to]))
                }
                let t = TranscriptModel(session: id, client: host, env: .testing())
                let window = Int.random(in: 1...all.count, using: &rng)
                var busy = c.busy
                var nodes = session.nodes
                t.reset(
                    SessionState(
                        id: id, cwd: "/p", totalCells: all.count, cells: Array(all.suffix(window)),
                        status: Status(busy: busy, model: "m"), pending: c.pending, agents: nodes))
                check(t, "\(c.name) #\(seed) attached")
                var version = 10
                for step in 0..<80 {
                    version += 1
                    let at = "\(c.name) #\(seed) step \(step)"
                    let template = c.cells.randomElement(using: &rng)!
                    let held = t.cells.map(\.index)
                    let any = held.randomElement(using: &rng)
                    var update = SessionUpdate(id: id, seq: version)
                    switch Int.random(in: 0..<14, using: &rng) {
                    case 0, 1:
                        // A new cell at the end, a user message among them.
                        var cell = template
                        cell.index = t.firstIndex + t.cells.count
                        cell.version = version
                        update.cells = [.put(cell)]
                    case 2:
                        guard let any else { continue }
                        var cell = template
                        cell.index = any
                        cell.version = version
                        update.cells = [.put(cell)]
                    case 3:
                        guard let any else { continue }
                        update.cells = [.append(index: any, version: version, text: " More. ")]
                    case 4:
                        guard let any else { continue }
                        update.cells = [
                            .meta(
                                index: any, version: version, streaming: Bool.random(using: &rng),
                                summary: template.summary, elapsedMs: 1_200)
                        ]
                    case 5:
                        guard let any else { continue }
                        update.cells = [
                            .blocks(
                                index: any, version: version, from: 0,
                                blocks: [Block(.paragraph, [Span("Then this.")])], textLen: 10,
                                streaming: Bool.random(using: &rng))
                        ]
                    case 6:
                        let end = t.firstIndex + t.cells.count
                        update.truncate = Int.random(
                            in: max(0, t.firstIndex - 2)...end, using: &rng)
                    case 7:
                        try await t.loadEarlier(limit: Int.random(in: 1...6, using: &rng))
                        check(t, "\(at) page")
                        continue
                    case 8:
                        // A node changes its state, or moves to another task cell.
                        guard var node = nodes.randomElement(using: &rng) else { continue }
                        node.status =
                            [.running, .waiting, .done, .failed, .stopped].randomElement(
                                using: &rng)!
                        if Bool.random(using: &rng) { node.cell = any }
                        nodes.removeAll { $0.call == node.call }
                        nodes.append(node)
                        update.agents = [node]
                    case 9:
                        let call = nodes.randomElement(using: &rng)?.call
                        update.pending =
                            [[], c.pending, [TraceStepsTests.approval], [Self.approval(call)]]
                            .randomElement(using: &rng)!
                    case 10:
                        busy.toggle()
                        update.status = Status(busy: busy, model: "m")
                    case 11:
                        t.toolSteps = modes.randomElement(using: &rng)!
                        check(t, "\(at) mode \(t.toolSteps)")
                        continue
                    case 12:
                        // Left at its end: cut back.
                        t.cut(keeping: Int.random(in: 1...8, using: &rng))
                        check(t, "\(at) cut")
                        continue
                    default:
                        // A full state of what it holds.
                        t.reset(
                            SessionState(
                                id: id, cwd: "/p", totalCells: t.totalCells,
                                cells: t.cells.map(\.cell), status: Status(busy: busy, model: "m"),
                                pending: t.pending, agents: nodes))
                        check(t, "\(at) reset")
                        continue
                    }
                    t.apply(update)
                    check(t, at)
                }
            }
        }
    }

    static func approval(_ call: String?) -> PendingView {
        .approval(
            .init(
                id: 20, title: "bash cargo test", kind: .execute, previewKind: .command,
                agent: call == nil ? nil : "a sub-agent", call: call))
    }

    // MARK: What is regrouped

    /// R5K's shape: 100 turns of seven cells, the last one running.
    private func long(turns: Int = 100, busy: Bool = true) -> TranscriptModel {
        let t = TranscriptModel(session: id, client: FakeHost(), env: .testing())
        t.reset(
            SessionState(
                id: id, cwd: "/p", totalCells: turns * 7, cells: (0..<turns * 7).map(longCell),
                status: Status(busy: busy, model: "m")))
        return t
    }

    @Test("a streamed change regroups its own turn; text that only grows regroups nothing")
    func counter() {
        let t = long()
        let end = 700
        var count = t.segmentsGrouped
        func grouped(_ update: SessionUpdate) -> Int {
            t.apply(update)
            defer { count = t.segmentsGrouped }
            return t.segmentsGrouped - count
        }
        // A progress note and a running tool put at the end, then the note streams.
        let note = Cell(index: end, version: 2, kind: .note, text: "Checking", streaming: true)
        #expect(grouped(SessionUpdate(id: id, seq: 1, cells: [.put(note)])) == 1)
        let tool = Cell(
            index: end + 1, version: 3, kind: .tool, title: "bash cargo test", streaming: true)
        #expect(grouped(SessionUpdate(id: id, seq: 2, cells: [.put(tool)])) == 1)
        #expect(
            grouped(
                SessionUpdate(
                    id: id, seq: 3, cells: [.append(index: end, version: 4, text: " the lexer.")]))
                == 1)
        // Output that only grows changes no row.
        #expect(
            grouped(
                SessionUpdate(
                    id: id, seq: 4, cells: [.append(index: end + 1, version: 5, text: "ok\n")]))
                == 0)
        #expect(
            grouped(
                SessionUpdate(
                    id: id, seq: 5,
                    cells: [
                        .meta(
                            index: end + 1, version: 6, streaming: false,
                            summary: ToolSummary(ok: true, title: "bash cargo test"))
                    ])) == 1)
        // A request that waits regroups only the turns with something running: the last.
        let wait = PendingView.approval(
            .init(id: 1, title: "edit src/lib.rs", kind: .edit, previewKind: .diff))
        #expect(grouped(SessionUpdate(id: id, seq: 6, pending: [wait])) == 1)
        // The turn ends.
        #expect(
            grouped(SessionUpdate(id: id, seq: 7, status: Status(busy: false, model: "m"))) == 1)
        // A patch to an old turn regroups that turn.
        #expect(
            grouped(
                SessionUpdate(
                    id: id, seq: 8, cells: [.meta(index: 352, version: 9, streaming: false)]))
                == 1)
        // A new message: the turn before it is no longer the last, and the new one.
        let user = Cell(index: end + 2, version: 10, kind: .user, text: "next")
        #expect(grouped(SessionUpdate(id: id, seq: 9, cells: [.put(user)])) == 2)
        #expect(t.lastUserIndex == end + 2)
        #expect(t.rows == t.wholeGrouping.rows)
        // "Tool steps" regroups every turn.
        t.toolSteps = .separate
        #expect(t.segmentsGrouped - count == 101)
        #expect(t.rows == t.wholeGrouping.rows)
    }

    @Test("a page groups its own turns and the one it joins, and keeps the others")
    func pageCounter() async throws {
        let host = PagingHost(total: 1_000)
        let t = TranscriptModel(session: host.id, client: host.fake, env: .testing())
        t.reset(host.state())
        #expect(t.firstIndex == 800)
        let before = t.segmentsGrouped
        // Cells 800 to 804 end the turn that began at 798. The page of 600 to 799 brings
        // two cells before its first message, 28 whole turns, and that turn's start.
        try await t.loadEarlier()
        #expect(t.segmentsGrouped - before == 30)
        #expect(t.rows == t.wholeGrouping.rows)
    }

    @Test("an update that changes no row leaves `rows` alone")
    func rowsUntouched() {
        let t = long()
        final class Touched: @unchecked Sendable {
            var yes = false
        }
        let touched = Touched()
        withObservationTracking {
            _ = t.rows
            _ = t.railFromAbove
            _ = t.replyEnds
        } onChange: {
            touched.yes = true
        }
        // A meta that changes nothing a row shows, and text that grows.
        t.apply(
            SessionUpdate(
                id: id, seq: 1,
                cells: [
                    .meta(index: 352, version: 2, streaming: false),
                    .append(index: 351, version: 3, text: "more"),
                ]))
        #expect(!touched.yes)
    }

    @Test("the row of a cell is found by its turn; a sub-agent by its cell")
    func lookups() {
        let t = long(turns: 1_430)
        #expect(t.cells.count == 10_010)
        guard case .step(let step)? = t.row(holding: 7_004) else {
            Issue.record("a step")
            return
        }
        #expect(step.cells == [7_001, 7_003, 7_004, 7_005] && step.narration == .text(7_002))
        // The narration has its own row, above its step.
        #expect(t.row(holding: 7_002) == .cell(7_002))
        #expect(t.row(holding: 7_000) == .cell(7_000))
        #expect(t.row(holding: 10_010) == nil && t.row(holding: -1) == nil)
        let node = AgentView(
            call: "toolu_9", cell: 7_003, turn: 1_000, title: "x", status: .running)
        let other = AgentView(call: "toolu_10", cell: 7_003, turn: 1_000, title: "y", status: .done)
        t.apply(SessionUpdate(id: id, seq: 1, agents: [node, other]))
        #expect(t.agent(at: 7_003) == node)
        #expect(t.agent(at: 7_004) == nil)
    }
}

@MainActor
@Suite("Transcript segments at R5K's size")
struct TranscriptSegmentsSizeTests {
    @Test("5,005 cells: a streamed update regroups one turn; a page of 200 its own (times printed)")
    func r5k() async throws {
        let host = PagingHost(total: 5_205)
        let t = TranscriptModel(session: host.id, client: host.fake, env: .testing())
        var state = host.state(window: 5_005)
        state.status = Status(busy: true, model: "m")
        t.reset(state)
        #expect(t.cells.count == 5_005)
        let end = 5_205
        let tool = Cell(
            index: end, version: 2, kind: .tool, title: "bash cargo test", streaming: true)
        t.apply(SessionUpdate(id: host.id, seq: 1, cells: [.put(tool)]))
        let before = t.segmentsGrouped
        let start = Date()
        for n in 0..<100 {
            t.apply(
                SessionUpdate(
                    id: host.id, seq: 2 + n,
                    cells: [
                        .meta(
                            index: end, version: 3 + n, streaming: true,
                            elapsedMs: n * 10)
                    ]))
        }
        let streamed = Date().timeIntervalSince(start) * 1000 / 100
        #expect(t.segmentsGrouped - before == 100)

        t.commitsThroughView = true
        t.rowAppeared(200)
        await t.settle()
        #expect(t.staged == 1)
        let grouped = t.segmentsGrouped
        let paged = Date()
        #expect(t.commitStaged() == 200)
        let page = Date().timeIntervalSince(paged) * 1000
        // The page (cells 0 to 199) holds 28 whole turns and the start of the turn it joins.
        #expect(t.segmentsGrouped - grouped == 29)
        #expect(t.rows == t.wholeGrouping.rows)
        print(
            "[transcript] R5K: a streamed update \(String(format: "%.3f", streamed)) ms, "
                + "a page of 200 put in \(String(format: "%.2f", page)) ms")
    }
}
