import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// Going back to a session kept in memory: `session.attach` hands the transcript the full
/// state again, and what did not change keeps its model (and so what was drawn of it and
/// what the user opened).
@Suite("Transcript attaching again")
@MainActor
struct TranscriptAttachTests {
    private func state(_ cells: [Cell]) -> SessionState {
        SessionState(
            id: "s", cwd: "/p", totalCells: cells.count, cells: cells,
            status: Status(model: "local/m"))
    }

    private func cells(_ version: Int = 1) -> [Cell] {
        [
            Cell(index: 0, version: 1, kind: .user, text: "Read the parser", item: ItemID(1)),
            Cell(
                index: 1, version: version, kind: .assistant,
                blocks: [Block(.paragraph, [Span("It reads numbers.")])]),
            Cell(index: 2, version: 1, kind: .tool, title: "read src/lib.rs", text: "fn main"),
        ]
    }

    @Test("an unchanged cell keeps its model, with what the user opened")
    func keeps() async throws {
        let model = SessionModel(id: "s", client: FakeHost(), env: .testing())
        model.reset(state(cells()))
        let before = model.transcript.cells
        before[2].isOpen = true
        let drawn = before[1].displayVersion

        await model.detach()
        model.reset(state(cells()))

        let after = model.transcript.cells
        #expect(after.count == 3)
        #expect(zip(before, after).allSatisfy { $0 === $1 })
        #expect(after[2].isOpen == true)
        #expect(after[1].displayVersion == drawn)
    }

    @Test("a changed cell takes the new content in place and is drawn again")
    func changes() throws {
        let model = SessionModel(id: "s", client: FakeHost(), env: .testing())
        model.reset(state(cells()))
        let reply = try #require(model.transcript.cell(at: 1))
        let drawn = reply.displayVersion

        var newer = cells(2)
        newer[1].blocks = [Block(.paragraph, [Span("It reads numbers and signs.")])]
        newer.append(Cell(index: 3, version: 1, kind: .user, text: "Thanks", item: ItemID(2)))
        model.reset(state(newer))

        #expect(model.transcript.cell(at: 1) === reply)
        #expect(reply.version == 2)
        #expect(MarkdownText.plain(reply.blocks) == "It reads numbers and signs.")
        #expect(reply.displayVersion == drawn + 1)
        #expect(model.transcript.cells.count == 4)

        // Fewer cells (a rewind elsewhere): those past the end go.
        model.reset(state(Array(cells().prefix(2))))
        #expect(model.transcript.cells.count == 2)
        #expect(model.transcript.cell(at: 1) === reply)
    }

    @Test("only arriving content counts as an arrival, not a full state")
    func arrivals() {
        let model = SessionModel(id: "s", client: FakeHost(), env: .testing())
        model.reset(state(cells()))
        let t = model.transcript
        #expect(t.arrivals == 0)
        model.reset(state(cells()))
        #expect(t.arrivals == 0)
        model.apply(
            SessionUpdate(
                id: "s", seq: 1,
                cells: [.put(Cell(index: 3, version: 1, kind: .assistant, text: "More"))]))
        #expect(t.arrivals == 1)
    }

    @Test("only reasoning counts its words")
    func words() {
        let model = SessionModel(id: "s", client: FakeHost(), env: .testing())
        model.reset(
            state(
                cells() + [
                    Cell(index: 3, version: 1, kind: .thinking, text: "one two three")
                ]))
        #expect(model.transcript.cell(at: 1)?.wordCount == 0)
        #expect(model.transcript.cell(at: 3)?.wordCount == 3)
    }
}
