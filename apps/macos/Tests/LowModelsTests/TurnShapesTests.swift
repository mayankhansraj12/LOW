import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Turns the engine makes now: two answers in one turn (an open-todo reminder or the step
/// limit's report sends the model on, the reminder itself never shown), calls skipped at
/// the step limit, and `read` of an image.
@MainActor
@Suite("Turns with two answers, skipped calls and image reads")
struct TurnShapesTests {
    typealias Kit = DockTestKit

    private func transcript(_ cells: [Cell], busy: Bool = false) -> TranscriptModel {
        let model = SessionModel(id: Kit.id, client: FakeHost(), env: .testing())
        model.reset(Kit.state(Status(busy: busy, model: "m"), cells: cells))
        return model.transcript
    }

    @Test("a turn with two answers ends at the second, and both are rows")
    func twoAnswers() throws {
        // The first answer, then (the reminder is no cell) the model goes on: a call and a
        // second answer; then the step limit's notice.
        let cells = [
            Cell(index: 0, version: 1, kind: .user, text: "Do the list"),
            Cell(index: 1, version: 1, kind: .assistant, textLen: 10),
            Cell(
                index: 2, version: 1, kind: .tool, title: "bash make",
                summary: ToolSummary(ok: true, title: "bash make")),
            Cell(index: 3, version: 1, kind: .assistant, textLen: 10),
            Cell(
                index: 4, version: 1, kind: .notice, level: .warn, text: "stopped after 200 steps"),
        ]
        for mode in [ToolStepsMode.grouped, .separate] {
            let t = transcript(cells)
            t.toolSteps = mode
            #expect(t.replyEnds == [3], "\(mode)")
            #expect(t.latestReplyEnd == 3, "\(mode)")
            #expect(t.lastUserIndex == 0, "\(mode): one user message")
            #expect(t.rows.last?.firstIndex == 4, "\(mode): the notice is the last row")
        }
        // While it runs no reply has ended.
        let running = transcript(cells, busy: true)
        #expect(running.replyEnds.isEmpty && running.latestReplyEnd == nil)
        // Two answers next to each other: both rows, the second ends the turn.
        let adjacent = transcript([
            Cell(index: 0, version: 1, kind: .user, text: "Go"),
            Cell(index: 1, version: 1, kind: .assistant, textLen: 3),
            Cell(index: 2, version: 1, kind: .assistant, textLen: 3),
        ])
        #expect(adjacent.rows.map(\.firstIndex) == [0, 1, 2])
        #expect(adjacent.replyEnds == [2])
    }

    @Test("a call skipped at the step limit is a failed row with its result, never running")
    func skipped() throws {
        let skipped = Cell(
            index: 1, version: 1, kind: .tool, title: "bash make test",
            text: "Not run: the step limit for this message was reached.",
            summary: ToolSummary(ok: false, title: "bash make test"))
        let t = transcript([Cell(index: 0, version: 1, kind: .user, text: "Go"), skipped])
        let cell = try #require(t.cell(at: 1))
        #expect(t.toolState(cell) == .failed)
        #expect(cell.startedAt == nil, "no started event")
    }

    @Test("a read of an image says so in its details")
    func imageRead() throws {
        for detail in ["image", "image, not shown"] {
            let read = Cell(
                index: 1, version: 1, kind: .tool, title: "read shot.png",
                text: "shot.png: PNG, 1200×800",
                summary: ToolSummary(
                    ok: true, title: "read shot.png", detail: detail, tokens: 1100))
            let t = transcript([Cell(index: 0, version: 1, kind: .user, text: "Look"), read])
            let cell = try #require(t.cell(at: 1))
            let step = try #require(cell.step)
            #expect(
                ToolDetails.text(step, state: .done, elapsedSecs: 0, output: cell.text)
                    == "\(detail) · 1.1K tok")
        }
    }
}
