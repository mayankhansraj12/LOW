import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The terminal view (ui-spec 6.2, 12.4 check M10): which keys the app keeps, the switch
/// between the views mid-turn, and the grid's drawing.
@MainActor
@Suite("Terminal view")
struct TerminalViewTests {
    let sid: SessionID = "20261127-0915-k3f9aq"

    // MARK: Keys

    private func key(_ code: KeyCode, ch: String? = nil, n: Int? = nil, _ mods: [KeyMod] = [])
        -> TermKeys.Route
    {
        .key(TermKey(code, ch: ch, n: n, mods: mods))
    }

    @Test("every G key of 7.1 is the app's; every other key reaches the terminal program")
    func keyTable() {
        let keymap = Keymap()
        typealias P = TermPress
        let c: (Character) -> P.Key = { .character($0) }
        // Every G action's chord, its second chord, the switcher backwards, Session 1 to 9.
        let chords: [KeyChord] = AppMenu.globalActions.flatMap { action -> [KeyChord] in
            [action.defaultChord] + (action.alternateChord.map { [$0] } ?? [])
        }
        var app: [P] = chords.map { TermPress($0) }
        app += (1...9).map { P(c(Character(String($0))), .command) }
        app += [
            P(.tab, [.control, .shift]),
            // On macOS every Cmd chord stays with the app.
            P(c("c"), .command), P(c("v"), .command), P(c("a"), .command),
            P(.enter, .command), P(.left, .command), P(c("z"), [.shift, .command]),
        ]
        // The keys of 7.1's G rows, spelled out, so a change to the table shows here.
        let spelled: [P] = [
            P(c("k"), .command), P(c("p"), [.shift, .command]), P(c("n"), .command),
            P(c("n"), [.shift, .command]), P(.function(2)), P(c("b"), .command),
            P(c("b"), [.option, .command]), P(c("d"), [.shift, .command]),
            P(c("g"), [.shift, .command]), P(.tab, .control),
            P(c("["), [.shift, .command]), P(c("]"), [.shift, .command]),
            P(c("a"), [.shift, .command]), P(c("f"), [.shift, .command]),
            P(c("m"), [.shift, .command]), P(c(","), .command), P(c("/"), .command),
            P(.function(6)), P(.function(6), .shift), P(c("="), .command), P(c("-"), .command),
            P(c("0"), .command), P(c("q"), .command),
        ]
        #expect(Set(spelled).isSubset(of: Set(app)))
        for press in app {
            #expect(TermKeys.route(press, keymap: keymap) == .app, "\(press)")
            // Also while an input method composes.
            #expect(TermKeys.route(press, keymap: keymap, composing: true) == .app, "\(press)")
        }

        let terminal: [(P, TermKeys.Route)] = [
            (P(.enter), key(.enter)),
            (P(.enter, .shift), key(.enter, [.alt])),
            (P(.enter, .option), key(.enter, [.alt])),
            (P(.enter, [.control, .shift]), key(.enter, [.shift, .ctrl])),
            (P(.escape), key(.esc)),
            (P(.tab), key(.tab)),
            (P(.tab, .shift), key(.backTab, [.shift])),
            (P(.backspace), key(.backspace)),
            (P(.backspace, .option), key(.backspace, [.alt])),
            (P(.forwardDelete), key(.delete)),
            (P(.insert), key(.insert)),
            (P(.up), key(.up)),
            (P(.down, .control), key(.down, [.ctrl])),
            (P(.left, .option), key(.left, [.alt])),
            (P(.right, .shift), key(.right, [.shift])),
            (P(.up, .option), key(.up, [.alt])),
            (P(.home), key(.home)),
            (P(.end), key(.end)),
            (P(.pageUp), key(.pageUp)),
            (P(.pageDown, .shift), key(.pageDown, [.shift])),
            (P(.function(1)), key(.f, n: 1)),
            (P(.function(3)), key(.f, n: 3)),
            (P(.function(12), .shift), key(.f, n: 12, [.shift])),
            (P(.function(2), .shift), key(.f, n: 2, [.shift])),
            (P(.function(35)), key(.f, n: 35)),
            (P(c("c"), .control), key(.char, ch: "c", [.ctrl])),
            (P(c("d"), .control), key(.char, ch: "d", [.ctrl])),
            (P(c("t"), .control), key(.char, ch: "t", [.ctrl])),
            (P(c("o"), .control), key(.char, ch: "o", [.ctrl])),
            (P(c("j"), .control), key(.char, ch: "j", [.ctrl])),
            (P(c("a"), [.control, .shift]), key(.char, ch: "a", [.shift, .ctrl])),
            (P(c("w"), [.control, .option]), key(.char, ch: "w", [.ctrl, .alt])),
            (P(c("1"), .control), key(.char, ch: "1", [.ctrl])),
            (P(c("/"), .control), key(.char, ch: "/", [.ctrl])),
            (P(.space, .control), key(.char, ch: " ", [.ctrl])),
            // Characters come from the input method, which types them.
            (P(c("a")), .text),
            (P(c("a"), .shift), .text),
            (P(c("e"), .option), .text),
            (P(c("y")), .text),
            (P(c("1")), .text),
            (P(.space), .text),
        ]
        for (press, want) in terminal {
            #expect(TermKeys.route(press, keymap: keymap) == want, "\(press)")
        }
        // While an input method composes, Enter, Esc and the arrows are its own.
        for press in [P(.enter), P(.escape), P(.left), P(c("a"))] {
            #expect(TermKeys.route(press, keymap: keymap, composing: true) == .text, "\(press)")
        }

        // A user's binding moves the key: F3 is the switch, F2 the terminal program's.
        let moved = Keymap([KeyBinding(action: "view.terminal", chord: "f3")])
        #expect(TermKeys.route(P(.function(3)), keymap: moved) == .app)
        #expect(TermKeys.route(P(.function(2)), keymap: moved) == key(.f, n: 2))
        let palette = Keymap([KeyBinding(action: "app.palette", chord: "ctrl+k")])
        #expect(TermKeys.route(P(c("k"), .control), keymap: palette) == .app)
        #expect(TermKeys.route(P(c("k"), .control), keymap: keymap) == key(.char, ch: "k", [.ctrl]))
    }

    @Test("what the input method commits: one typed character is a key, the rest is text")
    func committed() {
        #expect(TermKeys.committed("h", typed: true) == .key(.char("h")))
        #expect(TermKeys.committed("é", typed: true) == .key(.char("é")))
        #expect(TermKeys.committed("é", typed: false) == .text("é"))
        #expect(TermKeys.committed("漢字", typed: false) == .text("漢字"))
        #expect(TermKeys.committed("ab", typed: true) == .text("ab"))
        #expect(TermKeys.committed("", typed: true) == nil)
        #expect(TermKeys.committed("\u{7}", typed: true) == nil)
    }

    @Test("key events become presses as AppKit reports them")
    func events() throws {
        func event(_ chars: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = [])
            throws -> TermPress?
        {
            let e = try #require(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                    windowNumber: 0, context: nil, characters: chars,
                    charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code))
            return TermPress(event: e)
        }
        #expect(try event("\r", 36) == TermPress(.enter))
        #expect(try event("\u{1B}", 53) == TermPress(.escape))
        #expect(try event("\t", 48, .shift) == TermPress(.tab, .shift))
        #expect(try event("\u{F705}", 120) == TermPress(.function(2)))
        #expect(try event("\u{F700}", 126, .option) == TermPress(.up, .option))
        #expect(try event("\u{F727}", 114) == TermPress(.insert))
    }

    // MARK: The input view

    private func scriptedHost() -> FakeHost {
        let host = FakeHost()
        host.reply(RPC.TermInput.self, with: TermInputResult())
        host.reply(RPC.TermResize.self, with: Empty())
        host.reply(RPC.TermClose.self, with: Empty())
        host.reply(
            RPC.TermOpen.self,
            with: TermFrame(
                id: sid, seq: 1, cols: 80, rows: 24, cursor: TermCursor(x: 0, y: 0), full: true,
                lines: [TermLine(y: 0, runs: [TermRun(x: 0, "hello")])]))
        return host
    }

    @Test("the grid's view sends the terminal program's keys and leaves the app's alone")
    func inputView() async throws {
        let host = scriptedHost()
        let term = TerminalModel(session: sid, client: host, env: .testing())
        let view = TerminalInputView()
        view.model = term
        func press(_ chars: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) throws
            -> Bool
        {
            let e = try #require(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                    windowNumber: 0, context: nil, characters: chars,
                    charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code))
            return view.handle(e)
        }
        #expect(try press("\u{F705}", 120) == false)  // F2
        #expect(try press("k", 40, .command) == false)  // ⌘K
        #expect(try press("\u{F709}", 97) == false)  // F6
        #expect(try press("\r", 36) == true)
        #expect(try press("\t", 48, .shift) == true)
        #expect(try press("\u{1B}", 53) == true)
        await term.idle()
        let sent = try host.params(of: "term.input").map {
            try $0.decode(TermInputParams.self).input
        }
        #expect(
            sent == [
                .key(TermKey(.enter)), .key(TermKey(.backTab, mods: [.shift])),
                .key(TermKey(.esc)),
            ])

        // Text from the input method; composition shows, then goes out once committed.
        host.clearCalls()
        view.setMarkedText("kan", selectedRange: NSRange(), replacementRange: NSRange())
        #expect(term.composing == "kan")
        #expect(view.hasMarkedText())
        view.insertText("漢", replacementRange: NSRange(location: NSNotFound, length: 0))
        #expect(term.composing.isEmpty)
        await term.idle()
        let committed = try host.params(of: "term.input").map {
            try $0.decode(TermInputParams.self).input
        }
        #expect(committed == [.text("漢")])
        #expect(TerminalMenu.titles == ["Copy", "Paste", "Select all", "Switch to the rich view"])
    }

    // MARK: Switching (6.2, The switch)

    /// An app whose one session is in the middle of a turn, with text typed and not sent.
    private func midTurn() async throws -> (FakeHost, AppModel, SessionModel) {
        let host = scriptedHost()
        let project = Project(
            id: "p1", path: "/home/demo/code/parsekit", name: "parsekit", lastOpened: 0)
        host.reply(
            RPC.Hello.self,
            with: Hello(
                version: "0.1.0", hasConfig: true, defaultModel: "local/m", totalRamMb: 16384,
                paths: HostPaths(config: "/c", data: "/d", state: "/s", cache: "/k"),
                theme: .lowDark))
        host.reply(RPC.ProjectsList.self, with: ProjectList(projects: [project]))
        host.reply(
            RPC.SessionsList.self,
            with: SessionList(sessions: [
                SessionRow(
                    id: sid, title: "Fix the parser", model: "local/m", turns: 1, updated: 0,
                    status: .running)
            ]))
        host.on(RPC.SessionOpen.self) { _ in
            SessionOpened(id: self.sid, project: "p1", model: "local/m")
        }
        var status = Status(busy: true, model: "local/m")
        status.phase = .writing
        host.reply(
            RPC.SessionAttach.self,
            with: SessionState(
                id: sid, cwd: "/home/demo/code/parsekit", totalCells: 0, cells: [],
                status: status))
        for method in [RPC.SessionSeen.name, RPC.SessionDetach.name, RPC.UIVisible.name] {
            host.on(method) { _ in [:] }
        }
        let app = AppModel(client: host, env: .testing())
        await app.start()
        await app.select(sid)
        let session = try #require(app.sessions.model(for: sid))
        session.composer.draft = "and then check the lexer"
        return (host, app, session)
    }

    private func window(_ view: some View) -> (NSWindow, NSView) {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 700), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: view)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return (window, host)
    }

    /// SwiftUI applies changes when the run loop turns.
    private func pump(_ view: NSView) {
        RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        view.layoutSubtreeIfNeeded()
    }

    private func layOut(_ view: NSView) async {
        for _ in 0..<5 {
            pump(view)
            await Task.yield()
            try? await Task.sleep(for: .milliseconds(10))
        }
    }

    @Test("F2 and the header's control switch the view and back, mid-turn, keeping the draft")
    func switching() async throws {
        let (host, app, session) = try await midTurn()
        #expect(session.status.busy)
        // F2 is the View menu's Terminal View item, which the grid leaves to the app.
        let item = try #require(AppMenu.item(.terminalView))
        #expect(item.shortcut(app.keymap) == KeyChord(.function(2)))
        #expect(TermKeys.route(TermPress(.function(2)), keymap: app.keymap) == .app)

        let (frame, root) = window(SessionScreen(model: session).environment(app.window))
        defer { frame.close() }
        await layOut(root)
        #expect(host.params(of: "term.open").isEmpty)

        // F2: the terminal view opens at the size of the chat area.
        AppMenu.perform(.terminalView, on: app)
        #expect(session.viewMode == .terminal)
        #expect(AppMenu.isOn(.terminalView, app) && !AppMenu.isOn(.richView, app))
        await layOut(root)
        await session.terminal.idle()
        let open = try #require(host.params(of: "term.open").first).decode(TermSize.self)
        #expect(open.cols > 20 && open.rows > 5)
        #expect(session.terminal.isOpen)
        #expect(session.composer.draft == "and then check the lexer")
        #expect(session.status.busy)

        // F2 again: back to the rich view; the terminal view closes, the draft is there.
        AppMenu.perform(.terminalView, on: app)
        #expect(session.viewMode == .rich)
        await layOut(root)
        await session.terminal.idle()
        #expect(host.params(of: "term.close").count == 1)
        #expect(session.composer.draft == "and then check the lexer")

        // The header's control sets the view the same way (`HeaderControls`), and so do the
        // menu's Rich View and the grid's context menu.
        app.setView(.terminal, for: sid)
        await layOut(root)
        await session.terminal.idle()
        #expect(host.params(of: "term.open").count == 2)
        #expect(app.window.view(for: sid) == .terminal)
        AppMenu.perform(.richView, on: app)
        await layOut(root)
        await session.terminal.idle()
        #expect(session.viewMode == .rich)
        #expect(host.params(of: "term.close").count == 2)
        #expect(session.composer.draft == "and then check the lexer")
        #expect(session.status.busy)

        // The terminal program ends (`/gui`): the rich view comes back.
        app.setView(.terminal, for: sid)
        await layOut(root)
        app.apply([.termExit(TermExit(id: sid, reason: .gui))])
        #expect(session.viewMode == .rich)
        await layOut(root)
        await session.terminal.idle()
        #expect(!session.terminal.isOpen)
    }

    // MARK: Drawing

    private func image(_ view: some View, width: CGFloat, height: CGFloat) -> NSBitmapImageRep? {
        let renderer = ImageRenderer(content: view.frame(width: width, height: height))
        renderer.scale = 1
        return renderer.cgImage.map(NSBitmapImageRep.init(cgImage:))
    }

    @Test("colours: defaults are the theme's; reverse swaps; dim moves towards the background")
    func colours() {
        let p = TermPalette(
            text: Rgb(200, 200, 200), background: Rgb(0, 0, 0), selection: Rgb(0, 0, 255))
        #expect(p.colors(fg: nil, bg: nil, a: []) == (Rgb(200, 200, 200), Rgb(0, 0, 0), false))
        #expect(
            p.colors(fg: "#ff0000", bg: "#00ff00", a: []) == (Rgb(255, 0, 0), Rgb(0, 255, 0), true))
        #expect(
            p.colors(fg: "#ff0000", bg: nil, a: .reverse) == (Rgb(0, 0, 0), Rgb(255, 0, 0), true))
        #expect(p.colors(fg: nil, bg: nil, a: .dim).fg == Rgb(110, 110, 110))
        #expect(
            p.colors(fg: nil, bg: nil, a: [.bold, .italic, .underline, .crossedOut]).fill == false)
    }

    @Test("a row draws backgrounds, reverse, the selection and every attribute")
    func rowDrawing() throws {
        let metrics = TermMetrics(fontSize: 13, lineHeight: 16)
        let palette = TermPalette(Look())
        let line = TermLine(
            y: 0,
            runs: [
                TermRun(x: 0, "red", bg: "#ff0000"),
                TermRun(x: 4, " ask ", fg: "#00ff00", a: [.reverse, .bold]),
                TermRun(x: 10, "dim", a: .dim), TermRun(x: 14, "it", a: .italic),
                TermRun(x: 17, "under", a: .underline), TermRun(x: 23, "gone", a: .crossedOut),
                TermRun(x: 28, "漢"), TermRun(x: 30, "●"),
                // A cell painted in the selection's colour, to compare with the selection.
                TermRun(x: 38, " ", bg: palette.selection.hex),
            ])
        let width = 40 * metrics.cellWidth
        let row = TermRowView(
            line: line, cols: 40, selected: 34..<38, metrics: metrics, palette: palette)
        let bitmap = try #require(image(row, width: width, height: metrics.cellHeight))
        func pixel(col: Double) -> NSColor? {
            bitmap.colorAt(x: Int(col * metrics.cellWidth), y: 1)?.usingColorSpace(.sRGB)
        }
        let red = try #require(pixel(col: 0.2))
        #expect(red.redComponent > 0.9 && red.greenComponent < 0.15)
        let reversed = try #require(pixel(col: 4.1))
        #expect(reversed.greenComponent > 0.9 && reversed.redComponent < 0.15)
        let selected = try #require(pixel(col: 35))
        let reference = try #require(pixel(col: 38.5))
        #expect(abs(selected.redComponent - reference.redComponent) < 0.02)
        #expect(abs(selected.blueComponent - reference.blueComponent) < 0.02)
        #expect(selected.alphaComponent > 0.95)
        // Blank cells paint nothing: the area's own background shows.
        #expect((bitmap.colorAt(x: Int(39.5 * metrics.cellWidth), y: 1)?.alphaComponent ?? 1) < 0.1)
    }

    @Test("the header mark's half blocks fill their halves of the cell edge to edge")
    func halfBlocks() throws {
        let metrics = TermMetrics(fontSize: 13, lineHeight: 16)
        let palette = TermPalette(Look())
        let line = TermLine(y: 0, runs: [TermRun(x: 0, "▀▄█", fg: "#ff0000")])
        let row = TermRowView(
            line: line, cols: 4, selected: nil, metrics: metrics, palette: palette)
        let bitmap = try #require(
            image(row, width: 4 * metrics.cellWidth, height: metrics.cellHeight))
        func red(col: Double, y: Double) -> Bool {
            let c = bitmap.colorAt(x: Int(col * metrics.cellWidth), y: Int(y))?
                .usingColorSpace(.sRGB)
            return (c?.alphaComponent ?? 0) > 0.9 && (c?.redComponent ?? 0) > 0.9
                && (c?.greenComponent ?? 1) < 0.15
        }
        let (top, bottom) = (0.5, metrics.cellHeight - 0.5)
        #expect(red(col: 0.05, y: top) && !red(col: 0.5, y: bottom))
        #expect(!red(col: 1.5, y: top) && red(col: 1.05, y: bottom))
        #expect(red(col: 2.05, y: top) && red(col: 2.95, y: bottom))
        #expect(!red(col: 3.5, y: top))
    }

    /// Bug 23: laid out in a window, the view opens the terminal program at the size of its
    /// area, so the live grid fills it; a larger area resizes it.
    @Test("the grid fills the area when live: term.open asks for the area's cells")
    func fillsTheArea() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("term_basic"), on: host)
        let term = TerminalModel(session: sid, client: host, env: .testing())
        let look = Look()
        let metrics = TermMetrics.of(look)
        let view = NSHostingView(rootView: TerminalView(model: term).look(look))
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled],
            backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = view
        view.frame = NSRect(x: 0, y: 0, width: 900, height: 600)
        view.layoutSubtreeIfNeeded()
        let want = TermGeometry.fit(
            width: 900, height: 600, cellWidth: metrics.cellWidth, cellHeight: metrics.cellHeight)
        for _ in 0..<200 where host.params(of: "term.open").isEmpty {
            try await Task.sleep(for: .milliseconds(5))
        }
        let open = try #require(host.params(of: "term.open").first)
        #expect(open["cols"]?.intValue == want.cols && open["rows"]?.intValue == want.rows)
        #expect(want.cols > 100)
        window.contentView = nil
        window.close()
    }

    @Test("the terminal view renders the fixture's grid, a too-small area, and a cursor")
    func smoke() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("term_basic"), on: host)
        let term = TerminalModel(session: sid, client: host, env: .testing())
        try await term.open(cols: 80, rows: 24)
        let metrics = TermMetrics(fontSize: 13, lineHeight: 16)
        let palette = TermPalette(Look())
        for focused in [true, false] {
            let grid = TerminalGridView(
                model: term, metrics: metrics, palette: palette, focused: focused)
            #expect(image(grid, width: 80 * metrics.cellWidth, height: 24 * 16) != nil)
        }
        term.composing = "kan"
        #expect(
            image(
                TerminalGridView(model: term, metrics: metrics, palette: palette, focused: true),
                width: 700, height: 400) != nil)
        #expect(image(TerminalView(model: term), width: 700, height: 500) != nil)
        #expect(image(TerminalView(model: term), width: 120, height: 60) != nil)
        // The look's cell: SF Mono's advance by its row height.
        let look = TermMetrics.of(Look())
        #expect(look.cellWidth > 6 && look.cellWidth < 10)
        #expect(look.cellHeight >= 15 && look.cellHeight <= 17)
    }
}

extension TermPress {
    /// A press from a keymap chord.
    fileprivate init(_ chord: KeyChord) {
        let key: Key
        switch chord.key {
        case .character(let c): key = .character(c)
        case .enter: key = .enter
        case .escape: key = .escape
        case .tab: key = .tab
        case .space: key = .space
        case .backspace: key = .backspace
        case .forwardDelete: key = .forwardDelete
        case .up: key = .up
        case .down: key = .down
        case .left: key = .left
        case .right: key = .right
        case .home: key = .home
        case .end: key = .end
        case .pageUp: key = .pageUp
        case .pageDown: key = .pageDown
        case .function(let n): key = .function(n)
        }
        self.init(key, chord.modifiers)
    }
}
