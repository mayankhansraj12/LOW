import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The composer, the status line, the cards and the diff view: rendered in every palette
/// and density, laid out in a window, and their pure parts against the tables of 5.17,
/// 5.18, 5.21 and 5.23.
@MainActor
@Suite("Composer, status line, approval cards and diff view")
struct DockViewsTests {
    static let toolsSession: SessionID = "20261127-0931-r7c2xd"

    private func hello() throws -> Hello {
        let fixture = try Fixture.named("hello")
        let reply = try #require(fixture.lines.first { $0.isReply && $0.id == 1 })
        return try #require(reply.message["result"]).decode(Hello.self)
    }

    /// The tools fixture up to its first approval: a turn running, a plan, an edit waiting.
    private func waitingSession() async throws -> SessionModel {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_tools_approval"), on: host)
        let model = SessionModel(
            id: Self.toolsSession, client: host, env: .testing(hello: try hello()))
        try await model.attach()
        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        try await model.composer.send(
            "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        await host.settle()
        return model
    }

    private func state(_ status: Status, pending: [PendingView] = [], todos: [Todo] = [])
        -> SessionState
    {
        SessionState(
            id: "s1", cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [], status: status,
            pending: pending, todos: todos)
    }

    private func renders(_ view: some View, _ look: Look, width: CGFloat = 720) -> Bool {
        let renderer = ImageRenderer(content: view.frame(width: width).look(look))
        renderer.scale = 1
        return renderer.cgImage != nil
    }

    /// A view in an offscreen window, laid out as the app does, AppKit views included.
    private func hosted(_ view: some View, width: CGFloat = 720) -> NSHostingView<AnyView> {
        let host = NSHostingView(rootView: AnyView(view.frame(width: width)))
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: 800), styleMask: [.borderless],
            backing: .buffered, defer: false)
        window.contentView = host
        host.frame = NSRect(
            origin: .zero, size: CGSize(width: width, height: host.fittingSize.height))
        host.layoutSubtreeIfNeeded()
        return host
    }

    private func find<T: NSView>(_ type: T.Type, in view: NSView) -> T? {
        if let view = view as? T { return view }
        for sub in view.subviews {
            if let found = find(type, in: sub) { return found }
        }
        return nil
    }

    // MARK: - Rendering

    @Test("every view renders in each palette and density", arguments: Palette.builtinNames)
    func renders(theme: String) async throws {
        let session = try await waitingSession()
        let composer = session.composer
        DockTestFixtures.type("/co", into: composer)
        for density in Density.allCases {
            let look = try #require(Look(theme: theme, density: density))
            #expect(renders(ComposerView(model: composer), look), "\(theme) \(density)")
            #expect(renders(StatusBarView(model: session.status), look))
            #expect(renders(ApprovalsView(model: session.approvals), look))
            #expect(renders(DiffView(unified: DockTestFixtures.unified), look, width: 600))
            #expect(renders(DiffView(unified: DockTestFixtures.unified), look, width: 380))
        }
    }

    @Test("a card that waits is the transcript's last block; the window still has its keys")
    func cardInTranscript() async throws {
        let session = try await waitingSession()
        #expect(session.approvals.current != nil)
        let host = hosted(SessionScreen(model: session).frame(height: 800))
        host.layoutSubtreeIfNeeded()
        let scroll = try #require(find(NSScrollView.self, in: host))
        // The window's approval keys are watched outside the scrolling column, and the
        // card's own (y, a, n) inside it.
        let monitors = all(ApprovalKeyMonitor.MonitorView.self, in: host)
        #expect(monitors.count == 1)
        #expect(monitors.allSatisfy { !$0.isDescendant(of: scroll) })
        // Nothing waits: no card, and nothing watches the keys.
        session.approvals.reset(state(Status(model: "local/m")))
        host.layoutSubtreeIfNeeded()
        #expect(all(ApprovalKeyMonitor.MonitorView.self, in: host).isEmpty)
    }

    @Test("in review mode the approval pill floats above the send bar while there are drafts")
    func pillAboveTheSendBar() {
        let look = Look()
        #expect(SessionScreen.pillLift(sendBar: false, look) == 12)
        #expect(SessionScreen.pillLift(sendBar: true, look) == 12 + look.size.reviewSend)
    }

    private func all<T: NSView>(_ type: T.Type, in view: NSView) -> [T] {
        let own: [T] = (view as? T).map { [$0] } ?? []
        return own + view.subviews.flatMap { all(type, in: $0) }
    }

    @Test("each card and each phase of the status line renders")
    func cardsAndPhases() throws {
        let look = Look()
        for pending in DockTestFixtures.cards {
            let model = ApprovalsModel(session: "s1", client: FakeHost(), env: .testing())
            model.reset(
                state(Status(busy: true, phase: .waiting, model: "local/m"), pending: [pending]))
            #expect(renders(ApprovalsView(model: model), look))
            model.perform(.openDeny)
            #expect(renders(ApprovalsView(model: model), look, width: 480))
        }
        for status in DockTestFixtures.phases {
            let model = StatusModel(session: "s1", client: FakeHost(), env: .testing())
            model.reset(state(status))
            #expect(renders(StatusBarView(model: model), look))
        }
    }

    // MARK: - The composer in a window

    @Test("the composer is one line high at rest, 80 [66], as 4.4 adds it up")
    func composerHeight() async throws {
        for (density, height) in [(Density.comfortable, 80.0), (.compact, 66.0)] {
            let model = ComposerModel(
                session: "s1", client: FakeHost(), env: .testing(hello: try hello()))
            model.reset(state(Status(model: "local/granite-4.2-3b")))
            let host = hosted(ComposerView(model: model).look(Look(density: density)))
            // The dock column adds no height; the box is the composer.
            #expect(abs(host.fittingSize.height - height) < 0.01, "\(density)")
            let text = try #require(find(ComposerNSTextView.self, in: host))
            #expect(text.placeholder == "Ask LOW to explain, change or run something")
            #expect(text.accessibilityLabel() == A11y.message)
        }
    }

    @Test("the text view and the model stay in step")
    func textSync() async throws {
        let client = FakeHost()
        client.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let model = ComposerModel(session: "s1", client: client, env: .testing(hello: try hello()))
        model.reset(state(Status(model: "local/m")))
        // In a window 800 high, as the app's would be: the text may take 40 % of it.
        func page() -> AnyView {
            AnyView(
                VStack(spacing: 0) {
                    Spacer(minLength: 0)
                    ComposerView(model: model)
                }
                .frame(width: 720, height: 800))
        }
        let host = hosted(page())
        let text = try #require(find(ComposerNSTextView.self, in: host))
        let scroll = try #require(text.enclosingScrollView)
        func update() {
            host.rootView = AnyView(page().frame(width: 720))
            host.layoutSubtreeIfNeeded()
        }
        let line = Look().size.bodyLine
        #expect(scroll.frame.height == line)
        // Typing reaches the model.
        text.insertText("/co", replacementRange: NSRange(location: 0, length: 0))
        #expect(model.draft == "/co" && model.caret == 3)
        #expect(model.completion?.items.map(\.insert) == ["/context", "/compact"])
        // A completion the model makes reaches the text view.
        model.acceptCompletion()
        update()
        #expect(text.string == "/context ")
        #expect(text.selectedRange() == NSRange(location: 9, length: 0))
        // Three lines: the text is three lines high.
        text.insertText("\nsecond\nthird", replacementRange: text.selectedRange())
        update()
        #expect(scroll.frame.height == 3 * line)
        // Ten lines at most, then it scrolls.
        text.insertText(
            String(repeating: "\nmore", count: 20), replacementRange: text.selectedRange())
        update()
        #expect(scroll.frame.height == 10 * line)
        #expect(text.frame.height == 23 * line)
        // Sending clears the text view too.
        try await model.send()
        update()
        #expect(text.string.isEmpty)
        #expect(scroll.frame.height == line)
    }

    @Test("a text view shown for another session takes that session's draft")
    func anotherSession() throws {
        func composer(_ draft: String) throws -> ComposerModel {
            let model = ComposerModel(
                session: "s1", client: FakeHost(), env: .testing(hello: try hello()))
            model.reset(state(Status(model: "local/m")))
            DockTestFixtures.type(draft, into: model)
            return model
        }
        let first = try composer("first draft")
        let second = try composer("second")
        let host = hosted(ComposerView(model: first))
        let text = try #require(find(ComposerNSTextView.self, in: host))
        #expect(text.string == "first draft")
        host.rootView = AnyView(ComposerView(model: second).frame(width: 720))
        host.layoutSubtreeIfNeeded()
        #expect(text.string == "second")
        #expect(first.draft == "first draft")
    }

    @Test("the composer's keys reach the model from the text view's key presses")
    func keyMap() {
        let none: NSEvent.ModifierFlags = []
        let cases: [(UInt16, String?, NSEvent.ModifierFlags, ComposerKey?)] = [
            (36, "\r", none, .enter([])),
            (36, "\r", .shift, .enter(.shift)),
            (36, "\r", .option, .enter(.option)),
            (36, "\r", .command, .enter(.command)),
            (76, "\u{3}", none, .enter([])),
            (38, "j", .control, .lineFeed),
            (38, "j", none, nil),
            (48, "\t", none, .tab),
            (48, "\t", .shift, .backtab),
            (53, "\u{1b}", none, .escape),
            (126, nil, none, .up),
            (125, nil, none, .down),
            (126, nil, .shift, nil),
            (18, "1", none, .character("1")),
            (18, "1", .command, nil),
            (0, "a", none, nil),
        ]
        for (code, chars, mods, expected) in cases {
            #expect(
                ComposerKeyMap.key(keyCode: code, characters: chars, modifiers: mods) == expected,
                "\(code) \(chars ?? "") \(mods.rawValue)")
        }
    }

    // MARK: - Approval keys

    @Test("the approval keys come from the key map; the card's own keys from its letters")
    func approvalKeys() {
        let keymap = Keymap()
        #expect(ApprovalKeys.windowKey(KeyChord(.enter, .command), keymap: keymap) == .allowOnce)
        #expect(
            ApprovalKeys.windowKey(KeyChord(.enter, [.shift, .command]), keymap: keymap)
                == .allowAlways)
        #expect(
            ApprovalKeys.windowKey(KeyChord(.backspace, [.shift, .command]), keymap: keymap)
                == .deny)
        #expect(ApprovalKeys.windowKey(KeyChord(.enter), keymap: keymap) == nil)
        // A user's own binding wins.
        let rebound = Keymap([KeyBinding(action: "approval.allow_once", chord: "ctrl+enter")])
        #expect(ApprovalKeys.windowKey(KeyChord(.enter, .control), keymap: rebound) == .allowOnce)
        #expect(ApprovalKeys.windowKey(KeyChord(.enter, .command), keymap: rebound) == nil)

        #expect(ApprovalsView.cardKey("y", modifiers: []) == .yes)
        #expect(ApprovalsView.cardKey("A", modifiers: .shift) == .always)
        #expect(ApprovalsView.cardKey("n", modifiers: []) == .no)
        #expect(ApprovalsView.cardKey("3", modifiers: []) == .digit(3))
        #expect(ApprovalsView.cardKey("0", modifiers: []) == nil)
        #expect(ApprovalsView.cardKey("y", modifiers: .command) == nil)
        #expect(
            ApprovalsView.announcement(DockTestFixtures.cards[0])
                == "Approval needed: edit src/parse.rs")
    }

    @Test("typing in the composer keeps the approval keys out of the keystroke")
    func approvalKeysWhileTyping() throws {
        let model = ComposerModel(
            session: "s1", client: FakeHost(), env: .testing(hello: try hello()))
        model.reset(state(Status(model: "local/m")))
        let host = hosted(ComposerView(model: model))
        let text = try #require(find(ComposerNSTextView.self, in: host))
        let window = try #require(host.window)
        #expect(window.makeFirstResponder(text))
        #expect(ApprovalKeys.context(in: window).typing == false)
        text.insertText("I am typing", replacementRange: NSRange(location: 0, length: 0))
        #expect(ApprovalKeys.context(in: window).typing)
    }

    // MARK: - Pure parts

    @Test("Send and Stop are painted as the table of 5.17 says")
    func sendStop() {
        typealias A = Appearance
        #expect(
            SendStopButtons.appearance(.send(enabled: false), state: .normal)
                == A(layers: [.hover], foreground: .textDisabled))
        #expect(
            SendStopButtons.appearance(.send(enabled: true), state: .normal)
                == A(fill: .accent, foreground: .onAccent))
        #expect(
            SendStopButtons.appearance(.send(enabled: true), state: .hovered)
                == A(fill: .accentHover, foreground: .onAccent))
        #expect(
            SendStopButtons.appearance(.send(enabled: true), state: .pressed)
                == A(fill: .accentPressed, foreground: .onAccent))
        #expect(
            SendStopButtons.appearance(.stop, state: .normal)
                == A(fill: .overlay, outline: .borderStrong, foreground: .text))
    }

    @Test("the effort menu lists the levels given; queued rows take back what the host queued")
    func effortAndQueue() {
        let menu = EffortPicker.menu(current: .low, price: "p", choices: [nil, .low, .high]) { _ in
        }
        let names = menu.compactMap { entry -> String? in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(names == ["Default", "Low", "High"])
        var taken: [Int] = []
        let rows = QueuedRows(
            rows: [ComposerQueuedRow(id: 9, text: "Then run clippy")],
            takeBack: { taken.append($0) })
        #expect(ImageRenderer(content: rows.frame(width: 600)).nsImage != nil)
        rows.takeBack?(9)
        #expect(taken == [9])
    }

    @Test("the diff view uses one number column below 560, and shows 200 of more than 400 lines")
    func diffRules() {
        #expect(DiffView.usesOneColumn(width: 559))
        #expect(!DiffView.usesOneColumn(width: 560))
        let rows = (0..<401).map { DiffRow(id: $0, kind: .context, old: $0, new: $0, text: "") }
        #expect(DiffView.shown(rows, showAll: false).count == 200)
        #expect(DiffView.shown(rows, showAll: true).count == 401)
        #expect(DiffView.shown(Array(rows.prefix(400)), showAll: false).count == 400)
        let parsed = DiffNumbering.rows(DiffNumbering.parse(unified: DockTestFixtures.unified))
        let d = DiffView.descriptor(path: "src/lexer.rs", rows: parsed)
        #expect(d.role == .textArea && d.name == "Diff of src/lexer.rs")
        #expect(d.value.contains("removed:         let tok = self.next()?;"))
        #expect(d.value.contains("added:         let tok = self.scan()?;"))
    }

    @Test("the dock is as wide as the transcript's column")
    func column() {
        #expect(DockColumn.width(in: 1200) == 760)
        #expect(DockColumn.width(in: 700) == 652)
        #expect(DockColumn.width(in: 500) == 468)
    }

    @Test("the model's limits are the token file's")
    func limits() {
        #expect(ComposerModel.historyLimit == Tokens.Limits.composerHistory)
        #expect(ComposerModel.mentionLimit == Tokens.Limits.mentionsPerDrop)
        #expect(ComposerModel.fileDebounce == .milliseconds(Tokens.Motion.completionDebounceMs))
        #expect(Tokens.Layout.completionRows == 8)
    }

    @Test("descriptors of the plan shelf, the meter and the session scopes menu")
    func descriptors() throws {
        let todos = [
            Todo(text: "Find it", status: .done), Todo(text: "Test it", status: .done),
            Todo(text: "Plan it", status: .done), Todo(text: "Fix it", status: .inProgress),
            Todo(text: "Ship it", status: .pending),
        ]
        let shelf = try #require(PlanShelf.of(todos))
        #expect(shelf.line == "Step 4 of 5 · Fix it" && shelf.progress == "3 done")
        #expect(
            PlanStrip.descriptor(shelf)
                == A11yDescriptor(.button, A11y.plan, value: "Step 4 of 5: Fix it. 3 done"))
        let done = try #require(PlanShelf.of(todos.map { Todo(text: $0.text, status: .done) }))
        #expect(done.line == "All 5 steps done" && done.status == .done)
        #expect(PlanShelf.of([]) == nil)
        var meter = ContextMeter()
        meter.window = 64_000
        meter.used = 18_200
        let reading = ContextMeterReading.of(meter, local: false, autoCompact: true)
        #expect(ContextMeterView.descriptor(reading).name == A11y.context)
        #expect(
            ContextMeterView.descriptor(reading).value == "28 percent used, 18.2K of 64K tokens")
        #expect(ContextMeterView.fill(.warning) == .meterWarn)
        #expect(ContextMeterView.alert(.critical) == .error && ContextMeterView.alert(.ok) == nil)
        let scopes = ApprovalScopes(
            PendingView.Approval(
                id: 1, title: "bash cargo test", kind: .execute, previewKind: .command,
                suggestedRule: "bash(cargo test*)", scopes: [.once, .rule, .tool, .project],
                rules: ["bash(cargo test*)"]))
        let titles = SessionScopeButton.menu(scopes, projectRules: true) { _ in }.compactMap {
            entry in
            if case .item(let item) = entry { return item.title }
            return nil
        }
        #expect(
            titles == [
                "This pattern: bash(cargo test*)", "Every bash command, this session",
                "This pattern, for this project · saved to .low/settings.toml",
            ])
        #expect(SessionScopeButton.menu(scopes, projectRules: false) { _ in }.count == 2)
        // Allow everything is last, under a separator (3.1.3).
        let modes = ModePicker.menu(
            current: .ask, autoAllowed: true, offered: PermissionMode.ladder
        ) { _ in }
        let titles2 = modes.map { entry -> String in
            switch entry {
            case .item(let item): item.title
            case .separator: "---"
            default: ""
            }
        }
        #expect(
            titles2 == ["Plan", "Ask", "Accept edits", "Auto", "---", "Allow everything", ""])
        // Neutral chips; the dot says the state (5.17).
        #expect(PermissionMode.ladder.allSatisfy { ModePicker.tone($0) == .normal })
    }

    /// The edit card of the workspace capture: "Allow once", "Allow edits in tests/ for this
    /// session" with its menu, "Deny…" and "Stop turn".
    private static let parserEdit = PendingView.Approval(
        id: 1, title: "edit tests/parser.rs", kind: .edit, previewKind: .diff,
        preview: DiffNumbering.parse(unified: DockTestFixtures.unified),
        suggestedRule: "edit(tests/*)", scopes: [.once, .rule, .tool, .project],
        rules: ["edit(tests/*)"])

    /// Bug C3/A3: at 430 "Deny…" was off the card. The buttons flow onto as many rows as
    /// they need, Stop turn at the right of the last; the scope button is cut in its middle,
    /// never under 160; nothing leaves the card.
    @Test("the approval card's buttons flow onto more rows at 430, none cut off")
    func approvalButtonsFlowAt430() throws {
        let look = Look()
        let model = ApprovalsModel(session: "s1", client: FakeHost(), env: .testing())
        model.reset(
            state(
                Status(busy: true, phase: .waiting, model: "local/m"),
                pending: [.approval(Self.parserEdit)]))
        func natural(_ view: some View) -> CGFloat {
            ceil(NSHostingView(rootView: view.look(look)).fittingSize.width)
        }
        let widths = [
            natural(LowButton("Allow once", variant: .primary, keycap: .allowOnce) {}),
            natural(SessionScopeButton(approval: Self.parserEdit, model: model)),
            natural(LowButton("Deny…") {}),
            natural(StopTurnButton {}),
        ]
        #expect(widths.allSatisfy { $0 > 40 })
        let items = widths.enumerated().map {
            ActionsLayout.Item(width: $0.element, min: $0.offset == 1 ? 160 : nil)
        }
        for card in [430.0, 360, 300, 760] as [CGFloat] {
            let inner = card - 2 * Tokens.Space.sp12
            let spots = ActionsLayout.flow(items, width: inner, spacing: Tokens.Space.sp8)
            #expect(spots.count == 4)
            for (i, spot) in spots.enumerated() {
                // Inside the card, never cut but to the row's width, the scope not under 160.
                #expect(spot.x >= 0 && spot.x + spot.width <= inner + 0.5, "\(card) \(i)")
                #expect(spot.width == min(widths[i], max(i == 1 ? 160 : 0, inner)))
            }
            for (a, b) in zip(spots, spots.dropFirst()) where a.row == b.row {
                #expect(a.x + a.width + Tokens.Space.sp8 <= b.x + 0.5, "\(card) overlap")
            }
            // Stop turn at the right of the last row.
            let stop = try #require(spots.last)
            #expect(abs(stop.x + stop.width - inner) < 0.5)
        }
        let at430 = ActionsLayout.flow(items, width: 430 - 24, spacing: Tokens.Space.sp8)
        #expect(at430.last!.row >= 1, "at 430 the buttons take more than one row")
        #expect(ActionsLayout.flow(items, width: 736, spacing: Tokens.Space.sp8).last!.row == 0)
        // The actions grow by the rows they need, rather than pushing a button out.
        func height(_ width: CGFloat) -> CGFloat {
            let actions = ApprovalActions(stop: StopTurnButton {}) {
                LowButton("Allow once", variant: .primary, keycap: .allowOnce) {}
                SessionScopeButton(approval: Self.parserEdit, model: model)
                LowButton("Deny…") {}
            }
            return hosted(actions.look(look), width: width).fittingSize.height
        }
        let rows430 = CGFloat(at430.last!.row + 1)
        #expect(abs(height(430 - 24) - rows430 * look.scaled(48)) < 1)
        #expect(abs(height(736) - look.scaled(48)) < 1)
        // The whole card renders there.
        #expect(renders(ApprovalsView(model: model), look, width: 430))
    }

    /// With `LOW_DOCK_OUT` set to a folder, writes the dock's views as PNG there, drawn by
    /// AppKit so that the composer's text shows, for review against the mockups.
    @Test("snapshots for review")
    func snapshots() async throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_DOCK_OUT"], !out.isEmpty else {
            return
        }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let session = try await waitingSession()
        func write(_ name: String, _ view: some View, width: CGFloat = 820) throws {
            for theme in ["low-dark", "low-light"] {
                let look = try #require(Look(theme: theme))
                let page = view.look(look).padding(.vertical, 12).background(
                    look.color(.background))
                let host = hosted(page, width: width)
                let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                host.cacheDisplay(in: host.bounds, to: rep)
                let data = try #require(rep.representation(using: .png, properties: [:]))
                try data.write(to: folder.appendingPathComponent("\(name)-\(theme).png"))
            }
        }
        try write(
            "dock",
            VStack(spacing: 0) {
                ApprovalsView(model: session.approvals).padding(.horizontal, 54)
                Spacer().frame(height: 12)
                ComposerView(model: session.composer)
                StatusBarView(model: session.status)
            })
        let idle = ComposerModel(
            session: "s1", client: FakeHost(), env: .testing(hello: try hello()))
        idle.reset(state(Status(model: "local/granite-4.2-3b", reasoning: .medium)))
        DockTestFixtures.type("/m", into: idle)
        try write(
            "completion",
            VStack(spacing: 0) {
                Spacer().frame(height: 280); ComposerView(model: idle)
            })
        for (i, pending) in DockTestFixtures.cards.enumerated() {
            let model = ApprovalsModel(session: "s1", client: FakeHost(), env: .testing())
            model.reset(
                state(
                    Status(busy: true, phase: .waiting, model: "local/m"),
                    pending: [pending, pending]))
            try write("card-\(i)", ApprovalsView(model: model).padding(.horizontal, 24), width: 720)
            try write(
                "card-\(i)-narrow", ApprovalsView(model: model).padding(.horizontal, 24), width: 500
            )
        }
        for (i, status) in DockTestFixtures.phases.enumerated() {
            let model = StatusModel(session: "s1", client: FakeHost(), env: .testing())
            model.reset(state(status))
            try write("status-\(i)", StatusBarView(model: model))
        }
        let deny = ApprovalsModel(session: "s1", client: FakeHost(), env: .testing())
        deny.reset(
            state(
                Status(busy: true, phase: .waiting, model: "local/m"),
                pending: [DockTestFixtures.cards[1]]))
        deny.openDenyForm()
        deny.denyNote = "Don't commit; I'll review the change first."
        try write("deny", ApprovalsView(model: deny).padding(.horizontal, 24), width: 720)
        let client = FakeHost()
        client.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let queued = ComposerModel(session: "s1", client: client, env: .testing(hello: try hello()))
        queued.reset(
            state(
                Status(busy: true, phase: .writing, model: "local/m"),
                todos: [
                    Todo(text: "Fix it", status: .done), Todo(text: "Ship it", status: .pending),
                ]))
        for text in ["and then run the tests", "second", "third", "fourth"] {
            DockTestFixtures.type(text, into: queued)
            try await queued.send()
        }
        try write("queued", ComposerView(model: queued))
        let popover = StatusModel(session: "s1", client: FakeHost(), env: .testing())
        var meter = ContextMeter()
        meter.window = 64_000
        meter.used = 18_200
        meter.free = 37_800
        meter.reservedOutput = 8000
        meter.warnAt = 44_800
        meter.compactAt = 57_600
        meter.readTps = 118
        meter.fullRereadSecs = 150
        meter.cachedPrefix = 17_900
        meter.epoch = 2
        meter.by.toolResults = 9100
        meter.by.assistant = 3900
        meter.by.tools = 2200
        meter.by.system = 1600
        meter.by.memory = 900
        meter.by.user = 500
        popover.reset(state(Status(model: "local/m", meter: meter)))
        try write("popover", PopoverShell { ContextPopover(model: popover) {} }, width: 360)
        try write(
            "diff-two", DiffView(unified: DockTestFixtures.unified).padding(.horizontal, 24),
            width: 600)
        try write(
            "diff-one", DiffView(unified: DockTestFixtures.unified).padding(.horizontal, 24),
            width: 400)
    }
}

/// Sample cards, phases and a diff for the dock's views.
@MainActor
enum DockTestFixtures {
    static func type(_ text: String, into composer: ComposerModel) {
        composer.edited(text, caret: text.utf16.count)
    }

    static let unified = """
        --- a/src/lexer.rs
        +++ b/src/lexer.rs
        @@ -40,4 +40,4 @@ impl Lexer {
             pub fn peek(&mut self) -> Option<&Token> {
        -        let tok = self.next()?;
        +        let tok = self.scan()?;
        +        self.peeked = Some(tok);
                 Some(tok)
        @@ -118 +119 @@ fn tokens_after_comment() {
        -a
        +b
        \\ No newline at end of file

        """

    static let cards: [PendingView] = [
        .approval(
            PendingView.Approval(
                id: 1, title: "edit src/parse.rs", kind: .edit, previewKind: .diff,
                preview: DiffNumbering.parse(unified: unified), suggestedRule: "edit(src/**)")),
        .approval(
            PendingView.Approval(
                id: 4, title: "bash git commit -am \"Allow leading zeros\" && git push --force",
                kind: .execute, previewKind: .command,
                preview: [
                    DiffLine(.ctx, "git commit -am \"Allow leading zeros\" && git push --force")
                ],
                risk: ["force-pushes git history"])),
        .approval(
            PendingView.Approval(
                id: 5, title: "plan", kind: .meta, previewKind: .text,
                preview: [
                    DiffLine(.ctx, "1. Find why number() rejects leading zeros"),
                    DiffLine(.ctx, "2. Drop the check and run the tests"),
                ])),
        .ask(
            PendingView.Ask(
                id: 2, question: "Run the whole test suite, or only the parser tests?",
                options: ["All tests", "Only parser tests"])),
    ]

    static var phases: [Status] {
        var turn = TurnStats()
        turn.usage.input = 200
        turn.usage.cacheRead = 7900
        turn.usage.output = 412
        turn.wallMs = 42_000
        var reading = ReadProgressInfo()
        reading.processed = 4100
        reading.total = 8100
        reading.tokPerS = 128
        var meter = ContextMeter()
        meter.window = 64_000
        meter.used = 46_100
        meter.warnAt = 44_800
        meter.compactAt = 57_600
        meter.readTps = 118
        meter.fullRereadSecs = 150
        var stats = SessionStats()
        stats.lastReadTps = 118
        stats.lastGenTps = 12.4
        let now = Int(Date().timeIntervalSince1970 * 1000) - 42_000
        return [
            Status(model: "local/m"),
            Status(model: "local/m", lastTurn: turn),
            Status(
                busy: true, phase: .reading, phaseSinceMs: now, reading: reading, model: "local/m"),
            Status(
                busy: true, phase: .thinking, phaseSinceMs: now, model: "anthropic/claude-sonnet-5"),
            Status(
                busy: true, phase: .tool, phaseLabel: "bash cargo test parser", phaseSinceMs: now,
                model: "local/m"),
            Status(
                busy: true, phase: .waiting, phaseSinceMs: now, model: "local/m", meter: meter,
                stats: stats),
        ]
    }
}
