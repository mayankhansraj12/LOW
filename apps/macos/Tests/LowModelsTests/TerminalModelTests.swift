import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The terminal view's model against `FakeHost` and the `term_basic` fixture (ui-spec 6.2,
/// 12.4 check M10): the grid's size, frames, the order of what goes to the host, resizes,
/// closing, and the inspector staying live while the terminal view is on.
@MainActor
@Suite("Terminal model")
struct TerminalModelTests {
    let sid: SessionID = "20261127-0915-k3f9aq"

    private func fixtureModel(ticker: any Ticker = SystemTicker()) throws -> (
        FakeHost, SessionModel
    ) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("term_basic"), on: host)
        let model = SessionModel(id: sid, client: host, env: .testing(ticker: ticker))
        host.start { events in
            for case .term(let frame) in events { model.apply(frame) }
        }
        return (host, model)
    }

    private func sizes(_ host: FakeHost, _ method: String) throws -> [TermGridSize] {
        try host.params(of: method).map {
            let size = try $0.decode(TermSize.self)
            return TermGridSize(cols: size.cols, rows: size.rows)
        }
    }

    // MARK: The grid's size (6.2)

    @Test("the grid is floor((width − 16) / cell width) by floor((height − 16) / cell height)")
    func gridSize() {
        let rows: [(width: Double, height: Double, cw: Double, ch: Double, cols: Int, rows: Int)] =
            [
                // The mockup: 100 x 54 cells of 8 x 16 in an 816 x 880 area.
                (816, 880, 8, 16, 100, 54),
                (816 - 0.5, 880 - 0.5, 8, 16, 99, 53),
                (656, 400, 8, 16, 80, 24),
                // SF Mono 13: a cell 7.83 wide.
                (800, 600, 7.83, 16, 100, 36),
                (800, 600, 7.83 * 2, 32, 50, 18),
                // Too small for 20 x 5, or for anything.
                (176, 96, 8, 16, 20, 5),
                (175, 96, 8, 16, 19, 5),
                (176, 95, 8, 16, 20, 4),
                (10, 10, 8, 16, 0, 0),
                (0, 0, 8, 16, 0, 0),
                (800, 600, 0, 16, 0, 0),
                // The protocol's limits: 1000 x 500.
                (20_000, 20_000, 8, 16, 1000, 500),
            ]
        for row in rows {
            let fit = TermGeometry.fit(
                width: row.width, height: row.height, cellWidth: row.cw, cellHeight: row.ch)
            #expect(
                fit == TermGridSize(cols: row.cols, rows: row.rows),
                "\(row.width) x \(row.height), cell \(row.cw) x \(row.ch)")
        }
        #expect(TermGridSize(cols: 20, rows: 5).fits)
        #expect(!TermGridSize(cols: 19, rows: 5).fits)
        #expect(!TermGridSize(cols: 20, rows: 4).fits)
    }

    @Test("the wheel scrolls three lines a notch; a trackpad's points become lines")
    func wheel() {
        #expect(TermGeometry.wheelLines(delta: 1, precise: false, cellHeight: 16) == 3)
        #expect(TermGeometry.wheelLines(delta: -2, precise: false, cellHeight: 16) == -6)
        #expect(TermGeometry.wheelLines(delta: 32, precise: true, cellHeight: 16) == 2)
        #expect(TermGeometry.wheelLines(delta: -8, precise: true, cellHeight: 16) == -0.5)
    }

    // MARK: Frames

    @Test("the fixture's frames build the grid: full frames clear it, row patches replace rows")
    func frames() async throws {
        let (host, model) = try fixtureModel()
        let term = model.terminal
        term.fit(TermGridSize(cols: 80, rows: 24))
        await term.idle()
        #expect(term.isOpen)
        #expect(try sizes(host, "term.open") == [TermGridSize(cols: 80, rows: 24)])
        #expect(term.cols == 80 && term.rows == 24)
        #expect(term.cursor == TermCursor(x: 1, y: 21))
        let lines = term.text.components(separatedBy: "\n")
        #expect(lines.count == 24)
        // 80 x 24: the header's medium mark, two rows, "low" and the model beside it.
        #expect(lines[0].hasPrefix(" ⠺⠿⠿⠿⠿⠗     low  local/granite-4.2-3b"))
        #expect(lines[1].hasPrefix(" ⢾⣿⣿⣿⣿⣿⣿⣏⡱  ~/code/parsekit"))
        #expect(lines[3].hasPrefix("› What does this project do?"))

        // Text from an input method; 漢 and 字 take two columns each.
        term.input(.text("漢字"))
        await term.idle()
        await host.settle()
        let row = TermRow.text(term.lines[21], cols: 80)
        #expect(row.hasPrefix("│漢字 "))
        #expect(row.hasSuffix("│"))
        #expect(TermRow.cells(term.lines[21], cols: 80).count == 80)
        #expect(term.cursor == TermCursor(x: 5, y: 21))
        #expect(term.seq == 2)

        // F1 opens the help over rows 3 to ...; Esc puts them back, and blank rows go.
        term.input(.key(TermKey(.f, n: 1)))
        await term.idle()
        await host.settle()
        #expect(TermRow.text(term.lines[3], cols: 80).contains("Help"))
        term.input(.key(TermKey(.esc)))
        await term.idle()
        await host.settle()
        #expect(TermRow.text(term.lines[3], cols: 80).hasPrefix("› What does this project do?"))
        #expect(term.lines[4] == nil)
    }

    @Test("a stale frame is dropped; a full frame replaces everything")
    func staleAndFull() {
        let term = TerminalModel(session: sid, client: FakeHost(), env: .testing())
        let a = TermLine(y: 0, runs: [TermRun(x: 0, "a")])
        let b = TermLine(y: 1, runs: [TermRun(x: 0, "b")])
        term.apply(TermFrame(id: sid, seq: 1, cols: 10, rows: 3, full: true, lines: [a, b]))
        term.apply(
            TermFrame(
                id: sid, seq: 1, cols: 10, rows: 3, full: false,
                lines: [TermLine(y: 0, runs: [TermRun(x: 0, "stale")])]))
        #expect(term.text == "a         \nb         \n          ")
        term.apply(
            TermFrame(
                id: sid, seq: 2, cols: 10, rows: 3, full: false, lines: [TermLine(y: 1, runs: [])]))
        #expect(term.lines[1] == nil)
        term.apply(TermFrame(id: sid, seq: 3, cols: 4, rows: 1, full: true, lines: []))
        #expect(term.text == "    ")
        #expect(term.cursor == nil)
    }

    // MARK: Rows

    @Test("runs are laid out on columns: ASCII together, other graphemes one by one, wide ones two")
    func rowLayout() {
        let line = TermLine(
            y: 0,
            runs: [
                TermRun(x: 0, "│", fg: "#8f9dff"), TermRun(x: 2, "> hé"), TermRun(x: 6, "漢"),
                TermRun(x: 8, "字"), TermRun(x: 11, "──"), TermRun(x: 14, "end", a: .crossedOut),
            ])
        let spans = TermRow.spans(line, cols: 16)
        #expect(spans.map(\.x) == [0, 2, 6, 8, 11, 14])
        #expect(spans.map(\.width) == [1, 4, 2, 2, 2, 2])
        #expect(
            spans[1].pieces == [
                TermPiece(x: 2, width: 3, text: "> h", ascii: true),
                TermPiece(x: 5, width: 1, text: "é", ascii: false),
            ])
        #expect(spans[2].pieces == [TermPiece(x: 6, width: 2, text: "漢", ascii: false)])
        #expect(spans[4].pieces.map(\.x) == [11, 12])
        // Cut at the last column.
        #expect(spans[5].pieces == [TermPiece(x: 14, width: 2, text: "en", ascii: true)])
        #expect(spans[5].a == .crossedOut)
        #expect(TermRow.text(line, cols: 16) == "│ > hé漢字 ── en")
        // A wide grapheme with one column of room takes one.
        let tight = TermLine(y: 0, runs: [TermRun(x: 0, "漢"), TermRun(x: 1, "x")])
        #expect(TermRow.spans(tight, cols: 4).map(\.width) == [1, 1])
        // The cursor's cell.
        #expect(TermRow.piece(at: 4, in: line, cols: 16)?.0.text == "h")
        #expect(TermRow.piece(at: 7, in: line, cols: 16)?.0.text == "漢")
        #expect(TermRow.piece(at: 10, in: line, cols: 16) == nil)
    }

    // MARK: What goes to the host

    @Test("keys, text, pastes and the wheel go out in order, as `term.input`")
    func inputOrder() async throws {
        let host = FakeHost()
        host.reply(RPC.TermInput.self, with: TermInputResult())
        let term = TerminalModel(session: sid, client: host, env: .testing())
        term.input(.key(.char("h")))
        term.input(.text("é"))
        term.paste("llo")
        term.scroll(lines: 1.5)
        term.scroll(lines: 1.5)
        term.scroll(lines: -0.5)
        term.input(.key(TermKey(.enter, mods: [.alt])))
        await term.idle()
        let sent = try host.params(of: "term.input").map {
            try $0.decode(TermInputParams.self).input
        }
        #expect(
            sent == [
                .key(.char("h")), .text("é"), .paste("llo"), .scroll(1), .scroll(2),
                .key(TermKey(.enter, mods: [.alt])),
            ])
    }

    @Test("a page the terminal program asks for comes back from `term.input`, for the app")
    func links() async throws {
        let host = FakeHost()
        host.reply(RPC.TermInput.self, with: TermInputResult(action: .settings, arg: "providers"))
        let term = TerminalModel(session: sid, client: host, env: .testing())
        var asked: [SendResult] = []
        term.onLink = { asked.append($0) }
        term.input(.key(TermKey(.enter)))
        await term.idle()
        #expect(asked == [SendResult(action: .settings, arg: "providers")])
        // `{}`: nothing to open.
        host.reply(RPC.TermInput.self, with: TermInputResult())
        term.input(.key(.char("x")))
        await term.idle()
        #expect(asked.count == 1)
        // As the host writes them.
        let models = try Wire.decoder().decode(
            TermInputResult.self, from: Data(#"{"action":"models"}"#.utf8))
        #expect(models.link == SendResult(action: .models))
        let empty = try Wire.decoder().decode(TermInputResult.self, from: Data("{}".utf8))
        #expect(empty.link == nil)
    }

    @Test("the first size opens; later sizes resize at most ten times a second; leaving closes")
    func openResizeClose() async throws {
        // The resize pace runs on a clock of the test's own, so a busy machine changes
        // nothing.
        let ticker = ManualTicker()
        let (host, model) = try fixtureModel(ticker: ticker)
        let term = model.terminal
        // Too small: nothing is opened.
        term.fit(TermGridSize(cols: 19, rows: 24))
        await term.idle()
        #expect(host.params(of: "term.open").isEmpty)

        term.fit(TermGridSize(cols: 80, rows: 24))
        // A drag: many sizes at once become one resize, to the last.
        for cols in 81...100 { term.fit(TermGridSize(cols: cols, rows: 30)) }
        await term.idle()
        #expect(term.resizePending)
        #expect(try sizes(host, "term.resize").isEmpty)
        ticker.advance(by: TerminalModel.resizeInterval / 2)
        await Task.yield()
        #expect(term.resizePending)
        #expect(try sizes(host, "term.resize").isEmpty)
        ticker.advance(by: TerminalModel.resizeInterval / 2)
        await term.resizeSent()
        await host.settle()
        #expect(!term.resizePending)
        #expect(try sizes(host, "term.resize") == [TermGridSize(cols: 100, rows: 30)])
        #expect(term.cols == 100 && term.rows == 30)
        // The same size again sends nothing.
        term.fit(TermGridSize(cols: 100, rows: 30))
        #expect(!term.resizePending)
        ticker.advance(by: TerminalModel.resizeInterval * 2)
        await term.resizeSent()
        #expect(try sizes(host, "term.resize").count == 1)
        // A size a full interval after the last resize goes at once.
        term.fit(TermGridSize(cols: 90, rows: 30))
        #expect(!term.resizePending)
        await term.idle()
        await host.settle()
        #expect(try sizes(host, "term.resize").last == TermGridSize(cols: 90, rows: 30))

        term.leave()
        await term.idle()
        #expect(!term.isOpen)
        #expect(host.params(of: "term.close").count == 1)
        // Back again: open at the size there is room for.
        host.clearCalls()
        term.fit(TermGridSize(cols: 80, rows: 24))
        await term.idle()
        #expect(try sizes(host, "term.open") == [TermGridSize(cols: 80, rows: 24)])
        #expect(term.isOpen)
    }

    @Test("an open offers the launch unless motion is reduced; a click soon after ends it")
    func introOffer() async throws {
        let ticker = ManualTicker()
        let host = FakeHost()
        host.reply(
            RPC.TermOpen.self,
            with: TermFrame(id: sid, seq: 1, cols: 80, rows: 24, full: true, lines: []))
        host.reply(RPC.TermInput.self, with: TermInputResult())
        host.reply(RPC.TermClose.self, with: Empty())
        let term = TerminalModel(session: sid, client: host, env: .testing(ticker: ticker))
        let offered = {
            try host.params(of: "term.open").map { try $0.decode(TermSize.self).intro }
        }
        // Not allowed (the self-test, the demo, the tests): never offered.
        term.fit(TermGridSize(cols: 80, rows: 24))
        await term.idle()
        term.click(TermCursor(x: 3, y: 4))
        await term.idle()
        #expect(try offered() == [nil])
        #expect(host.params(of: "term.input").isEmpty)

        term.introAllowed = true
        term.leave()
        term.fit(TermGridSize(cols: 80, rows: 24))
        await term.idle()
        #expect(try offered() == [nil, true])
        // A click while it may play goes to the host; later ones stay here.
        term.click(TermCursor(x: 3, y: 4))
        await term.idle()
        ticker.advance(by: TerminalModel.introWindow)
        term.click(TermCursor(x: 5, y: 6))
        await term.idle()
        let sent = try host.params(of: "term.input").map {
            try $0.decode(TermInputParams.self).input
        }
        #expect(sent == [.click(TermCursor(x: 3, y: 4))])
        #expect(host.params(of: "term.input").first?["click"] == .array([.number(3), .number(4)]))

        // Reduced motion: not offered.
        term.still = true
        term.leave()
        term.fit(TermGridSize(cols: 80, rows: 24))
        await term.idle()
        #expect(try offered() == [nil, true, nil])
    }

    @Test("dropped files are pasted as @path mentions, relative to the project inside it")
    func drops() async throws {
        let host = FakeHost()
        host.reply(RPC.TermInput.self, with: TermInputResult())
        let term = TerminalModel(session: sid, client: host, env: .testing())
        term.reset(
            SessionState(
                id: sid, cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [],
                status: Status(busy: false, model: "local/m")))
        term.mention(["/Users/demo/code/parsekit/src/lib.rs", "/tmp/notes.md"])
        term.mention([])
        await term.idle()
        let sent = try host.params(of: "term.input").map {
            try $0.decode(TermInputParams.self).input
        }
        #expect(sent == [.paste("@src/lib.rs @/tmp/notes.md ")])
    }

    @Test("a drag selects cells in reading order; copy takes them, paste sends the clipboard")
    func selection() async throws {
        let host = FakeHost()
        host.reply(RPC.TermInput.self, with: TermInputResult())
        let env = AppEnvironment.testing()
        let term = TerminalModel(session: sid, client: host, env: env)
        term.apply(
            TermFrame(
                id: sid, seq: 1, cols: 10, rows: 3, full: true,
                lines: [
                    TermLine(y: 0, runs: [TermRun(x: 0, "first row")]),
                    TermLine(y: 1, runs: [TermRun(x: 2, "漢"), TermRun(x: 4, "x")]),
                    TermLine(y: 2, runs: [TermRun(x: 0, "last")]),
                ]))
        #expect(!term.copySelection())
        // Backwards, from row 2 to row 0.
        term.selection = TermSelection(anchor: TermCursor(x: 1, y: 2), head: TermCursor(x: 6, y: 0))
        #expect(term.selection?.columns(row: 0, cols: 10) == 6..<10)
        #expect(term.selection?.columns(row: 1, cols: 10) == 0..<10)
        #expect(term.selection?.columns(row: 2, cols: 10) == 0..<2)
        #expect(term.selectedText == "row\n  漢x\nla")
        #expect(term.copySelection())
        #expect(env.clipboard.text() == "row\n  漢x\nla")
        term.selectAll()
        #expect(term.selectedText == "first row\n  漢x\nlast")

        env.clipboard.copy("fn main() {}")
        #expect(term.canPaste)
        term.pasteClipboard()
        await term.idle()
        #expect(term.selection == nil)
        let sent = try host.params(of: "term.input").map {
            try $0.decode(TermInputParams.self).input
        }
        #expect(sent == [.paste("fn main() {}")])
    }

    // MARK: The rest of the session stays live (D4)

    @Test("while the terminal view is on, the inspector's Changes, Plan and Context follow")
    func inspectorFollows() async throws {
        let host = FakeHost()
        let state = SessionState(
            id: sid, cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [],
            status: Status(busy: true, model: "local/m"))
        host.reply(RPC.SessionAttach.self, with: state)
        host.reply(
            RPC.TermOpen.self,
            with: TermFrame(id: sid, seq: 1, cols: 80, rows: 24, full: true, lines: []))
        let model = SessionModel(id: sid, client: host, env: .testing())
        try await model.attach()
        host.start { events in
            for event in events {
                switch event {
                case .session(let u): model.apply(u)
                case .term(let f): model.apply(f)
                default: break
                }
            }
        }
        model.viewMode = .terminal
        model.terminal.fit(TermGridSize(cols: 80, rows: 24))
        await model.terminal.idle()
        #expect(model.terminal.isOpen)

        let lexer = ChangedFile(path: "src/lexer.rs", added: 18, removed: 4, edits: 2)
        let todos = [
            Todo(text: "Read the parser", status: .done),
            Todo(text: "Fix the test", status: .inProgress),
        ]
        var meter = ContextMeter()
        meter.window = 64_000
        meter.used = 18_200
        // The host leaves out cell patches while the terminal view is open.
        host.emit(
            .session(
                SessionUpdate(
                    id: sid, seq: state.seq + 1, cells: [],
                    status: Status(busy: true, model: "local/m", meter: meter), todos: todos,
                    changes: [lexer])))
        await host.settle()
        #expect(model.viewMode == .terminal)
        #expect(model.inspector.changes == [lexer])
        #expect(model.inspector.todos == todos)
        #expect(model.inspector.contextFacts?.usage.hasPrefix("18.2K of 64K tokens") == true)

        var more = lexer
        more.added = 30
        host.emit(.session(SessionUpdate(id: sid, seq: state.seq + 2, changes: [more])))
        await host.settle()
        #expect(model.inspector.changes == [more])
        #expect(model.inspector.totals.added == 30)
    }
}
