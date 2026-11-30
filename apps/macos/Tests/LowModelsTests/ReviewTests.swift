import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The Review and Plan tabs' models (plan-frontier 5.2): the words against
/// `tests/fixtures/ui/review-message.json`, hunks and their keys, Keep, `revert_hunks`
/// with the `rev` the hunk was shown with, line comments and the message they send, opening
/// a file with `[app] editor`, the keys' moves, and plan edits sent as `edit_todos`.
@MainActor
@Suite("Review and Plan")
struct ReviewTests {
    let id: SessionID = "20261129-1012-n4r8kt"
    let lexer = ChangedFile(path: "src/lexer.rs", added: 4, removed: 1, edits: 2)
    let peek = ChangedFile(path: "tests/lexer_peek.rs", created: true, added: 24, removed: 0)

    static var fixture: JSONValue {
        get throws {
            let url = Fixture.directory.deletingLastPathComponent()
                .appendingPathComponent("ui/review-message.json")
            return try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: url))
        }
    }

    /// The diff of `review.jsonl`: two hunks of src/lexer.rs, rev 5f1c2a9e07b3d468.
    nonisolated static let lexerDiff = Diff(
        path: "src/lexer.rs",
        lines: [
            DiffLine(.meta, "--- a/src/lexer.rs"), DiffLine(.meta, "+++ b/src/lexer.rs"),
            DiffLine(.hunk, "@@ -40,8 +40,8 @@ impl Lexer {"),
            DiffLine(.ctx, "    /// Look at the next token.", o: 40, n: 40),
            DiffLine(.ctx, "    pub fn peek(&mut self) -> Option<&Token> {", o: 41, n: 41),
            DiffLine(.ctx, "        if self.buf.is_empty() {", o: 42, n: 42),
            DiffLine(.del, "            let tok = self.next()?;", o: 43),
            DiffLine(.add, "            let tok = self.scan()?;", n: 43),
            DiffLine(.ctx, "            self.buf.push_back(tok);", o: 44, n: 44),
            DiffLine(.ctx, "        }", o: 45, n: 45),
            DiffLine(.ctx, "        self.buf.front()", o: 46, n: 46),
            DiffLine(.ctx, "    }", o: 47, n: 47),
            DiffLine(.hunk, "@@ -58,6 +58,9 @@ impl Lexer {"),
            DiffLine(.ctx, "    fn next_token(&mut self) -> Option<Token> {", o: 58, n: 58),
            DiffLine(.ctx, "        self.skip_whitespace();", o: 59, n: 59),
            DiffLine(.add, "        if self.at_comment() {", n: 60),
            DiffLine(.add, "            return self.comment();", n: 61),
            DiffLine(.add, "        }", n: 62),
            DiffLine(.ctx, "        self.scan()", o: 60, n: 63),
            DiffLine(.ctx, "    }", o: 61, n: 64),
        ], rev: "5f1c2a9e07b3d468")

    private func scripted() -> FakeHost {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        host.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        host.on(RPC.SessionDiff.self) { q in
            q.path == "src/lexer.rs"
                ? ReviewTests.lexerDiff
                : Diff(
                    path: q.path,
                    lines: [DiffLine(.hunk, "@@ -0,0 +1,2 @@"), DiffLine(.add, "a", n: 1)],
                    rev: "absent")
        }
        return host
    }

    private func session(
        _ host: FakeHost, busy: Bool = false, todos: [Todo] = [], env: AppEnvironment? = nil
    ) async throws -> SessionModel {
        let state = SessionState(
            id: id, cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [],
            status: Status(busy: busy, model: "local/m"), todos: todos, changes: [lexer, peek])
        host.reply(RPC.SessionAttach.self, with: state)
        let model = SessionModel(id: id, client: host, env: env ?? .testing())
        try await model.attach()
        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        model.inspector.appeared()
        await model.inspector.settle()
        return model
    }

    private func ops(_ host: FakeHost) throws -> [Op] {
        try host.params(of: "session.op").map { try #require($0["op"]).decode(Op.self) }
    }

    // MARK: The words

    @Test("the message, hunk keys, summaries and send labels are the fixture's")
    func words() throws {
        let doc = try Self.fixture
        for case .array(let cases) in [doc["messages"]] {
            for c in cases {
                var comments: [ReviewComment] = []
                for case .array(let list) in [c["comments"]] {
                    for v in list {
                        comments.append(
                            ReviewComment(
                                path: v["path"]?.stringValue ?? "",
                                line: v["line"]?.intValue ?? 0,
                                end: v["end"]?.intValue,
                                side: v["side"]?.stringValue == "old" ? .old : .new,
                                code: v["code"]?.stringValue ?? "",
                                text: v["text"]?.stringValue ?? ""))
                    }
                }
                #expect(
                    ReviewWords.message(comments) == c["message"]?.stringValue,
                    "\(c["name"]?.stringValue ?? "")")
            }
        }
        var keys = 0
        for case .array(let cases) in [doc["hunk_keys"]] {
            for c in cases {
                var body: [String] = []
                for case .array(let lines) in [c["body"]] {
                    body = lines.compactMap(\.stringValue)
                }
                #expect(ReviewWords.hunkKey(body) == c["key"]?.stringValue)
                keys += 1
            }
        }
        #expect(keys == 3)
        for case .array(let cases) in [doc["summaries"]] {
            for c in cases {
                let n = { (k: String) in c[k]?.intValue ?? -1 }
                #expect(
                    ReviewWords.summary(kept: n("kept"), hunks: n("hunks"), comments: n("comments"))
                        == c["text"]?.stringValue)
            }
        }
        for case .array(let cases) in [doc["send_labels"]] {
            for c in cases {
                #expect(
                    ReviewWords.sendLabel(c["comments"]?.intValue ?? 0)
                        == c["text"]?.stringValue)
            }
        }
        #expect(ReviewWords.quote("  ") == "")
        #expect(ReviewComment(path: "a", line: 3, end: 3).place == "a:3")
    }

    @Test("a diff's hunks: positions, keys, labels and ranges")
    func hunks() throws {
        let file = ReviewFile(Self.lexerDiff)
        #expect(file.rev == "5f1c2a9e07b3d468" && !file.isBinary)
        #expect(file.hunks.map(\.index) == [0, 1])
        #expect(
            file.hunks.map(\.label) == [
                "impl Lexer \u{00b7} peek", "impl Lexer \u{00b7} next_token",
            ])
        #expect(file.hunks.map(\.range) == ["40\u{2013}47", "58\u{2013}64"])
        #expect(file.hunks.map(\.changedLines) == ["line 43", "lines 60\u{2013}62"])
        // The key is the fixture's for the same body (the first hunk of review-message.json
        // is this one cut to six lines).
        let six = [
            " /// Look at the next token.", " pub fn peek(&mut self) -> Option<&Token> {",
            "     if self.buf.is_empty() {", "-        let tok = self.next()?;",
            "+        let tok = self.scan()?;", "         self.buf.push_back(tok);",
        ]
        #expect(ReviewWords.hunkKey(six) == "8dcacbe20266101b")
        #expect(file.hunks[1].rows(.added).count == 3 && file.hunks[0].rows(.removed).count == 1)
        #expect(ReviewFile.label(header: "@@ -1 +1 @@", rows: [], line: 1) == "line 1")
    }

    // MARK: Keep and Revert

    @Test("Revert on a hunk sends revert_hunks with its position and the rev it was shown with")
    func revertHunk() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        let file = try #require(inspector.files["src/lexer.rs"])
        await inspector.revertHunk("src/lexer.rs", file.hunks[1])
        #expect(
            try ops(host) == [
                .revertHunks(path: "src/lexer.rs", rev: "5f1c2a9e07b3d468", hunks: [1])
            ])
        #expect(inspector.queuedHunks.isEmpty)
        // X on the focused hunk does the same.
        inspector.focus("src/lexer.rs", file.hunks[0])
        let (path, hunk) = try #require(inspector.focused)
        await inspector.revertHunk(path, hunk)
        #expect(
            try ops(host).last
                == .revertHunks(path: "src/lexer.rs", rev: "5f1c2a9e07b3d468", hunks: [0]))
    }

    @Test("during a turn a hunk's revert waits and reads revert queued until the turn ends")
    func revertHunkDuringATurn() async throws {
        let host = scripted()
        let model = try await session(host, busy: true)
        let inspector = model.inspector
        let hunk = try #require(inspector.files["src/lexer.rs"]?.hunks[0])
        await inspector.revertHunk("src/lexer.rs", hunk)
        #expect(inspector.isQueued("src/lexer.rs", hunk))
        // Asked again meanwhile: not sent twice.
        await inspector.revertHunk("src/lexer.rs", hunk)
        #expect(try ops(host).count == 1)
        model.apply(
            SessionUpdate(id: id, seq: 1, status: Status(busy: false, model: "local/m")))
        model.apply(SessionUpdate(id: id, seq: 2, status: Status(busy: false, model: "local/m")))
        #expect(!inspector.isQueued("src/lexer.rs", hunk))
    }

    @Test("Keep folds a hunk, Next hunk to review skips kept ones, N and P move between hunks")
    func keepAndMove() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        inspector.needDiff("tests/lexer_peek.rs")
        await inspector.settle()
        let hunks = try #require(inspector.files["src/lexer.rs"]?.hunks)
        #expect(inspector.loadedHunks.count == 3)
        inspector.toggleKeep("src/lexer.rs", hunks[0])
        #expect(!inspector.isOpen("src/lexer.rs", hunks[0]))
        inspector.toggleOpen("src/lexer.rs", hunks[0])
        #expect(inspector.isOpen("src/lexer.rs", hunks[0]))
        #expect(inspector.reviewSummary == "1 of 3 hunks kept")

        inspector.nextHunkToReview()
        #expect(inspector.focusedHunk == HunkMark(path: "src/lexer.rs", key: hunks[1].key))
        #expect(inspector.scrollRequest?.target == .hunk(inspector.focusedHunk!))
        inspector.toggleKeep("src/lexer.rs", hunks[1])
        inspector.nextHunkToReview()
        #expect(inspector.focusedHunk?.path == "tests/lexer_peek.rs")
        inspector.moveHunk(forward: false)
        #expect(inspector.focusedHunk?.key == hunks[1].key)
        inspector.moveHunk(forward: false)
        inspector.moveHunk(forward: false)
        #expect(inspector.focusedHunk?.key == hunks[0].key)
        inspector.moveFile(forward: true)
        #expect(inspector.selectedPath == "tests/lexer_peek.rs")
        #expect(inspector.scrollRequest?.target == .file("tests/lexer_peek.rs"))

        // Filters: the counts show only added or removed lines; again, all.
        inspector.toggleFilter("src/lexer.rs", .added)
        #expect(inspector.filter(of: "src/lexer.rs") == .added)
        inspector.toggleFilter("src/lexer.rs", .added)
        #expect(inspector.filter(of: "src/lexer.rs") == .all)
        inspector.toggleFolded("src/lexer.rs")
        #expect(inspector.folded == ["src/lexer.rs"])
        inspector.setReviewMode(true)
        #expect(inspector.reviewMode)
    }

    @Test("the totals come from the summary's hunks, not from the diffs loaded")
    func totalsComeFromTheSummary() async throws {
        let files = [
            ChangedFile(path: "src/lexer.rs", added: 18, removed: 4, edits: 1, hunks: 2),
            ChangedFile(
                path: "tests/lexer_peek.rs", created: true, added: 24, removed: 0, hunks: 1),
            ChangedFile(path: "src/old_tokens.rs", added: 0, removed: 86, hunks: 1, deleted: true),
            ChangedFile(path: "assets/logo.png", added: 0, removed: 0, hunks: 0, binary: true),
        ]
        let host = scripted()
        host.reply(
            RPC.SessionAttach.self,
            with: SessionState(
                id: id, cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [],
                status: Status(busy: false, model: "local/m"), changes: files))
        let model = SessionModel(id: id, client: host, env: .testing())
        try await model.attach()
        let inspector = model.inspector
        // Nothing loaded yet: the host's counts.
        #expect(inspector.files.isEmpty)
        #expect(inspector.reviewTotals.kept == 0 && inspector.reviewTotals.hunks == 4)
        #expect(inspector.reviewShort == "0 of 4 kept")
        #expect(inspector.reviewTrack.map(\.kept.count) == [2, 1, 1, 0])
        #expect(FileKind.of(files[2]) == .deleted && FileKind.of(files[3]) == .binary)
        // The first file's diff arrives: still four, one of them kept.
        inspector.appeared()
        await inspector.settle()
        let hunks = try #require(inspector.files["src/lexer.rs"]?.hunks)
        inspector.toggleKeep("src/lexer.rs", hunks[0])
        #expect(inspector.reviewShort == "1 of 4 kept")
        #expect(inspector.keptCount("src/lexer.rs") == 1 && inspector.hunkCount(files[0]) == 2)
        #expect(!inspector.reviewDone)
        // "Keep all" keeps the files not loaded as soon as they load.
        inspector.toggleKeepAll()
        await inspector.settle()
        #expect(inspector.reviewDone && inspector.reviewShort.hasPrefix("All "))

        // An older host sends no counts: the files until a diff comes.
        let old = files.map {
            ChangedFile(path: $0.path, created: $0.created, added: $0.added, removed: $0.removed)
        }
        let quiet = scripted()
        quiet.reply(
            RPC.SessionAttach.self,
            with: SessionState(
                id: id, cwd: "/", totalCells: 0, cells: [],
                status: Status(busy: false, model: "local/m"), changes: old))
        let other = SessionModel(id: id, client: quiet, env: .testing())
        try await other.attach()
        #expect(other.inspector.reviewTotals.hunks == nil)
        #expect(other.inspector.reviewShort == "4 files")
    }

    @Test("Down and Up move the line cursor through open hunks; Esc clears it")
    func lineCursor() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        let hunks = try #require(inspector.files["src/lexer.rs"]?.hunks)
        inspector.moveLine(forward: true, extend: false)
        #expect(inspector.focusedHunk?.key == hunks[0].key)
        #expect(inspector.lineSelection?.end == hunks[0].rows[0].id)
        inspector.moveLine(forward: true, extend: true)
        #expect(inspector.lineSelection?.rows == hunks[0].rows[0].id...hunks[0].rows[1].id)
        for _ in 0..<hunks[0].rows.count { inspector.moveLine(forward: true, extend: false) }
        #expect(inspector.focusedHunk?.key == hunks[1].key)
        #expect(inspector.scrollRequest?.target == .hunk(inspector.focusedHunk!))
        #expect(inspector.clearLineSelection() && inspector.lineSelection == nil)
        #expect(!inspector.clearLineSelection())
        // Fold kept, expand all, the file list.
        inspector.toggleKeep("src/lexer.rs", hunks[0])
        inspector.expandAll()
        #expect(inspector.isOpen("src/lexer.rs", hunks[0]))
        inspector.foldKept()
        #expect(!inspector.isOpen("src/lexer.rs", hunks[0]))
        inspector.showFileList()
        #expect(inspector.scrollRequest?.target == .index)
        inspector.goToFile("src/lexer.rs")
        #expect(inspector.focusedHunk?.key == hunks[1].key)
    }

    // MARK: Comments

    @Test("a comment on a line, sent: the one message is the fixture's, and the drafts go")
    func comments() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        let hunk = try #require(inspector.files["src/lexer.rs"]?.hunks[0])
        // A click on the added line, then C.
        let added = try #require(hunk.rows.first { $0.kind == .added })
        inspector.selectLine("src/lexer.rs", hunk, added, extend: false)
        #expect(inspector.isSelected("src/lexer.rs", hunk, added))
        inspector.commentOnSelection()
        #expect(inspector.composing?.place == "src/lexer.rs:43")
        inspector.setCommentText("use peek_token here; scan() consumes whitespace")
        inspector.saveComment()
        #expect(inspector.drafts.count == 1 && inspector.composing == nil)
        #expect(inspector.reviewSummary == "No hunks kept \u{00b7} 1 comment")

        let doc = try Self.fixture
        var want = ""
        for case .array(let cases) in [doc["messages"]] {
            want = cases.first?["message"]?.stringValue ?? ""
        }
        #expect(inspector.commentMessage == want)
        await inspector.sendComments()
        #expect(host.params(of: "session.send").map { $0["text"] } == [.string(want)])
        #expect(inspector.drafts.isEmpty)
    }

    @Test("Shift-click selects a range; removed lines are named by their old numbers")
    func commentRanges() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        let hunk = try #require(inspector.files["src/lexer.rs"]?.hunks[0])
        inspector.selectLine("src/lexer.rs", hunk, hunk.rows[0], extend: false)
        inspector.selectLine("src/lexer.rs", hunk, hunk.rows[7], extend: true)
        inspector.commentOnSelection()
        #expect(inspector.composing?.place == "src/lexer.rs:40-46")
        inspector.setCommentText("split this into peek and advance")
        inspector.saveComment()
        let removed = try #require(hunk.rows.first { $0.kind == .removed })
        inspector.selectLine("src/lexer.rs", hunk, removed, extend: false)
        inspector.commentOnSelection()
        #expect(inspector.composing?.place == "src/lexer.rs:43 (removed)")
        inspector.setCommentText("why was this wrong?")
        inspector.saveComment()
        // A comment on the other file sorts after, though written first.
        inspector.beginComment("tests/lexer_peek.rs", line: 1, code: "a")
        inspector.setCommentText("ok")
        inspector.saveComment()
        inspector.beginComment("src/lexer.rs", line: 60, code: "if self.at_comment() {")
        inspector.setCommentText("  ")
        inspector.saveComment()
        #expect(
            inspector.drafts.map(\.place) == [
                "src/lexer.rs:40-46", "src/lexer.rs:43 (removed)", "tests/lexer_peek.rs:1",
            ])
        // Opened again at its place, the draft comes with its words; the close drops it.
        inspector.beginComment("src/lexer.rs", line: 43, side: .old, code: "")
        #expect(inspector.composing?.text == "why was this wrong?")
        inspector.discardComment()
        #expect(inspector.drafts.count == 3)
        inspector.dropComment(inspector.drafts[1])
        #expect(inspector.drafts.count == 2)
    }

    // MARK: Opening

    @Test("the path opens the file at a line with [app] editor, else the default application")
    func open() async throws {
        let host = scripted()
        host.reply(
            RPC.SettingsGet.self,
            with: Settings(
                file: "/tmp/config.toml", exists: true,
                config: ["app": ["editor": "code -g {path}:{line}"]]))
        let env = AppEnvironment.testing()
        let model = try await session(host, env: env)
        let inspector = model.inspector
        var ran: [[String]] = []
        inspector.runEditor = { program, args in
            ran.append([program] + args)
            return true
        }
        inspector.fileExists = { _ in true }
        await inspector.open("src/lexer.rs", line: 43)
        await inspector.open("src/lexer.rs")
        #expect(
            ran == [
                ["code", "-g", "/Users/demo/code/parsekit/src/lexer.rs:43"],
                ["code", "-g", "/Users/demo/code/parsekit/src/lexer.rs:40"],
            ])
        // An editor that cannot start: the system's default application.
        inspector.runEditor = { _, _ in false }
        await inspector.open("src/lexer.rs")
        let urls = try #require(env.urls as? RecordingURLOpener)
        #expect(urls.opened.map(\.path) == ["/Users/demo/code/parsekit/src/lexer.rs"])
        // A file that is gone: a toast says so, and nothing is started.
        var toasts: [String] = []
        inspector.onToast = { toasts.append($0) }
        inspector.fileExists = { _ in false }
        await inspector.open("src/gone.rs", line: 3)
        #expect(toasts == ["Could not open src/gone.rs: it is not there any more"])
        #expect(urls.opened.count == 1)
        #expect(InspectorModel.editorCommand("  ", path: "/a", line: nil) == nil)
        #expect(
            InspectorModel.editorCommand("vim +{line} {path}", path: "/a", line: nil)?.arguments
                == ["+1", "/a"])
    }

    // MARK: Plan

    @Test("an edited to-do sends edit_todos with the whole list, shown at once")
    func planEdits() async throws {
        let host = scripted()
        let todos = [
            Todo(id: 1, text: "Read the lexer", status: .done),
            Todo(id: 2, text: "Fix peek", status: .inProgress),
            Todo(id: 3, text: "Run the tests", status: .pending),
        ]
        let model = try await session(host, todos: todos)
        let inspector = model.inspector
        await inspector.editPlan(.edit(at: 2, text: "Run the parser tests"))
        #expect(inspector.todos[2].text == "Run the parser tests")
        await inspector.editPlan(.moveUp(at: 2))
        await inspector.editPlan(.add(text: " Update the changelog "))
        await inspector.editPlan(.skip(at: 0))  // already done: nothing sent
        await inspector.editPlan(.remove(at: 0))
        let sent = try ops(host)
        #expect(sent.count == 4)
        #expect(
            sent.first
                == .editTodos([
                    Todo(id: 1, text: "Read the lexer", status: .done),
                    Todo(id: 2, text: "Fix peek", status: .inProgress),
                    Todo(id: 3, text: "Run the parser tests", status: .pending),
                ]))
        #expect(
            sent.last
                == .editTodos([
                    Todo(id: 3, text: "Run the parser tests", status: .pending),
                    Todo(id: 2, text: "Fix peek", status: .inProgress),
                    Todo(text: "Update the changelog", status: .pending),
                ]))
        #expect(!inspector.canEdit(.moveUp(at: 0)) && inspector.canEdit(.moveDown(at: 0)))
        #expect(PlanEdits.apply(inspector.todos, .move(at: 0, to: 2))?.map(\.id) == [2, 0, 3])
        #expect(inspector.planCount == "0 of 3")

        var composed: [String] = []
        inspector.onComment = { composed.append($0) }
        inspector.askToRevisePlan()
        #expect(composed == [InspectorModel.reviseWords])
    }

    @Test("a row's time and calls come from the steps that ran while it was in progress")
    func planActivity() async throws {
        let host = scripted()
        let clock = SteppingClock()
        var env = AppEnvironment.testing()
        env.clock = clock
        let todos = [
            Todo(id: 1, text: "Read", status: .pending), Todo(id: 2, text: "Fix", status: .pending),
        ]
        let model = try await session(host, todos: todos, env: env)
        let inspector = model.inspector
        func tool(_ i: Int) -> CellPatch {
            .put(Cell(index: i, version: 1, kind: .tool, title: "read", text: ""))
        }
        model.apply(
            SessionUpdate(
                id: id, seq: 1,
                todos: [
                    Todo(id: 1, text: "Read", status: .inProgress),
                    Todo(id: 2, text: "Fix", status: .pending),
                ]))
        #expect(inspector.facts(inspector.todos[0]) == "live")
        model.apply(SessionUpdate(id: id, seq: 2, cells: [tool(4), tool(5)]))
        #expect(inspector.facts(inspector.todos[0]) == "live \u{00b7} 2")
        clock.advance(41)
        model.apply(
            SessionUpdate(
                id: id, seq: 3, cells: [tool(5)],
                todos: [
                    Todo(id: 1, text: "Read", status: .done),
                    Todo(id: 2, text: "Fix", status: .inProgress),
                ]))
        #expect(inspector.facts(inspector.todos[0]) == "0:41 \u{00b7} 2")
        #expect(inspector.planActivity[1]?.cell == 4)
        // A click scrolls the session's transcript there (TranscriptRowsTests.reveal).
        #expect(inspector.cell(of: inspector.todos[0]) == 4)
        var shown: [Int] = []
        inspector.onShowCell = { shown.append($0) }
        inspector.showStep(inspector.todos[0])
        #expect(shown == [4])
        #expect(PlanEdits.facts(nil, status: .pending) == "")
        // What the step did, a row a call, and its one line (D2-07).
        #expect(
            inspector.stepRows(inspector.todos[0]).map { "\($0.verb)|\($0.argument)|\($0.cell)" }
                == ["read||4", "read||5"])
        #expect(inspector.stepSummary(inspector.todos[0]) != nil)
        #expect(inspector.planHead.place == "Step 2 of 2")
        #expect(inspector.planHead.progress == "1 done")
        #expect(inspector.planShares.done == 0.5)
        #expect(inspector.planShares.live == 0.5)
    }

    @Test("a step lists its calls, the live one its last three, with a summary of them")
    func planSteps() async throws {
        let host = scripted()
        let todos = [Todo(id: 1, text: "Find the cause", status: .pending)]
        let model = try await session(host, todos: todos)
        let inspector = model.inspector
        model.apply(
            SessionUpdate(
                id: id, seq: 1, todos: [Todo(id: 1, text: "Find the cause", status: .inProgress)]))
        let titles = [
            "read src/lexer.rs:1-80", "grep peek", "read src/token.rs", "edit src/lexer.rs",
        ]
        model.apply(
            SessionUpdate(
                id: id, seq: 2,
                cells: titles.enumerated().map { i, t in
                    .put(Cell(index: 10 + i, version: 1, kind: .tool, title: t, text: ""))
                }))
        let live = inspector.liveRows(inspector.todos[0])
        #expect(live.map(\.cell) == [11, 12, 13])
        #expect(live.map(\.verb) == ["grep", "read", "edit"])
        #expect(inspector.stepRows(inspector.todos[0]).count == 4)
        #expect(inspector.stepSummary(inspector.todos[0])?.hasPrefix("Explored 2 files") == true)
        // A title that streams in later is kept.
        model.apply(
            SessionUpdate(
                id: id, seq: 3,
                cells: [
                    .put(Cell(index: 13, version: 2, kind: .tool, title: "edit src/x.rs", text: ""))
                ]))
        #expect(inspector.stepRows(inspector.todos[0]).last?.argument == "src/x.rs")
        // A click on a call scrolls the transcript there.
        var shown: [Int] = []
        inspector.onShowCell = { shown.append($0) }
        #expect(inspector.showsCells)
        inspector.showCell(12)
        #expect(shown == [12])
    }

    @Test("a session shown again finds what each step did from its todo calls")
    func planFromTheTranscript() {
        let todos = [
            Todo(id: 1, text: "Reproduce the failure", status: .done),
            Todo(id: 2, text: "Find the cause", status: .inProgress),
        ]
        var reading = Cell(index: 3, version: 1, kind: .thinking, title: "", text: "")
        reading.elapsedMs = 1500
        var grep = Cell(index: 2, version: 1, kind: .tool, title: "grep peek", text: "")
        grep.summary = ToolSummary(ok: true, title: "grep peek", tokens: 0, elapsedMs: 2000)
        let cells = [
            Cell(index: 0, version: 1, kind: .user, title: "", text: "Fix it"),
            Cell(
                index: 1, version: 1, kind: .tool, title: "todo",
                text: "[~] Reproduce the failure\n[ ] Find the cause"),
            grep, reading,
            Cell(
                index: 4, version: 1, kind: .tool, title: "todo",
                text: "[x] Reproduce the failure\n[~] Find the cause"),
            Cell(index: 5, version: 1, kind: .tool, title: "read src/lexer.rs", text: ""),
        ]
        let found = PlanEdits.activity(todos, cells: cells)
        #expect(found[1]?.actions == 1)
        #expect(found[1]?.elapsedMs == 3500)
        #expect(found[1]?.cell == 2)
        #expect(found[1]?.calls.map(\.title) == ["grep peek"])
        #expect(found[2]?.calls.map(\.cell) == [5])
        #expect(PlanEdits.facts(found[1], status: .done) == "0:03 \u{00b7} 1")
        #expect(PlanEdits.inProgress("  [~] Find it  ") == "Find it")
        #expect(PlanEdits.inProgress("[ ] nothing") == nil)
    }

    // MARK: D2-18

    @Test("a shown diff that changes says so for 4 s on a one-shot timer, then goes")
    func changedSince() async throws {
        let host = scripted()
        let ticker = ManualTicker()
        let model = try await session(host, env: .testing(ticker: ticker))
        let inspector = model.inspector
        inspector.show(.changes)
        await inspector.settle()
        #expect(inspector.files["src/lexer.rs"] != nil)
        #expect(inspector.changedSince.isEmpty)
        // The file changes again: its new diff differs from the one on screen.
        host.on(RPC.SessionDiff.self) { q in
            var diff = ReviewTests.lexerDiff
            diff.lines.append(DiffLine(.add, "        // more", n: 65))
            return Diff(path: q.path, lines: diff.lines, rev: "aa")
        }
        let changed = ChangedFile(path: "src/lexer.rs", added: 5, removed: 1, edits: 3)
        model.apply(SessionUpdate(id: id, seq: 1, changes: [changed, peek]))
        await inspector.settle()
        #expect(inspector.changedSince == ["src/lexer.rs"])
        // One timer, and nothing else waits on it.
        for _ in 0..<50 where ticker.sleeping == 0 { await Task.yield() }
        #expect(ticker.sleeping == 1)
        ticker.advance(by: .seconds(3))
        await Task.yield()
        #expect(inspector.changedSince == ["src/lexer.rs"])
        ticker.advance(by: .seconds(1))
        for _ in 0..<50 where !inspector.changedSince.isEmpty { await Task.yield() }
        #expect(inspector.changedSince.isEmpty)
        #expect(ticker.sleeping == 0)
        #expect(ReviewWords.changedSince == "Changed since you opened it. Showing the new diff.")
    }

    @Test("changes that arrive while the reader is scrolled away wait behind the pill")
    func changesPill() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        inspector.show(.changes)
        await inspector.settle()
        // At the top, a change is in view: no pill.
        let more = ChangedFile(path: "src/token.rs", added: 2, removed: 0, edits: 1)
        model.apply(SessionUpdate(id: id, seq: 1, changes: [lexer, peek, more]))
        #expect(inspector.unseenChanges.isEmpty)
        inspector.reviewScrolled(away: true)
        let more2 = ChangedFile(path: "src/token.rs", added: 3, removed: 0, edits: 2)
        let other = ChangedFile(path: "README.md", added: 1, removed: 0, edits: 1)
        model.apply(SessionUpdate(id: id, seq: 2, changes: [lexer, peek, more2, other]))
        #expect(inspector.unseenChanges == ["src/token.rs", "README.md"])
        #expect(ReviewWords.changesPill(2) == "2 files changed \u{00b7} Show")
        #expect(ReviewWords.changesPill(1) == "1 file changed \u{00b7} Show")
        // "Show" goes to the first, and the pill goes.
        inspector.showUnseenChanges()
        #expect(inspector.unseenChanges.isEmpty)
        #expect(inspector.selectedPath == "src/token.rs")
        #expect(inspector.scrollRequest?.target == .file("src/token.rs"))
        // Back at the top, what waited is in view.
        model.apply(SessionUpdate(id: id, seq: 3, changes: [lexer, peek, more2]))
        #expect(inspector.unseenChanges.isEmpty)
        let more3 = ChangedFile(path: "src/token.rs", added: 4, removed: 0, edits: 3)
        model.apply(SessionUpdate(id: id, seq: 4, changes: [lexer, peek, more3]))
        #expect(inspector.unseenChanges == ["src/token.rs"])
        inspector.reviewScrolled(away: false)
        #expect(inspector.unseenChanges.isEmpty)
    }

    @Test("while the engine is not connected Keep, Revert and Send do nothing")
    func disconnected() async throws {
        let host = scripted()
        let model = try await session(host)
        let inspector = model.inspector
        inspector.show(.changes)
        await inspector.settle()
        let hunk = try #require(inspector.files["src/lexer.rs"]?.hunks.first)
        inspector.connected = false
        inspector.toggleKeep("src/lexer.rs", hunk)
        inspector.toggleKeepFile("src/lexer.rs")
        inspector.toggleKeepAll()
        #expect(inspector.kept.isEmpty)
        await inspector.revertHunk("src/lexer.rs", hunk)
        inspector.askRevert("src/lexer.rs")
        inspector.askRevertAll()
        #expect(inspector.revert == nil)
        inspector.beginComment("src/lexer.rs", line: 43, code: "let tok = self.scan()?;")
        inspector.setCommentText("why?")
        inspector.saveComment()
        await inspector.sendComments()
        #expect(try ops(host).isEmpty)
        #expect(host.params(of: "session.send").isEmpty)
        #expect(inspector.drafts.count == 1)
        #expect(!ReviewWords.disconnected.isEmpty)
        inspector.connected = true
        inspector.toggleKeep("src/lexer.rs", hunk)
        #expect(inspector.kept.count == 1)
    }
}

/// A wall clock the test moves on.
final class SteppingClock: WallClock, @unchecked Sendable {
    private let lock = NSLock()
    private var date = Date(timeIntervalSince1970: 0)
    func now() -> Date { lock.withLock { date } }
    func advance(_ secs: Double) { lock.withLock { date += secs } }
}
