import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Up and Down between the transcript's blocks with the transcript focused (ui-spec 6.1.3),
/// Enter on one, and Mod+C on a focused code block (5.22).
@MainActor
@Suite("Moving between the transcript's blocks")
struct TranscriptFocusTests {
    /// A question, a reply with two code blocks, and a tool.
    private func transcript(_ env: AppEnvironment = .testing()) -> TranscriptModel {
        let session = SessionModel(id: "s1", client: FakeHost(), env: env)
        let reply = [
            Block(.paragraph, [Span("Two ways:")]),
            Block(.code(lang: "swift"), [Span("let n = Int(\"42\")")]),
            Block(.code(lang: "rust"), [Span("let n: i32 = \"42\".parse()?;")]),
        ]
        session.reset(
            SessionState(
                id: "s1", cwd: "/", totalCells: 3,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "parse a number", item: 1),
                    Cell(index: 1, version: 1, kind: .assistant, blocks: reply, item: 2),
                    Cell(
                        index: 2, version: 1, kind: .tool, title: "bash cargo test",
                        text: "ok", item: 3),
                ],
                status: Status(model: "mock/m")))
        return session.transcript
    }

    @Test("the stops are the rows and a reply's code blocks, in reading order")
    func stops() {
        let model = transcript()
        let rows = model.rows.map(\.id)
        #expect(
            model.focusStops == [
                TranscriptFocus(row: rows[0]), TranscriptFocus(row: rows[1]),
                TranscriptFocus(row: rows[1], code: 1), TranscriptFocus(row: rows[1], code: 2),
                TranscriptFocus(row: rows[2]),
            ])
    }

    @Test("the first arrow starts at the end while following; then Up and Down stop at the ends")
    func arrows() {
        let model = transcript()
        #expect(model.focus == nil)
        model.moveFocus(down: false)
        #expect(model.focus == model.focusStops.last)
        model.moveFocus(down: true)
        #expect(model.focus == model.focusStops.last)
        for _ in 0..<9 { model.moveFocus(down: false) }
        #expect(model.focus == model.focusStops.first)
        model.clearFocus()
        #expect(model.focus == nil)
    }

    @Test("Mod+C copies a focused code block whole; Enter opens a tool and copies code")
    func copyAndOpen() throws {
        let env = AppEnvironment.testing()
        let model = transcript(env)
        // With steps, Enter on the last row folds the step the tool is in.
        model.moveFocus(down: false)
        guard case .step(let step) = model.rows.last else {
            Issue.record("a step")
            return
        }
        let wasOpen = model.isOpen(step: step)
        #expect(model.activateFocus())
        #expect(model.isOpen(step: step) == !wasOpen)
        model.clearFocus()
        model.toolSteps = .separate
        model.moveFocus(down: false)
        #expect(model.focusedCopy == nil)
        let tool = try #require(model.cell(at: 2))
        let open = model.isOpen(tool)
        #expect(model.activateFocus())
        #expect(model.isOpen(tool) == !open)

        model.moveFocus(down: false)
        #expect(model.focusedCopy == "let n: i32 = \"42\".parse()?;")
        model.moveFocus(down: false)
        #expect(model.focusedCopy == "let n = Int(\"42\")")
        #expect(model.activateFocus())
        let clipboard = try #require(env.clipboard as? MemoryClipboard)
        #expect(clipboard.contents == "let n = Int(\"42\")")

        // A message has no action of its own.
        model.moveFocus(down: false)
        #expect(model.focusedCopy == nil)
        #expect(!model.activateFocus())
    }
}
