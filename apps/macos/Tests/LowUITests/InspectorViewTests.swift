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
        let window = TestWindow(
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
        let window = TestWindow(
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
        #expect(renders(ReviewModeView(model: inspector), width: 1000, height: 640))
        _ = hosted(ReviewModeView(model: inspector), width: 1000, height: 640)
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

        let long = (1...450).map { (i: Int) in DiffLine(.add, "line \(i)", n: i) }
        let (_, cut) = try await self.inspector(state(changes: [lexer]), lines: long)
        #expect(renders(InspectorView(model: cut.inspector)))
        let rows = DiffRows(long)
        #expect(rows.rows.count == 200 && rows.total == 450 && rows.isCut)
        #expect(rows.showAllLabel == "Show all 450 lines")
        #expect(DiffRows(long, showAll: true).rows.count == 450)
    }

    @Test("the diff rows, hunks, labels and spoken lines")
    func diffView() async throws {
        let rows = DiffRows(InspectorViewTests.lines)
        #expect(
            rows.rows.map(\.kind) == [
                .hunk, .context, .context, .removed, .added, .context, .hunk, .added, .added, .note,
            ])
        #expect(rows.rows.last?.text == "No newline at end of file")
        #expect(rows.hunks == [0, 6])
        let file = ReviewFile(Diff(path: "src/lexer.rs", lines: InspectorViewTests.lines))
        #expect(
            file.hunks.map(\.label) == ["impl Lexer \u{00b7} peek", "impl Lexer \u{00b7} scan"])
        #expect(file.hunks.map(\.range) == ["40\u{2013}45", "71\u{2013}74"])
        #expect(file.largestLine == 74 && file.tooLarge == nil)
        let d = ReviewLinesCanvas.descriptor(path: "src/lexer.rs", rows: file.hunks[0].rows)
        #expect(d.role == .textArea && d.name == "Diff of src/lexer.rs")
        #expect(d.value.contains("line 43, removed:             let tok = self.next()?;"))
        #expect(d.value.contains("line 43, added:             let tok = self.scan()?;"))
        #expect(
            ReviewHunkView.descriptor(file.hunks[0], place: (1, 2), kept: true, queued: false)
                == A11yDescriptor(
                    .group, "Hunk at line 40",
                    value: "Hunk 1 of 2, impl Lexer peek, lines 40 to 45, 1 added, 1 removed, kept"
                ))
        let pairs = SplitPairs.pairs(file.hunks[0].rows)
        #expect(pairs.count == 4)
        #expect(pairs[2] == SplitPairs.Pair(left: 2, right: 3))
        let (_, model) = try await inspector(state(changes: [lexer]))
        for width in [300.0, 360, 419, 420, 640, 960] {
            let geometry = ReviewGeometry(
                width: width, prefs: ReviewPrefs(), reviewMode: width > 900)
            let hunk = ReviewHunkView(
                model: model.inspector, path: "src/lexer.rs", hunk: file.hunks[0],
                geometry: geometry, digits: 2, place: (1, 2))
            #expect(renders(hunk, width: width, height: 300), "\(width)")
        }
    }

    /// D2-17: a row's colours are the host's runs when it sent them (`DiffLine.c`), else
    /// the lexer's for a known language, else none.
    @Test("the host's syntax classes colour the rows; the lexer fills in where it sent none")
    func hostClasses() {
        let runs = [DiffRun(2, .keyword), DiffRun(1), DiffRun(4, .type), DiffRun(10, .comment)]
        #expect(
            DiffSyntax.tokens(runs: runs, length: 7)
                == [
                    DiffSyntax.Token(range: 0..<2, cls: .keyword),
                    DiffSyntax.Token(range: 3..<7, cls: .type),
                ])
        let rows = [
            DiffRow(id: 0, kind: .context, old: 1, new: 1, text: "fn Lexer", classes: runs),
            DiffRow(id: 1, kind: .added, new: 2, text: "let x = 1;"),
        ]
        // Rust: the host's for the first row, the lexer's for the second.
        let rust = DiffSyntax.classes(rows, language: DiffSyntax.language("a.rs"))
        #expect(rust?[0].first == DiffSyntax.Token(range: 0..<2, cls: .keyword))
        #expect(rust?[1].first?.cls == .keyword)
        // An unknown language: the host's only.
        let plain = DiffSyntax.classes(rows, language: nil)
        #expect(plain?[0].count == 3 && plain?[1] == [])
        #expect(DiffSyntax.classes([rows[1]], language: nil) == nil)
        // The layout takes them, and paired lines' marks given by id.
        let layout = DiffLayout(
            rows: rows, cols: 40, trim: 0, wrap: true, language: nil, marks: [1: [0..<3]])
        #expect(layout.classes?[0].count == 3)
        #expect(layout.marks == [1: [0..<3]])
        #expect(DiffSyntax.of(.unknown) == nil && DiffSyntax.of(.func) == .func)
    }

    /// The Plan, Context and Model tabs of D2: the Plan tab's steps with their activity,
    /// the Context tab's stacked meter and the Model tab's tiles, in every palette.
    @Test("the D2 tabs render: plan steps with activity, the stacked meter, the stat grid")
    func d2Tabs() async throws {
        let todos = [
            Todo(id: 1, text: "Reproduce the failure", status: .done),
            Todo(id: 2, text: "Find the cause", status: .inProgress),
            Todo(id: 3, text: "Run the whole suite", status: .pending),
        ]
        let (_, model) = try await inspector(state(todos: todos), tab: .plan)
        model.apply(
            SessionUpdate(
                id: id, seq: 1,
                cells: [
                    .put(
                        Cell(
                            index: 7, version: 1, kind: .tool, title: "read src/lexer.rs", text: "")
                    ),
                    .put(Cell(index: 8, version: 1, kind: .tool, title: "grep peek", text: "")),
                ]))
        #expect(model.inspector.liveRows(model.inspector.todos[1]).count == 2)
        for name in Palette.builtinNames {
            let look = try #require(Look(theme: name))
            for tab in [InspectorTab.plan, .context, .model] {
                model.inspector.show(tab)
                #expect(
                    renders(InspectorView(model: model.inspector), look: look), "\(tab) \(name)")
            }
        }
        #expect(ReviewChangesPill.descriptor(2).name == "2 files changed \u{00b7} Show")
        #expect(renders(ReviewChangedSinceRow(), width: 360, height: 24))
        #expect(renders(ReviewChangesPill(count: 1) {}, width: 360, height: 40))
    }

    /// The wireframe's long line and a minified one, at the inspector's widths: every drawn
    /// row fits its code column, and the columns are the plan's.
    @Test("no row is wider than its column at 300, 360, 480 and 640")
    func noRowIsWiderThanItsColumnAt300_360_480_640() async throws {
        let long = [
            DiffLine(.hunk, "@@ -58,10 +58,11 @@ impl Lexer {"),
            DiffLine(.ctx, "        if let Some(tok) = self.buf.pop_front() {", o: 559, n: 559),
            DiffLine(.del, "        self.skip_trivia();", o: 562),
            DiffLine(
                .add,
                "        // scan() skips trivia once, so a comment that ends a chunk is not skipped a second time.",
                n: 562),
            DiffLine(.add, "\tlet x = " + String(repeating: "a.b(c,d);", count: 60), n: 563),
            DiffLine(
                .add,
                "        let \u{7c97}\u{4f53} = \"\u{5e45}\u{5e83}\u{6587}\u{5b57}\u{5e45}\u{5e83}\u{6587}\u{5b57}\u{5e45}\u{5e83}\u{6587}\u{5b57}\u{5e45}\";",
                n: 564),
        ]
        let file = ReviewFile(Diff(path: "src/lexer.rs", lines: long))
        let hunk = try #require(file.hunks.first)
        let look = Look()
        let digits = ReviewLayout.digits(file.largestLine)
        #expect(digits == 3)
        for (width, want) in [(300.0, 34), (360, 42), (480, 59), (640, 77)] {
            let geometry = ReviewGeometry(width: width, prefs: ReviewPrefs())
            let metrics = DiffMetrics(look: look, digits: digits, numbers: geometry.numbers)
            let cols = metrics.cols(width, scale: look.textScale)
            #expect(cols == want, "\(width)")
            #expect(
                cols
                    == ReviewLayout.codeColumns(
                        width: width, digits: digits, numbers: geometry.numbers.columns))
            let trim = geometry.prefs.trimColumns(at: width, lines: hunk.rows.map(\.text))
            #expect(trim == (width < 480 ? 4 : 0), "\(width)")
            let layout = DiffLayout(rows: hunk.rows, cols: cols, trim: trim, wrap: true)
            for v in layout.visual {
                let text = DiffLayout.slice(layout.rows[v.line].text, v.start, v.end)
                let drawn = v.indent + DiffWrap.width(text) + (v.cut ? 1 : 0)
                #expect(drawn <= cols, "\(width): \(text)")
            }
            // The code column ends 8 pt or more before the edge.
            #expect(metrics.codeX + CGFloat(cols) * metrics.advance <= width - 8 + 0.5)
            // A minified line stops at six rows, the last cut.
            let minified = layout.visual.filter { $0.line == 3 }
            #expect(minified.count == Tokens.Limits.wrapMaxRows && minified.last?.cut == true)
        }
        // Wrapping off: one row a line, the widest line the code column's scroll width.
        let off = DiffLayout(rows: hunk.rows, cols: 42, trim: 0, wrap: false)
        #expect(off.visual.count == hunk.rows.count && off.widest > 42)
    }

    @Test("Esc keeps a comment's text as a draft; an empty field just closes; Cancel drops")
    func escKeepsACommentsText() async throws {
        let (_, model) = try await inspector(state(changes: [lexer]))
        let inspector = model.inspector
        inspector.beginComment("src/lexer.rs", line: 43, code: "let tok = self.scan()?;")
        inspector.setCommentText("use peek_token here")
        #expect(renders(InspectorView(model: inspector)))
        inspector.escapeComment()
        #expect(inspector.composing == nil)
        #expect(inspector.drafts.map(\.text) == ["use peek_token here"])
        // Opened again with its words, emptied, Esc: closed, the draft as it was.
        inspector.beginComment("src/lexer.rs", line: 43, code: "let tok = self.scan()?;")
        #expect(inspector.composingText == "use peek_token here")
        inspector.setCommentText("")
        inspector.escapeComment()
        #expect(inspector.drafts.map(\.text) == ["use peek_token here"])
        // Cancel drops what was typed.
        inspector.beginComment("src/lexer.rs", line: 45, code: "}")
        inspector.setCommentText("not this")
        inspector.discardComment()
        #expect(inspector.drafts.count == 1 && inspector.composing == nil)
        #expect(inspector.sendCount == 1)
    }

    @Test("in review mode's split view a one-sided hunk is one column")
    func oneSidedHunksAreOneColumnInSplit() async throws {
        let created = ReviewFile(
            Diff(
                path: "tests/lexer_peek.rs",
                lines: [
                    DiffLine(.hunk, "@@ -0,0 +1,2 @@"),
                    DiffLine(.add, "use parsekit::Lexer;", n: 1),
                    DiffLine(.add, "", n: 2),
                ]))
        let mixed = ReviewFile(Diff(path: "src/lexer.rs", lines: InspectorViewTests.lines))
        let wide = ReviewGeometry(width: 1040, prefs: ReviewPrefs(), reviewMode: true)
        #expect(wide.split)
        #expect(!ReviewGeometry(width: 1040, prefs: ReviewPrefs()).split)
        #expect(!ReviewGeometry(width: 860, prefs: ReviewPrefs(), reviewMode: true).split)
        #expect(
            ReviewGeometry(width: 600, prefs: ReviewPrefs(split: .split), reviewMode: true).split)
        let onlyAdded = try #require(created.hunks.first).rows
        let onlyRemoved = onlyAdded.map { r in
            DiffRow(id: r.id, kind: .removed, old: r.new, text: r.text)
        }
        #expect(!ReviewHunkView.drawsSplit(onlyAdded, geometry: wide, tone: .diff))
        #expect(!ReviewHunkView.drawsSplit(onlyRemoved, geometry: wide, tone: .diff))
        #expect(!ReviewHunkView.drawsSplit(onlyAdded, geometry: wide, tone: .plain))
        #expect(ReviewHunkView.drawsSplit(mixed.hunks[0].rows, geometry: wide, tone: .diff))
        // Pairs: a removed line beside the added one after it; a lone added line alone.
        let pairs = SplitPairs.pairs(mixed.hunks[1].rows)
        #expect(pairs.allSatisfy { $0.left == nil || mixed.hunks[1].rows[$0.left!].kind != .added })
        let (_, model) = try await inspector(state(changes: [lexer, peek]))
        #expect(renders(ReviewModeView(model: model.inspector), width: 1300, height: 640))
        _ = hosted(ReviewModeView(model: model.inspector), width: 1300, height: 640)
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
            todos.map { TodoRow.descriptor($0) } == [
                A11yDescriptor(.button, "Read", value: "done"),
                A11yDescriptor(.button, "Fix", value: "in progress"),
                A11yDescriptor(.button, "Test", value: "pending"),
            ])
        #expect(
            TodoRow.descriptor(todos[0], facts: "0:41 \u{00b7} 6")
                == A11yDescriptor(.button, "Read", value: "done, 0:41 \u{00b7} 6"))
        #expect(
            ReviewTrackButton.descriptor(model.inspector)
                == A11yDescriptor(.button, "Next hunk to review", value: "0 of 2 kept"))
        #expect(
            ReviewIndexRow.descriptor(model.inspector, peek)
                == A11yDescriptor(
                    .row, "tests/lexer_peek.rs",
                    value: "created, 24 added, 0 removed"))
        #expect(ReviewWords.revertLabel(peek) == "Delete this file\u{2026}")
        #expect(ReviewFileHeader.revertWord(peek) == "Delete\u{2026}")
        #expect(ReviewIndexRow.glyph(model.inspector, lexer) == .todoPending)
        #expect(TodoRow.style(.inProgress).glyph == .todoProgress)
        #expect(TodoRow.style(.done).textRole == .textMuted)
        #expect(ContextBar.text(.warning) == .meterWarn && ContextBar.text(.ok) == .text)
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

    /// The Review tab with 78 changed files, every diff loaded, laid out and drawn in a
    /// window: the scroll makes only what is near the screen, so it stays well under the
    /// 300 to 400 ms of the first design. `LOW_PERF=print` prints the times.
    @Test("78 changed files are laid out and drawn without building every row")
    func manyFiles() async throws {
        let files = (0..<78).map { i in
            ChangedFile(path: "src/mod\(i)/file\(i).rs", added: 18, removed: 4, hunks: 2)
        }
        let (_, model) = try await inspector(state(changes: files))
        for file in files { model.inspector.needDiff(file.path) }
        await model.inspector.settle()
        #expect(model.inspector.files.count == 78)
        #expect(model.inspector.reviewShort == "0 of 156 kept")
        let clock = ContinuousClock()
        var host: NSView?
        let first = clock.measure {
            host = hosted(InspectorView(model: model.inspector), width: 360, height: 860)
            if let host, let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
            }
        }
        let again = clock.measure {
            model.inspector.toggleKeep(
                "src/mod0/file0.rs", model.inspector.files["src/mod0/file0.rs"]!.hunks[0])
            host?.layoutSubtreeIfNeeded()
            if let host, let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
            }
        }
        let warm = clock.measure {
            let other = hosted(InspectorView(model: model.inspector), width: 360, height: 860)
            if let rep = other.bitmapImageRepForCachingDisplay(in: other.bounds) {
                other.cacheDisplay(in: other.bounds, to: rep)
            }
        }
        let tab = clock.measure {
            model.inspector.show(.plan)
            host?.layoutSubtreeIfNeeded()
            model.inspector.show(.changes)
            host?.layoutSubtreeIfNeeded()
            if let host, let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
            }
        }
        if ProcessInfo.processInfo.environment["LOW_PERF"] == "print" {
            print("PERF review 78 files: first \(first), keep \(again), warm \(warm), tab \(tab)")
        }
        #expect(first < .milliseconds(1500))
    }

    /// The self-test's `review_open_ms` (L-05): Review opened cold on 30 files and on 78,
    /// to its first frame. `LOW_PERF=print` prints them; the limit (150 ms) is judged by
    /// the self-test on a quiet machine, so this only checks that it measures.
    @Test("the review open probe measures the first frame of 30 and 78 changed files")
    func reviewOpenProbe() async throws {
        let lines = ReviewOpenProbe.lines()
        #expect(lines.filter { $0.k == .hunk }.count == 2)
        #expect(lines.filter { $0.k != .meta && $0.k != .hunk }.allSatisfy { $0.c != nil })
        let cold = await ReviewOpenProbe.measureBoth()
        let thirty = await ReviewOpenProbe.measureBoth()
        let many = await ReviewOpenProbe.measureBoth(files: 78)
        if ProcessInfo.processInfo.environment["LOW_PERF"] == "print" {
            for (name, m) in [("30 cold", cold), ("30", thirty), ("78", many)] {
                print("PERF review_open_ms \(name): first \(Int(m.first)), loaded \(Int(m.loaded))")
            }
        }
        // No bound on `loaded`: in the whole suite the diffs wait their turn on the main
        // actor behind the other suites' views (8 to 17 s seen), which says nothing of
        // Review.
        for m in [cold, thirty, many] {
            #expect(m.first > 0, "first \(m.first), loaded \(m.loaded)")
            #expect(m.first <= m.loaded, "first \(m.first), loaded \(m.loaded)")
        }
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
        if let hunk = model.inspector.files["src/lexer.rs"]?.hunks.last {
            model.inspector.focus("src/lexer.rs", hunk)
        }
        try png(InspectorView(model: model.inspector), 640, 640)?
            .write(to: folder.appendingPathComponent("inspector-changes-wide.png"))
        try png(
            InspectorView(model: model.inspector).look(Look(theme: "low-light")!), 360, 640)?
            .write(to: folder.appendingPathComponent("inspector-changes-light.png"))
        try png(ReviewModeView(model: model.inspector), 1100, 700)?
            .write(to: folder.appendingPathComponent("review-mode.png"))
        model.inspector.expandAll()
        try png(ReviewModeView(model: model.inspector), 1400, 700)?
            .write(to: folder.appendingPathComponent("review-mode-split.png"))
        model.inspector.beginComment("src/lexer.rs", line: 74, code: "self.skip_trivia();")
        model.inspector.setCommentText("Why here?")
        try png(ReviewModeView(model: model.inspector), 1400, 700)?
            .write(to: folder.appendingPathComponent("review-mode-split-editor.png"))
        try png(InspectorView(model: model.inspector), 300, 640)?
            .write(to: folder.appendingPathComponent("inspector-changes-300.png"))
        model.inspector.reviewPrefs.wrap = false
        try png(InspectorView(model: model.inspector), 360, 640)?
            .write(to: folder.appendingPathComponent("inspector-changes-nowrap.png"))
        model.inspector.reviewPrefs.wrap = true
    }

    private func png(_ view: some View, _ width: CGFloat, _ height: CGFloat) -> Data? {
        let host = NSHostingView(
            rootView: view.frame(width: width, height: height).background(Look().color(.background))
        )
        let window = TestWindow(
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

/// The Context tab's files (plan-attachments 7.12).
extension InspectorViewTests {
    @Test("the Context tab lists the chat's files with their tokens and what they cost")
    func contextFiles() async throws {
        let host = FakeHost()
        host.replyAttach()
        let inspector = InspectorModel(session: "s", client: host, env: .testing())
        var meter = ContextMeter()
        meter.window = 200_000
        meter.used = 30_000
        meter.filesBytes = 2_100_000
        let files = [
            FileCard(
                n: 1, handle: "#1.f1", blob: String(repeating: "9f2c", count: 16),
                name: "report.pdf", kind: .pdf, facts: "PDF · 12 pages · as text"),
            FileCard(
                n: 2, handle: "#1.f2", blob: "gone", name: "old.png", kind: .image,
                facts: "640 × 400", state: .removed),
        ]
        inspector.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 1,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "", handle: "#1", files: files)
                ], status: Status(model: "anthropic/claude-opus-5-5", meter: meter)))
        var revealed: [String] = []
        inspector.onReveal = { revealed.append($0) }
        inspector.show(.context)
        inspector.appeared()
        await inspector.settle()
        let list = try #require(inspector.contextFiles)
        #expect(list.rows.map(\.card.name) == ["report.pdf", "old.png"])
        #expect(list.rows[0].tokensText == "1.6K" && list.rows[1].tokens == nil)
        #expect(list.rows[0].spoken == "PDF, 12 pages, sent as text, 1.6K tokens")
        #expect(list.rows[1].facts == "Removed")
        #expect(list.total == "1.6K")
        #expect(
            list.fact == "Sent again with every request: 2.1 MB. Cached input makes repeats cheap.")
        #expect(renders(ContextPanel(model: inspector)))
        inspector.goToMessage(files[0])
        #expect(revealed == ["#1"])
        // A local model says what reading them again takes.
        let local = ContextFiles.of(
            files, plans: nil,
            total: FileTotal(files: 1, tokens: 1, bytes: 1, secs: 72, line: "", fits: true),
            filesBytes: nil, local: true, inputs: nil)
        #expect(local.fact == "Reading them again takes about 1.2 min.")
        #expect(ContextFacts.named(Categories()).last?.name == "Attached files")
    }

    @Test("files of an earlier epoch fold under Earlier files and can be attached again")
    func earlierFiles() async throws {
        let host = FakeHost()
        host.replyAttach()
        let inspector = InspectorModel(session: "s", client: host, env: .testing())
        let old = FileCard(
            n: 1, handle: "#1.f1", blob: String(repeating: "9f2c", count: 16),
            name: "report.pdf", kind: .pdf, facts: "PDF · 12 pages · as text")
        let new = FileCard(
            n: 1, handle: "#3.f1", blob: String(repeating: "7a1b", count: 16),
            name: "chart.png", kind: .image, facts: "1200 × 800")
        inspector.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 4,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "", handle: "#1", files: [old]),
                    Cell(index: 1, version: 1, kind: .assistant, text: "Read it."),
                    Cell(index: 2, version: 1, kind: .divider, text: "context compacted · epoch 1"),
                    Cell(index: 3, version: 1, kind: .user, text: "", handle: "#3", files: [new]),
                ], status: Status(model: "anthropic/claude-opus-5-5", meter: ContextMeter())))
        var again: [String] = []
        inspector.onAttachAgain = { again.append($0.name) }
        inspector.show(.context)
        inspector.appeared()
        await inspector.settle()
        let list = try #require(inspector.contextFiles)
        #expect(list.rows.map(\.card.name) == ["chart.png"])
        #expect(list.earlier.map(\.card.name) == ["report.pdf"])
        #expect(list.earlierLabel == "Earlier files · 1")
        #expect(list.earlier[0].tokensText.isEmpty)
        #expect(renders(ContextPanel(model: inspector)))
        inspector.attachAgain(old)
        #expect(again == ["report.pdf"])
        // Before any compaction every file is this epoch's.
        let all = ContextFiles.of(
            [old, new], plans: nil, total: nil, filesBytes: nil, local: false, inputs: nil)
        #expect(all.earlier.isEmpty && all.rows.count == 2)
    }
}
