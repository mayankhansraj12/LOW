import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("Transcript and session bookkeeping")
struct TranscriptTests {
    let id: SessionID = "s1"

    private func state(cells: [Cell], total: Int? = nil, seq: Int = 0) -> SessionState {
        SessionState(
            id: id, seq: seq, cwd: "/p", totalCells: total ?? cells.count, cells: cells,
            status: Status(model: "local/m"))
    }

    private func attached(_ cells: [Cell], host: FakeHost = FakeHost(), total: Int? = nil)
        -> SessionModel
    {
        let model = SessionModel(id: id, client: host, env: .testing())
        model.reset(state(cells: cells, total: total))
        return model
    }

    @Test("a tool cell's line count comes with put, grows with its output, and meta replaces it")
    func toolLines() async throws {
        // The `problems` fixture: a tool cell put with 180 lines, then its meta with 212.
        let updates = try Fixture.named("problems").lines
            .filter { $0.method == "session.update" }
            .compactMap { try $0.message["params"]?.decode(SessionUpdate.self) }
            .filter { !$0.cells.isEmpty }
        #expect(updates.count == 2)
        guard case .put(let put)? = updates.first?.cells.first else {
            Issue.record("no put")
            return
        }
        #expect(put.lines == 180)
        let model = attached([])
        model.transcript.reset(state(cells: [put], seq: 0))
        let cell = try #require(model.transcript.cells.first)
        #expect(cell.lines == 180)
        cell.append("one\ntwo\n", version: 31)
        #expect(cell.lines == 182)
        for patch in updates[1].cells {
            if case .meta(_, _, let streaming, let summary, let elapsed, let lines) = patch {
                cell.meta(
                    streaming: streaming, summary: summary, elapsedMs: elapsed, lines: lines,
                    version: 32)
            }
        }
        #expect(cell.lines == 212)
        // A meta without `lines` keeps it.
        cell.meta(streaming: false, summary: nil, elapsedMs: nil, version: 33)
        #expect(cell.lines == 212)
        #expect(cell.cell.lines == 212)
    }

    @Test("paging and a rewind keep indices right")
    func pagingAndTruncate() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("paging"), on: host)
        let sid: SessionID = "20261126-1702-p8w2mz"
        let model = SessionModel(id: sid, client: host, env: .testing())
        try await model.attach(window: 3)
        #expect(model.transcript.cells.map(\.index) == [7, 8, 9])
        #expect(model.transcript.hasEarlier)
        let bench = try #require(model.transcript.cell(at: 8))
        #expect(bench.isCut)
        #expect(bench.text.utf8.count == toolTextTail)
        // Replayed from the session log, with the summary it had live.
        #expect(bench.summary?.ok == true)
        #expect(bench.summary?.detail == "exit 0 · 106 lines")
        try await model.transcript.loadEarlier(limit: 3)
        try await model.transcript.loadEarlier(limit: 3)
        #expect(model.transcript.cells.map(\.index) == Array(1...9))
        #expect(model.transcript.hasEarlier)
        // The last page is short: the start was reached.
        try await model.transcript.loadEarlier(limit: 3)
        #expect(model.transcript.cells.map(\.index) == Array(0...9))
        #expect(!model.transcript.hasEarlier)
        guard
            case .row(let header, let columns) = try #require(model.transcript.cell(at: 9)).blocks[
                1
            ].kind
        else {
            Issue.record("expected a table row")
            return
        }
        #expect(header)
        #expect(columns.count == 2)

        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        try await host.op(sid, .rewind(to: 5, conversation: true, files: true))
        await host.settle()
        #expect(model.transcript.cells.map(\.index) == [0, 1, 2, 3])
        #expect(model.transcript.cells.last?.kind == .divider)
        #expect(model.transcript.totalCells == 4)
        #expect(model.inspector.changes.isEmpty)
    }

    @Test("tool output keeps only its last 4096 bytes, cut at a character boundary")
    func toolTail() {
        let model = attached([
            Cell(index: 0, version: 1, kind: .tool, title: "bash", streaming: true)
        ])
        let chunk = String(repeating: "é", count: 3000)  // 6000 bytes
        model.apply(
            SessionUpdate(id: id, seq: 1, cells: [.append(index: 0, version: 2, text: chunk)]))
        let cell = try! #require(model.transcript.cell(at: 0))
        #expect(cell.text.utf8.count <= toolTextTail)
        #expect(cell.text.utf8.count >= toolTextTail - 1)
        #expect(cell.text.allSatisfy { $0 == "é" })
        #expect(cell.textLen == 6000)
        #expect(CellModel.tail("abc", maxBytes: 2) == "bc")
    }

    @Test("stale updates are dropped; a gap attaches again")
    func seqGaps() async throws {
        let host = FakeHost()
        let fresh = state(cells: [Cell(index: 0, version: 1, kind: .user, text: "hi")], seq: 9)
        host.reply(RPC.SessionAttach.self, with: fresh)
        let model = attached([Cell(index: 0, version: 1, kind: .user, text: "hi")], host: host)
        let put = { (i: Int, seq: Int) in
            SessionUpdate(
                id: self.id, seq: seq,
                cells: [
                    .put(
                        Cell(index: i, version: 10 + i, kind: .notice, level: .info, text: "n\(i)"))
                ])
        }
        model.apply(put(1, 1))
        model.apply(put(9, 1))  // stale: same seq again
        #expect(model.transcript.cells.count == 2)
        model.apply(put(2, 5))  // gap: 2...4 are missing
        #expect(model.attachState == .attaching)
        for _ in 0..<100 where model.attachState != .attached {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(model.attachState == .attached)
        #expect(model.seq == 9)
        #expect(model.transcript.cells.count == 1)
        #expect(host.params(of: "session.attach").count == 1)
    }

    @Test("updates that arrive during an attach are applied after it")
    func earlyUpdates() async throws {
        let host = FakeHost()
        let model = SessionModel(id: id, client: host, env: .testing())
        host.on(RPC.SessionAttach.self) { _ in
            await MainActor.run {
                model.apply(
                    SessionUpdate(
                        id: self.id, seq: 1,
                        cells: [.put(Cell(index: 1, version: 2, kind: .user, text: "second"))]))
            }
            return SessionState(
                id: self.id, seq: 0, cwd: "/p", totalCells: 1,
                cells: [Cell(index: 0, version: 1, kind: .user, text: "first")],
                status: Status(model: "local/m"))
        }
        try await model.attach()
        #expect(model.transcript.cells.map(\.text) == ["first", "second"])
        #expect(model.seq == 1)
    }

    @Test("blocks patches replace the tail only")
    func blocksTail() {
        let p = Block(.paragraph, [Span("one")])
        let model = attached([
            Cell(index: 0, version: 1, kind: .assistant, blocks: [p], streaming: true)
        ])
        let code = Block(.code(lang: "rust"), [Span("fn main() {}")])
        model.apply(
            SessionUpdate(
                id: id, seq: 1,
                cells: [
                    .blocks(
                        index: 0, version: 2, from: 1, blocks: [code], textLen: 30, streaming: true)
                ]))
        model.apply(
            SessionUpdate(
                id: id, seq: 2,
                cells: [.meta(index: 0, version: 3, streaming: false, summary: nil)]))
        let cell = model.transcript.cells[0]
        #expect(cell.blocks == [p, code])
        #expect(!cell.streaming)
        #expect(cell.version == 3)
    }

    @Test("a terminal frame builds the grid")
    func terminalFrames() throws {
        let fixture = try Fixture.named("term_basic")
        let model = attached([])
        let opened = try fixture.lines.first { $0.isReply && $0.id == 2 }!.decode(ReplyFrame.self)
            .result
        model.apply(opened)
        for case .term(let frame) in try fixture.events() { model.apply(frame) }
        #expect(model.terminal.cols == 100)
        #expect(model.terminal.rows == 30)
        #expect(model.terminal.cursor == TermCursor(x: 8, y: 27))
        let lines = model.terminal.text.split(separator: "\n", omittingEmptySubsequences: false)
        #expect(lines.count == 30)
        #expect(lines[27].hasPrefix("│ > héll"))
    }
}

private struct ReplyFrame: Decodable {
    let result: TermFrame
}
