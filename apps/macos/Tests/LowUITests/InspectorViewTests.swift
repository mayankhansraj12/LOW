import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The inspector's views, rendered with `ImageRenderer` and laid out in a window for every
/// tab and state, and their descriptors against ui-spec 8.3.
@MainActor
@Suite("Inspector views")
struct InspectorViewTests {
    let id: SessionID = "s1"
    let lexer = ChangedFile(path: "src/lexer.rs", added: 18, removed: 4, edits: 2)
    let peek = ChangedFile(path: "tests/lexer_peek.rs", created: true, added: 24, removed: 0)

    /// A diff with two hunks, a note and every kind of line.
    static let lines: [DiffLine] = [
        DiffLine(.meta, "--- a/src/lexer.rs"), DiffLine(.meta, "+++ b/src/lexer.rs"),
        DiffLine(.hunk, "@@ -40,8 +40,10 @@ impl Lexer {"),
        DiffLine(.ctx, "    /// Look at the next token.", o: 40, n: 40),
        DiffLine(.ctx, "    pub fn peek(&mut self) -> Option<&Token> {", o: 41, n: 41),
        DiffLine(.del, "            let tok = self.next()?;", o: 43),
        DiffLine(.add, "            let tok = self.scan()?;", n: 43),
        DiffLine(.ctx, "        }", o: 45, n: 45),
        DiffLine(.hunk, "@@ -71,6 +71,21 @@ impl Lexer {"),
        DiffLine(.add, "    fn scan(&mut self) -> Option<Token> {", n: 73),
        DiffLine(.add, "        self.skip_trivia();", n: 74),
        DiffLine(.meta, "\\ No newline at end of file"),
    ]

    /// An inspector attached to a scripted host: `session.op` answers `{}` and
    /// `session.diff` the diff above.
    private func inspector(
        _ state: SessionState, tab: InspectorTab = .changes, lines: [DiffLine] = lines
    ) async throws -> (FakeHost, SessionModel) {
        let host = FakeHost()
        host.reply(RPC.SessionAttach.self, with: state)
        host.reply(RPC.SessionOp.self, with: Empty())
        host.on(RPC.SessionDiff.self) { q in Diff(path: q.path, lines: lines) }
        let model = SessionModel(id: state.id, client: host, env: .testing())
        try await model.attach()
        model.inspector.show(tab)
        model.inspector.appeared()
        await model.inspector.settle()
        return (host, model)
    }

    private func state(
        changes: [ChangedFile] = [], todos: [Todo] = [], busy: Bool = false,
        model: String = "local/granite-4.2-3b", pins: [Pin]? = nil
    ) -> SessionState {
        var meter = ContextMeter()
        meter.window = 32768
        meter.used = 6120
        meter.reservedOutput = 4096
        meter.free = 22552
        meter.by.system = 2410
        meter.by.tools = 1980
        meter.by.assistant = 998
        meter.cachedPrefix = 5980
        meter.readTps = 412.5
        meter.fullRereadSecs = 14.8
        meter.warnAt = 22937
        meter.compactAt = 29491
        var status = Status(busy: busy, model: model, meter: meter)
        if model.hasPrefix("local/") {
            status.server = ServerStatus(
                model: "granite-4.2-3b", port: 41231, ctx: 32768, ready: true)
            status.stats.lastReadTps = 412.5
            status.stats.lastGenTps = 46.7
        }
        return SessionState(
            id: id, cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [], status: status,
            todos: todos, changes: changes, pins: pins)
    }

    /// The view renders to an image with something drawn on the palette's background.
    private func renders(
        _ view: some View, width: CGFloat = 360, height: CGFloat = 640, look: Look = Look()
    ) -> Bool {
        let renderer = ImageRenderer(
            content: view.frame(width: width, height: height).look(look)
                .background(look.color(.background)))
        renderer.scale = 1
        guard let cg = renderer.cgImage else { return false }
        return cg.width == Int(width) && cg.height == Int(height)
    }

    /// Lays a view out in an offscreen window, as the app would.
    private func hosted(_ view: some View, width: CGFloat = 360, height: CGFloat = 640) -> NSView {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.titled],
            backing: .buffered, defer: true)
        let host = NSHostingView(rootView: view.frame(width: width, height: height))
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return host
    }

    // MARK: Tabs

    @Test("every tab renders, empty and full, in every palette")
    func tabs() async throws {
        let todos = [
            Todo(text: "Find why peek skips a token", status: .done),
            Todo(text: "Use scan in peek and next", status: .inProgress),
            Todo(text: "Run the lexer tests", status: .pending),
        ]
        for tab in InspectorTab.allCases {
            let (_, empty) = try await inspector(state(), tab: tab)
            let (_, full) = try await inspector(
                state(changes: [lexer, peek], todos: todos, pins: [Pin(id: 1, text: "Run fmt")]),
                tab: tab)
            for name in Palette.builtinNames {
                let look = try #require(Look(theme: name))
                #expect(
                    renders(InspectorView(model: empty.inspector), look: look), "\(tab) \(name)")
                #expect(renders(InspectorView(model: full.inspector), look: look), "\(tab) \(name)")
            }
            _ = hosted(InspectorView(model: full.inspector))
            _ = hosted(InspectorView(model: empty.inspector), width: 300)
        }
    }

    @Test("in plan mode, while a plan waits, the Plan tab offers the plan card's approve buttons")
    func planApproval() async throws {
        var plan = state(todos: [Todo(text: "Read the parser", status: .pending)])
        plan.status.mode = .plan
        let (host, model) = try await inspector(plan, tab: .plan)
        #expect(model.inspector.planMode && !PlanPanel.offersApproval(model.approvals))
        let waiting = PendingView.approval(
            PendingView.Approval(
                id: 5, title: "plan", kind: .meta, previewKind: .text,
                preview: [DiffLine(.ctx, "1. Read the parser")]))
        model.apply(SessionUpdate(id: plan.id, seq: 1, pending: [waiting]))
        #expect(PlanPanel.offersApproval(model.approvals))
        #expect(renders(InspectorView(model: model.inspector, approvals: model.approvals)))
        _ = hosted(InspectorView(model: model.inspector, approvals: model.approvals))
        _ = hosted(InspectorView(model: model.inspector, approvals: model.approvals), width: 300)
        // The main button is the plan card's: approve and allow edits for the session.
        model.approvals.perform(.allowSession)
        await model.approvals.settle()
        let op = try #require(host.params(of: "session.op").last?["op"]).decode(Op.self)
        #expect(op == .approval(request: 5, decision: .allowSession))
    }

    @Test(
        "when another session is selected, its inspector comes on screen and the first one leaves")
    func switchingSessions() async throws {
        let (_, a) = try await inspector(state(changes: [lexer]))
        let (_, b) = try await inspector(state(changes: [peek]))
        a.inspector.disappeared()
        b.inspector.disappeared()
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 360, height: 640), styleMask: [.titled],
            backing: .buffered, defer: true)
        let host = NSHostingView(rootView: InspectorView(model: a.inspector))
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        #expect(a.inspector.isShown && !b.inspector.isShown)
        host.rootView = InspectorView(model: b.inspector)
        host.layoutSubtreeIfNeeded()
        #expect(b.inspector.isShown && !a.inspector.isShown)
        #expect(b.inspector.selectedPath == "tests/lexer_peek.rs")
    }

    @Test("the Review tab in its states: loading, failed, binary, cut, queued, kept, commented")
    func changesStates() async throws {
        let (host, model) = try await inspector(state(changes: [lexer, peek], busy: true))
        let inspector = model.inspector
        #expect(inspector.diff.isLoaded)
        let file = try #require(inspector.files["src/lexer.rs"])
        inspector.toggleKeep("src/lexer.rs", file.hunks[0])
        await inspector.revertHunk("src/lexer.rs", file.hunks[1])
        #expect(inspector.isQueued("src/lexer.rs", file.hunks[1]))
        inspector.toggleFilter("src/lexer.rs", .added)
        inspector.beginComment("src/lexer.rs", line: 43, code: "let tok = self.scan()?;")
        inspector.setCommentText("use peek_token here")
        #expect(renders(InspectorView(model: inspector)))
        inspector.saveComment()
        inspector.beginComment("src/lexer.rs", line: 73, code: "fn scan")
        #expect(renders(InspectorView(model: inspector)))
        _ = hosted(InspectorView(model: inspector), width: 640)
        #expect(renders(ReviewModeSheet(model: inspector), width: 1000, height: 640))
        _ = hosted(ReviewModeSheet(model: inspector), width: 1000, height: 640)
        inspector.askRevert("tests/lexer_peek.rs")
        await inspector.confirmRevert()
        #expect(inspector.queuedReverts == ["tests/lexer_peek.rs"])
        #expect(renders(InspectorView(model: inspector)))
        #expect(renders(InspectorView(model: inspector), width: 640))
        _ = hosted(InspectorView(model: inspector), width: 640)

        host.fail("session.diff", .io, "could not read the saved copy")
        inspector.retryDiff()
        #expect(renders(InspectorView(model: inspector)))
        await inspector.settle()
        #expect(inspector.diff == .failed("could not read the saved copy"))
        #expect(renders(InspectorView(model: inspector)))

        let binary = [DiffLine(.meta, "Binary files a/img.png and b/img.png differ")]
        let (_, image) = try await self.inspector(state(changes: [lexer]), lines: binary)
        #expect(renders(InspectorView(model: image.inspector)))

        let long = (1...450).map { DiffLine(.add, "line \($0)", n: $0) }
        let (_, cut) = try await self.inspector(state(changes: [lexer]), lines: long)
        #expect(renders(InspectorView(model: cut.inspector)))
        let rows = DiffRows(long)
        #expect(rows.rows.count == 200 && rows.total == 450 && rows.isCut)
        #expect(rows.showAllLabel == "Show all 450 lines")
        #expect(DiffRows(long, showAll: true).rows.count == 450)
    }

    @Test("the diff view's columns, rows, hunks and spoken lines")
    func diffView() async throws {
        let rows = DiffRows(InspectorViewTests.lines)
        #expect(
            rows.rows.map(\.kind) == [
                .hunk, .context, .context, .removed, .added, .context, .hunk, .added, .added, .note,
            ])
        #expect(rows.rows.last?.text == "No newline at end of file")
        #expect(rows.hunks == [0, 6])
        #expect(InspectorDiffView.gutterWidth(oneColumn: true) == 52)
        #expect(InspectorDiffView.gutterWidth(oneColumn: false) == 80)
        let d = InspectorDiffView.descriptor(path: "src/lexer.rs", rows: rows)
        #expect(d.role == .textArea && d.name == "Diff of src/lexer.rs")
        #expect(d.value.contains("removed:             let tok = self.next()?;"))
        #expect(d.value.contains("added:             let tok = self.scan()?;"))
        let headers = InspectorDiffView.hunkHeaders(rows.rows)
        #expect(headers[4] == "@@ -40,8 +40,10 @@ impl Lexer {")
        #expect(headers[8] == "@@ -71,6 +71,21 @@ impl Lexer {")
        let binary = DiffRows([DiffLine(.meta, "Binary files a/x.png and b/x.png differ")])
        #expect(binary.isBinary && binary.rows.isEmpty)
        #expect(
            InspectorDiffView.descriptor(path: "x.png", rows: binary).value == "Binary file changed"
        )
        let file = ReviewFile(Diff(path: "src/lexer.rs", lines: InspectorViewTests.lines))
        #expect(
            file.hunks.map(\.label) == ["impl Lexer \u{00b7} peek", "impl Lexer \u{00b7} scan"])
        #expect(file.hunks.map(\.range) == ["40\u{2013}45", "71\u{2013}74"])
        #expect(
            InspectorDiffView.descriptor(file.hunks[0], kept: true, queued: false)
                == A11yDescriptor(
                    .group, "Hunk at line 40",
                    value: "impl Lexer \u{00b7} peek, lines 40\u{2013}45, kept"))
        let pairs = SideBySide.pairs(file.hunks[0].rows)
        #expect(pairs.map { [$0.left?.kind, $0.right?.kind] }.count == 4)
        #expect(pairs[2].left?.kind == .removed && pairs[2].right?.kind == .added)
        let (_, model) = try await inspector(state(changes: [lexer]))
        for width in [300.0, 360, 419, 420, 640, 960] {
            let hunk = InspectorDiffView(
                model: model.inspector, path: "src/lexer.rs", hunk: file.hunks[0], width: width,
                sideBySide: width > 900)
            #expect(renders(hunk, width: width, height: 300), "\(width)")
        }
    }

    // MARK: Asking first

    @Test("the revert popover, the Revert all dialog and the context popovers render")
    func prompts() async throws {
        let (_, model) = try await inspector(state(changes: [lexer, peek], busy: true))
        let inspector = model.inspector
        inspector.askRevert("src/lexer.rs")
        #expect(renders(RevertPopover(model: inspector), width: 320, height: 160))
        inspector.askRevert("tests/lexer_peek.rs")
        #expect(renders(RevertPopover(model: inspector), width: 320, height: 160))
        inspector.askRevertAll()
        #expect(renders(RevertAllDialog(model: inspector), width: 440, height: 240))
        _ = hosted(RevertAllDialog(model: inspector), width: 440, height: 240)
        inspector.ask(.compact)
        #expect(renders(ContextPrompt(model: inspector), width: 320, height: 160))
        inspector.ask(.clear)
        #expect(renders(ContextPrompt(model: inspector), width: 320, height: 160))
        // Only the open one draws.
        inspector.cancelRevert()
        #expect(renders(RevertPopover(model: inspector), width: 320, height: 160))
    }

    @Test("the rewind dialog renders while the preview loads, with its files and during a turn")
    func rewindDialog() async throws {
        let (_, model) = try await inspector(state(busy: true))
        let inspector = model.inspector
        await inspector.beginRewind(
            to: 5, message: "The parser test tokens_after_comment fails about one time in ten.")
        #expect(renders(RewindDialog(model: inspector), width: 440, height: 480))
        model.apply(
            SessionUpdate(
                id: id, seq: 1,
                rewindPreview: RewindPreview(to: 5, files: [lexer, peek])))
        #expect(inspector.rewind?.files == [lexer, peek])
        for choice in RewindChoice.allCases {
            inspector.chooseRewind(choice)
            #expect(renders(RewindDialog(model: inspector), width: 440, height: 480), "\(choice)")
        }
        _ = hosted(RewindDialog(model: inspector), width: 440, height: 480)
        model.apply(SessionUpdate(id: id, seq: 2, rewindPreview: RewindPreview(to: 5)))
        #expect(renders(RewindDialog(model: inspector), width: 440, height: 480))
        // Closed: nothing draws, and the sheet is not presented.
        inspector.cancelRewind()
        #expect(renders(Color.clear.rewindDialog(inspector), width: 440, height: 480))
    }

    // MARK: Descriptors

    @Test("the tabs, rows and to-dos say what 8.3 says")
    func descriptors() async throws {
        let todos = [
            Todo(text: "Read", status: .done), Todo(text: "Fix", status: .inProgress),
            Todo(text: "Test", status: .pending),
        ]
        let (_, model) = try await inspector(state(changes: [lexer, peek], todos: todos))
        let tabs = InspectorView.tabs(model.inspector)
        #expect(tabs.map(\.label) == ["Review", "Plan", "Context", "Model"])
        #expect(tabs.map(\.badge) == ["2", "1/3", nil, nil])
        #expect(tabs.map(\.badgeValue) == ["2 files", "1 of 3", nil, nil])
        #expect(tabs.map(\.icon) == [.diff, .plan, .context, .chip])
        let described = TabBar<InspectorTab>.descriptor(
            name: A11y.inspector, tabs: tabs.map { ($0.label, $0.badgeValue) }, selected: 0)
        #expect(described.list == A11yDescriptor(.tabList, "Inspector"))
        #expect(
            described.tabs[0] == A11yDescriptor(.tab, "Review", value: "2 files", state: .selected)
        )

        #expect(
            QueuedFileRow.descriptor(peek, isSelected: false)
                == A11yDescriptor(
                    .row, "tests/lexer_peek.rs",
                    value: "created, 24 added, 0 removed, revert queued"))
        #expect(
            todos.map { TodoRow.descriptor($0) } == [
                A11yDescriptor(.button, "Read", value: "done"),
                A11yDescriptor(.button, "Fix", value: "in progress"),
                A11yDescriptor(.button, "Test", value: "pending"),
            ])
        #expect(
            TodoRow.descriptor(todos[0], facts: "0:41 \u{00b7} 6")
                == A11yDescriptor(.button, "Read", value: "done, 0:41 \u{00b7} 6"))
        #expect(
            ChangesPanel.summaryDescriptor(model.inspector)
                == A11yDescriptor(.button, "Next hunk to review", value: "No hunks kept"))
        #expect(FileHeader.revertName(peek) == "Delete this file")
        #expect(FileHeader.filters(peek).map(\.2) == ["Added lines"])
        #expect(FileHeader.filters(lexer).map(\.2) == ["Added lines", "Removed lines"])
        #expect(TodoRow.style(.inProgress).glyph == .todoProgress)
        #expect(TodoRow.style(.done).textRole == .textMuted)
        #expect(ContextBar.fill(.warning) == .meterWarn)
        #expect(ModelPanel.stateChip("Ready").variant == .ok)
        #expect(ModelPanel.stateChip("Loading").glyph == .halfRing)
    }

    @Test("a running server's memory draws the Model tab's bar, an image named Memory")
    func modelMemory() async throws {
        let (_, model) = try await inspector(state(), tab: .model)
        let inspector = model.inspector
        let memory = MemoryParts(
            weightsMib: 5530, kvMib: 2150, computeMib: 410, budgetMib: 10_854, ctx: 32_768,
            kv: "q8_0")
        inspector.runningServer = { local in
            RunningServer(
                model: local, pid: 7, port: 41231, ctx: 32_768, started: 0, owned: true,
                memory: memory, sessions: [id, "s2"], holder: id, queued: ["s2"])
        }
        let facts = try #require(inspector.modelFacts)
        let parts = try #require(facts.memory)
        #expect(
            FitBar.descriptor(MemoryPlan(parts))
                == A11yDescriptor(
                    .image, "Memory",
                    value:
                        "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7"
                ))
        #expect(facts.detail == "port 41231 · 32.8K context · q8_0 KV cache")
        #expect(facts.waiting == "1 other session is waiting for this model")
        for name in Palette.builtinNames {
            let look = try #require(Look(theme: name))
            #expect(renders(InspectorView(model: inspector), look: look), "\(name)")
        }
        _ = hosted(InspectorView(model: inspector), width: 300)
    }

    /// With `LOW_INSPECTOR_OUT` set to a folder, writes each tab and dialog there as PNG,
    /// drawn by AppKit, for review against the mockups.
    @Test("snapshots for review")
    func snapshots() async throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_INSPECTOR_OUT"], !out.isEmpty
        else { return }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let todos = [
            Todo(text: "Find why peek skips a token after a comment", status: .done),
            Todo(text: "Use scan in peek and next", status: .inProgress),
            Todo(text: "Run the lexer tests", status: .pending),
        ]
        for tab in InspectorTab.allCases {
            let (_, model) = try await inspector(
                state(changes: [lexer, peek], todos: todos, pins: [Pin(id: 1, text: "Run fmt")]),
                tab: tab)
            try png(InspectorView(model: model.inspector), 360, 640)?
                .write(to: folder.appendingPathComponent("inspector-\(tab).png"))
            let (_, empty) = try await inspector(
                state(model: "anthropic/claude-sonnet-5"), tab: tab)
            try png(InspectorView(model: empty.inspector), 360, 640)?
                .write(to: folder.appendingPathComponent("inspector-\(tab)-empty.png"))
        }
        let (_, model) = try await inspector(state(changes: [lexer, peek], busy: true))
        await model.inspector.beginRewind(
            to: 5, message: "The parser test fails about one time in ten.")
        model.apply(
            SessionUpdate(
                id: id, seq: 1, rewindPreview: RewindPreview(to: 5, files: [lexer, peek])))
        try png(RewindDialog(model: model.inspector), 440, 480)?
            .write(to: folder.appendingPathComponent("rewind.png"))
        model.inspector.askRevertAll()
        try png(RevertAllDialog(model: model.inspector), 440, 220)?
            .write(to: folder.appendingPathComponent("revert-all.png"))
        model.inspector.cancelRevert()
        model.inspector.askRevert("tests/lexer_peek.rs")
        try png(RevertPopover(model: model.inspector).padding(12), 320, 120)?
            .write(to: folder.appendingPathComponent("revert-one.png"))
        await model.inspector.confirmRevert()
        if let hunk = model.inspector.files["src/lexer.rs"]?.hunks.first {
            model.inspector.toggleKeep("src/lexer.rs", hunk)
        }
        model.inspector.beginComment("src/lexer.rs", line: 43, code: "let tok = self.scan()?;")
        model.inspector.setCommentText("use peek_token here")
        model.inspector.saveComment()
        try png(InspectorView(model: model.inspector), 640, 640)?
            .write(to: folder.appendingPathComponent("inspector-changes-wide.png"))
        try png(
            InspectorView(model: model.inspector).look(Look(theme: "low-light")!), 360, 640)?
            .write(to: folder.appendingPathComponent("inspector-changes-light.png"))
        try png(ReviewModeSheet(model: model.inspector), 1100, 700)?
            .write(to: folder.appendingPathComponent("review-mode.png"))
    }

    private func png(_ view: some View, _ width: CGFloat, _ height: CGFloat) -> Data? {
        let host = NSHostingView(
            rootView: view.frame(width: width, height: height).background(Look().color(.background))
        )
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.borderless],
            backing: .buffered, defer: false)
        window.contentView = host
        host.frame = NSRect(x: 0, y: 0, width: width, height: height)
        host.layoutSubtreeIfNeeded()
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
        host.cacheDisplay(in: host.bounds, to: rep)
        return rep.representation(using: .png, properties: [:])
    }
}
