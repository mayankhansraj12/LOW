import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The inspector against `FakeHost` (ui-spec 12.4, check M5): the Changes list, diffs,
/// reverts and the reviewed mark; the rewind dialog; the Context and Model tabs.
@MainActor
@Suite("Inspector")
struct InspectorTests {
    let id: SessionID = "s1"
    let lexer = ChangedFile(path: "src/lexer.rs", added: 18, removed: 4, edits: 2)
    let peek = ChangedFile(path: "tests/lexer_peek.rs", created: true, added: 24, removed: 0)

    // MARK: Helpers

    private func state(
        changes: [ChangedFile] = [], busy: Bool = false, model: String = "local/m",
        meter: ContextMeter = ContextMeter()
    ) -> SessionState {
        SessionState(
            id: id, cwd: "/Users/demo/code/parsekit", totalCells: 0, cells: [],
            status: Status(busy: busy, model: model, meter: meter), changes: changes)
    }

    /// A session attached to `host` with `state`, applying what the host emits.
    private func session(_ host: FakeHost, _ state: SessionState, env: AppEnvironment? = nil)
        async throws -> SessionModel
    {
        host.reply(RPC.SessionAttach.self, with: state)
        let model = SessionModel(id: state.id, client: host, env: env ?? .testing())
        try await model.attach()
        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        return model
    }

    /// Answers `session.op` with `{}`, and `session.diff` with a one-hunk diff of the file.
    private func scripted() -> FakeHost {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        host.on(RPC.SessionDiff.self) { q in
            Diff(path: q.path, lines: [DiffLine(.hunk, "@@ -1 +1 @@"), DiffLine(.add, "x", n: 1)])
        }
        return host
    }

    /// The ops sent so far, in order.
    private func ops(_ host: FakeHost) throws -> [Op] {
        try host.params(of: "session.op").map { try #require($0["op"]).decode(Op.self) }
    }

    private func update(_ seq: Int, changes: [ChangedFile]? = nil, busy: Bool? = nil)
        -> SessionUpdate
    {
        SessionUpdate(
            id: id, seq: seq, status: busy.map { Status(busy: $0, model: "local/m") },
            changes: changes)
    }

    // MARK: Changes

    @Test(
        "the Changes list follows `changes`, and the diff of a selected file comes by session.diff")
    func changesFollowTheSession() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_tools_approval"), on: host)
        let sid: SessionID = "20261127-0931-r7c2xd"
        let model = SessionModel(id: sid, client: host, env: .testing())
        try await model.attach()
        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        let inspector = model.inspector
        inspector.appeared()
        #expect(inspector.changes.isEmpty)
        #expect(inspector.changesBadge == nil)
        #expect(host.params(of: "session.diff").isEmpty)

        try await model.composer.send(
            "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        await host.settle()
        try await model.approvals.decide(1, .allowOnce)
        await host.settle()
        #expect(
            inspector.changes == [ChangedFile(path: "src/parse.rs", added: 1, removed: 3, hunks: 1)]
        )
        #expect(inspector.changesBadge == "1" && inspector.changesBadgeValue == "1 file")
        #expect(inspector.changesSummary == "1 file changed")
        #expect(inspector.totals == (1, 3))

        // The Changes tab is on screen, so its first file is selected and its diff asked for.
        await inspector.settle()
        #expect(inspector.selectedPath == "src/parse.rs")
        #expect(
            host.params(of: "session.diff") == [
                ["id": "20261127-0931-r7c2xd", "path": "src/parse.rs"]
            ])
        guard case .loaded(let diff) = inspector.diff else {
            Issue.record("expected the diff, got \(inspector.diff)")
            return
        }
        let rows = DiffRows(diff.lines)
        // The file headers are left out; numbers come from the host's `o` and `n`.
        #expect(rows.rows.first?.kind == .hunk)
        #expect(rows.rows.first?.text == "@@ -40,9 +40,7 @@")
        #expect(rows.rows.map(\.number) == [nil, 40, 41, 42, 43, 44, 45, 43, 44, 45, 46])
        #expect(rows.rows.filter { $0.kind == .removed }.map(\.old) == [43, 44, 45])
        #expect(rows.rows.filter { $0.kind == .added }.map(\.marker) == ["+"])
        #expect(!rows.isBinary && !rows.isCut)
    }

    @Test("the first file is selected when the tab opens, and selecting another asks for its diff")
    func selection() async throws {
        let host = scripted()
        let model = try await session(host, state(changes: [lexer, peek]))
        let inspector = model.inspector
        inspector.show(.plan)
        inspector.appeared()
        #expect(inspector.selectedPath == nil)
        inspector.show(.changes)
        #expect(inspector.selectedPath == "src/lexer.rs")
        #expect(inspector.diff == .loading)
        await inspector.settle()
        #expect(inspector.diff.isLoaded)
        inspector.select("tests/lexer_peek.rs")
        await inspector.settle()
        #expect(
            host.params(of: "session.diff").map { $0["path"] } == [
                "src/lexer.rs", "tests/lexer_peek.rs",
            ])
        guard case .loaded(let diff) = inspector.diff else {
            Issue.record("expected a diff")
            return
        }
        #expect(diff.path == "tests/lexer_peek.rs")
        // A file that is not in the list is not selected.
        inspector.select("README.md")
        #expect(inspector.selectedPath == "tests/lexer_peek.rs")
    }

    @Test("a diff that fails says so and can be asked for again")
    func diffFails() async throws {
        let host = scripted()
        host.fail("session.diff", .io, "could not read the saved copy")
        let model = try await session(host, state(changes: [lexer]))
        model.inspector.appeared()
        await model.inspector.settle()
        #expect(model.inspector.diff == .failed("could not read the saved copy"))
        host.on(RPC.SessionDiff.self) { q in Diff(path: q.path, lines: []) }
        model.inspector.retryDiff()
        await model.inspector.settle()
        #expect(model.inspector.diff == .loaded(Diff(path: "src/lexer.rs", lines: [])))
    }

    @Test(
        "when the shown file changes again its diff is asked for again, the old one shown meanwhile"
    )
    func shownFileChangesAgain() async throws {
        let host = scripted()
        let model = try await session(host, state(changes: [lexer, peek]))
        let inspector = model.inspector
        inspector.appeared()
        await inspector.settle()
        #expect(host.params(of: "session.diff").count == 1)
        // Another file changed: the shown diff stays as it is.
        var peek2 = peek
        peek2.added = 30
        model.apply(update(1, changes: [lexer, peek2]))
        #expect(host.params(of: "session.diff").count == 1)
        // The shown file changed: asked again, and the diff stays on screen until then.
        var lexer2 = lexer
        lexer2.edits = 3
        model.apply(update(2, changes: [lexer2, peek2]))
        #expect(inspector.diff.isLoaded)
        await inspector.settle()
        #expect(host.params(of: "session.diff").count == 2)
        // It was reverted: the next file is selected.
        model.apply(update(3, changes: [peek2]))
        #expect(inspector.selectedPath == "tests/lexer_peek.rs")
        await inspector.settle()
        model.apply(update(4, changes: []))
        #expect(inspector.selectedPath == nil && inspector.diff == .none)
    }

    @Test("an answer for a file no longer selected is dropped")
    func staleDiff() async throws {
        let host = FakeHost()
        host.on(RPC.SessionDiff.self) { q in
            if q.path == "src/lexer.rs" { try await Task.sleep(for: .milliseconds(50)) }
            return Diff(path: q.path, lines: [])
        }
        let model = try await session(host, state(changes: [lexer, peek]))
        model.inspector.appeared()
        model.inspector.select("tests/lexer_peek.rs")
        try await Task.sleep(for: .milliseconds(100))
        await model.inspector.settle()
        #expect(model.inspector.diff == .loaded(Diff(path: "tests/lexer_peek.rs", lines: [])))
    }

    @Test("kept hunks are kept with the window state and go when their text changes")
    func keptMarks() async throws {
        let host = FakeHost()
        host.reply(RPC.SessionOp.self, with: Empty())
        let body = [DiffLine(.hunk, "@@ -1 +1 @@"), DiffLine(.add, "x", n: 1)]
        let changed = [DiffLine(.hunk, "@@ -1 +1 @@"), DiffLine(.add, "y", n: 1)]
        let lines = Lines(body)
        host.on(RPC.SessionDiff.self) { q in Diff(path: q.path, lines: lines.value, rev: "r1") }
        let env = AppEnvironment.testing()
        let model = try await session(host, state(changes: [lexer, peek]), env: env)
        let inspector = model.inspector
        inspector.appeared()
        inspector.needDiff("tests/lexer_peek.rs")
        await inspector.settle()
        let hunk = try #require(inspector.files["src/lexer.rs"]?.hunks.first)
        #expect(inspector.reviewSummary == "No hunks kept")
        inspector.toggleKeep("src/lexer.rs", hunk)
        #expect(inspector.isKept("src/lexer.rs", hunk) && !inspector.isOpen("src/lexer.rs", hunk))
        #expect(inspector.reviewSummary == "1 of 2 hunks kept")
        inspector.toggleKeepFile("tests/lexer_peek.rs")
        #expect(inspector.allKept && inspector.reviewSummary == "All 2 hunks kept")

        // Kept with the window state: another model of the same session reads it.
        let again = InspectorModel(session: id, client: host, env: env)
        #expect(again.kept.count == 2)

        // lexer.rs changes again and its hunk's text with it: its mark goes, peek's stays.
        lines.value = changed
        var lexer2 = lexer
        lexer2.edits = 3
        model.apply(update(1, changes: [lexer2, peek]))
        await inspector.settle()
        #expect(inspector.kept == [HunkMark(path: "tests/lexer_peek.rs", key: hunk.key)])
        let stored = env.defaults.value([HunkMark].self, forKey: InspectorModel.keptKey(id))
        #expect(stored?.map(\.path) == ["tests/lexer_peek.rs"])
        // Keep all, again: none.
        inspector.toggleKeepAll()
        #expect(inspector.allKept)
        inspector.toggleKeepAll()
        #expect(inspector.kept.isEmpty)
    }

    @Test("revert sends revert_file only after the user confirms")
    func revertOne() async throws {
        let host = scripted()
        let model = try await session(host, state(changes: [lexer, peek]))
        let inspector = model.inspector
        inspector.askRevert("src/lexer.rs")
        let ask = try #require(inspector.revert)
        #expect(ask.title == "Revert src/lexer.rs?")
        #expect(
            ask.message == "It goes back to its content before this session. LOW tells the model.")
        #expect(ask.action == "Revert" && !ask.isDeletion)
        #expect(try ops(host).isEmpty)
        inspector.cancelRevert()
        #expect(inspector.revert == nil)
        await inspector.confirmRevert()
        #expect(try ops(host).isEmpty)

        inspector.askRevert("tests/lexer_peek.rs")
        let delete = try #require(inspector.revert)
        #expect(delete.title == "Delete tests/lexer_peek.rs?")
        #expect(delete.message == "This session created it.")
        #expect(delete.action == "Delete file" && delete.isDeletion)
        var toasts: [String] = []
        inspector.onToast = { toasts.append($0) }
        await inspector.confirmRevert()
        #expect(try ops(host) == [.revertFile(path: "tests/lexer_peek.rs")])
        #expect(inspector.revert == nil)
        #expect(inspector.queuedReverts.isEmpty)
        #expect(toasts == ["Reverted tests/lexer_peek.rs"])
        #expect(InspectorModel.revertedToast(["a", "b"]) == "Reverted 2 files")
        #expect(InspectorModel.revertedToast([]) == nil)
    }

    @Test("Revert all asks in a dialog, then sends one revert_file per file")
    func revertAll() async throws {
        let host = scripted()
        let model = try await session(host, state(changes: [lexer, peek]))
        let inspector = model.inspector
        inspector.askRevertAll()
        let ask = try #require(inspector.revert)
        #expect(ask.files == [lexer, peek])
        #expect(ask.files.map(RevertConfirmation.outcome) == ["restored", "deleted"])
        #expect(ask.action == "Revert 2 files")
        #expect(ask.message == nil)
        #expect(try ops(host).isEmpty)
        await inspector.confirmRevert()
        #expect(
            try ops(host) == [
                .revertFile(path: "src/lexer.rs"), .revertFile(path: "tests/lexer_peek.rs"),
            ])
        // The rows leave as the host reports the reverts.
        model.apply(update(1, changes: []))
        #expect(inspector.changes.isEmpty && inspector.changesSummary == "0 files changed")
    }

    @Test("during a turn a revert waits: the popover says so and the row reads revert queued")
    func revertDuringATurn() async throws {
        let host = scripted()
        let model = try await session(host, state(changes: [lexer, peek], busy: true))
        let inspector = model.inspector
        inspector.askRevert("src/lexer.rs")
        #expect(
            inspector.revert?.message
                == "It goes back to its content before this session. LOW tells the model. It is reverted when the current turn ends."
        )
        await inspector.confirmRevert()
        #expect(inspector.queuedReverts == ["src/lexer.rs"])
        // Asking for all of them now sends only the one not queued yet.
        inspector.askRevertAll()
        await inspector.confirmRevert()
        #expect(
            try ops(host) == [
                .revertFile(path: "src/lexer.rs"), .revertFile(path: "tests/lexer_peek.rs"),
            ])
        // The turn ends, then the reverts land and the rows go.
        model.apply(update(1, busy: false))
        #expect(inspector.queuedReverts == ["src/lexer.rs", "tests/lexer_peek.rs"])
        model.apply(update(2, changes: [peek]))
        #expect(inspector.queuedReverts.isEmpty)
    }

    @Test("Comment to the agent, Copy path and Open the file")
    func fileActions() async throws {
        let host = scripted()
        let env = AppEnvironment.testing()
        let model = try await session(host, state(changes: [lexer]), env: env)
        let inspector = model.inspector
        var commented: [String] = []
        inspector.onComment = { commented.append($0) }
        inspector.appeared()
        inspector.comment()
        inspector.comment(hunk: "@@ -40,8 +40,10 @@ impl Lexer {")
        inspector.comment(hunk: "@@ -3 +3 @@")
        #expect(commented == ["@src/lexer.rs", "@src/lexer.rs:40-49", "@src/lexer.rs:3"])
        inspector.copyPath("src/lexer.rs")
        #expect((env.clipboard as? MemoryClipboard)?.contents == "src/lexer.rs")
        inspector.openFile("src/lexer.rs")
        #expect(
            (env.urls as? RecordingURLOpener)?.opened.map(\.path) == [
                "/Users/demo/code/parsekit/src/lexer.rs"
            ])
    }

    @Test("the tab is remembered with the window state, and a session on screen takes it")
    func tabIsRemembered() {
        let env = AppEnvironment.testing()
        let first = InspectorModel(session: "a", client: FakeHost(), env: env)
        #expect(first.tab == .changes)
        let second = InspectorModel(session: "b", client: FakeHost(), env: env)
        first.show(.context)
        #expect(InspectorModel(session: "c", client: FakeHost(), env: env).tab == .context)
        // A session made earlier opens on the window's tab when it comes on screen.
        #expect(second.tab == .changes)
        first.disappeared()
        second.appeared()
        #expect(second.tab == .context && second.isShown && !first.isShown)
    }

    // MARK: Plan

    @Test("the plan follows `todos`, with its badge and summary")
    func plan() async throws {
        let host = scripted()
        let model = try await session(host, state())
        let inspector = model.inspector
        #expect(inspector.planBadge == nil)
        let todos = [
            Todo(text: "Read the lexer", status: .done), Todo(text: "Fix peek", status: .done),
            Todo(text: "Update the test", status: .inProgress),
            Todo(text: "Run the tests", status: .pending),
            Todo(text: "Write the changelog", status: .pending),
        ]
        model.apply(SessionUpdate(id: id, seq: 1, todos: todos))
        #expect(inspector.todos == todos)
        #expect(inspector.planBadge == "2/5" && inspector.planBadgeValue == "2 of 5")
        #expect(inspector.planSummary == "2 of 5 done")
        #expect(inspector.planProgress == 0.4)
        #expect(!inspector.planMode)
        var status = Status(model: "local/m")
        status.mode = .plan
        model.apply(SessionUpdate(id: id, seq: 2, status: status))
        #expect(inspector.planMode)
    }

    @Test("the Model tab reads the local model's server log; a cloud model has none")
    func serverLog() async throws {
        let host = scripted()
        let paths = HostPaths(config: "/c", data: "/d", state: "/s", cache: "/k")
        let env = AppEnvironment.testing(
            hello: Hello(
                version: "0", hasConfig: true, totalRamMb: 1, paths: paths, theme: .lowDark))
        let model = try await session(host, state(model: "local/granite-4.2-3b"), env: env)
        let inspector = model.inspector
        // Until the host serves `server.log`, nothing.
        await inspector.loadServerLog()
        #expect(inspector.serverLog.isEmpty)
        host.reply(RPC.ServerLog.self, with: ServerLog(lines: ["main: server is listening"]))
        await inspector.loadServerLog()
        #expect(host.params(of: "server.log").last == ["model": "granite-4.2-3b", "lines": 50])
        #expect(inspector.serverLog == ["main: server is listening"])
        inspector.openServerLog()
        #expect((env.urls as? RecordingURLOpener)?.opened.last?.path == "/s/logs")

        let cloud = try await session(scripted(), state(model: "anthropic/claude-opus-5-5"))
        await cloud.inspector.loadServerLog()
        #expect(cloud.inspector.serverLog.isEmpty)
    }

    // MARK: Rewind

    @Test("the rewind dialog asks for a preview, shows its files and sends the chosen flags")
    func rewind() async throws {
        for choice in RewindChoice.allCases {
            let host = FakeHost()
            let sid = id
            host.on(RPC.SessionOp.self) { [weak host] params in
                if case .rewindPreview(let to) = params.op {
                    // The answer comes once, in the next update.
                    host?.emit(
                        .session(
                            SessionUpdate(
                                id: sid, seq: 1,
                                rewindPreview: RewindPreview(
                                    to: to,
                                    files: [
                                        ChangedFile(path: "src/lexer.rs", added: 18, removed: 4),
                                        ChangedFile(
                                            path: "tests/lexer_peek.rs", created: true,
                                            added: 24, removed: 0),
                                    ]))))
                }
                return Empty()
            }
            let model = try await session(host, state())
            let inspector = model.inspector
            await inspector.beginRewind(
                to: 5, message: "The parser test fails about one time in ten.\nIt looks flaky.")
            #expect(try ops(host) == [.rewindPreview(to: 5)])
            #expect(inspector.rewind?.message == "The parser test fails about one time in ten.")
            await host.settle()
            let open = try #require(inspector.rewind)
            #expect(open.files?.map(\.path) == ["src/lexer.rs", "tests/lexer_peek.rs"])
            #expect(
                open.files.map { $0.map(RevertConfirmation.outcome) } == ["restored", "deleted"])
            #expect(RewindState.counts(try #require(open.files?.first)) == ["\u{2212}18", "+4"])
            #expect(open.heading == "Files that will change" && open.changesFiles)

            inspector.chooseRewind(choice)
            #expect(inspector.canRewind)
            var toasts: [String] = []
            inspector.onToast = { toasts.append($0) }
            await inspector.confirmRewind()
            #expect(inspector.rewind == nil)
            #expect(
                try ops(host).last
                    == .rewind(to: 5, conversation: choice.conversation, files: choice.files),
                "\(choice)")
            // "Rewound · restored 2 files. …" (6.10), or "Rewound" when files stay.
            #expect(
                toasts == [
                    choice.files
                        ? "Rewound · restored 2 files. What they held is kept with this session."
                        : "Rewound"
                ])
        }
        #expect(
            InspectorModel.rewoundToast(files: 1)
                == "Rewound · restored 1 file. What it held is kept with this session.")
        #expect(
            RewindChoice.conversationAndFiles.conversation
                && RewindChoice.conversationAndFiles.files)
        #expect(RewindChoice.conversationOnly.conversation && !RewindChoice.conversationOnly.files)
        #expect(!RewindChoice.filesOnly.conversation && RewindChoice.filesOnly.files)
    }

    @Test("with conversation only the files stay; with no files the button is not a danger")
    func rewindWords() {
        var state = RewindState(to: 3, message: "  Fix it.  ")
        #expect(state.message == "Fix it.")
        #expect(RewindState.title == "Rewind to this message?")
        #expect(state.changesFiles)
        state.files = []
        #expect(!state.changesFiles)
        state.files = [ChangedFile(path: "a.rs", added: 1, removed: 0)]
        #expect(state.changesFiles)
        state.choice = .conversationOnly
        #expect(state.heading == "Files stay as they are")
        #expect(!state.changesFiles)
        #expect(state.note.hasPrefix("Messages after this one leave the conversation."))
        state.choice = .filesOnly
        #expect(state.note == "This cannot be undone.")
    }

    @Test("the rewind dialog is disabled during a turn; Stop turn interrupts it")
    func rewindDuringATurn() async throws {
        let host = scripted()
        let model = try await session(host, state(busy: true))
        let inspector = model.inspector
        await inspector.beginRewind(to: 7, message: "Add a benchmark")
        #expect(!inspector.canRewind)
        await inspector.confirmRewind()
        #expect(inspector.rewind != nil)
        #expect(try ops(host) == [.rewindPreview(to: 7)])
        await inspector.stopTurn()
        #expect(try ops(host).last == .interrupt)
        model.apply(update(1, busy: false))
        #expect(inspector.canRewind)
        await inspector.confirmRewind()
        #expect(try ops(host).last == .rewind(to: 7, conversation: true, files: true))
    }

    @Test("a preview for another message is ignored; a host without previews leaves the list out")
    func rewindPreviewEdges() async throws {
        let host = scripted()
        let model = try await session(host, state())
        let inspector = model.inspector
        await inspector.beginRewind(to: 7, message: "Add a benchmark")
        model.apply(SessionUpdate(id: id, seq: 1, rewindPreview: RewindPreview(to: 3)))
        #expect(inspector.rewind?.files == nil)
        model.apply(SessionUpdate(id: id, seq: 2, rewindPreview: RewindPreview(to: 7)))
        #expect(inspector.rewind?.files == [])
        inspector.cancelRewind()
        #expect(inspector.rewind == nil)

        host.fail("session.op", .badParams, "unknown variant `rewind_preview`")
        await inspector.beginRewind(to: 9, message: "Try again")
        #expect(inspector.rewind?.previewFailed == true)
    }

    // MARK: Context

    @Test("the Context tab's numbers equal the meter of the fixture")
    func contextNumbers() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        let model = SessionModel(id: "20261127-0915-k3f9aq", client: host, env: .testing())
        try await model.attach()
        // window 32768, used 6120, reserved 4096, free 22552, cached 5980, 412.5 tok/s,
        // re-read 14.8 s, warn at 22937, compact at 29491, epoch 0.
        let facts = try #require(model.inspector.contextFacts)
        #expect(facts.epoch == "epoch 0")
        #expect(facts.usage == "6.1K of 32.8K tokens · 19 %")
        #expect(facts.marks == "Warns at 70 % · compacts at 90 %")
        #expect(facts.level == .ok)
        #expect(abs(facts.fill - 6120.0 / 32768.0) < 1e-9)
        #expect(abs((facts.warnMark ?? 0) - 22937.0 / 32768.0) < 1e-9)
        #expect(abs((facts.compactMark ?? 0) - 29491.0 / 32768.0) < 1e-9)
        #expect(
            facts.categories.map { "\($0.name) \($0.value)" } == [
                "System prompt 2.4K", "Tool definitions 2K", "Replies 998", "Your messages 420",
                "Memory and summary 312",
            ])
        #expect(facts.categories.first?.share == 1)
        #expect(abs((facts.categories.last?.share ?? 0) - 312.0 / 2410.0) < 1e-9)
        #expect(
            facts.facts.map { "\($0.label): \($0.value)" } == [
                "Cached on the server: 6K", "Reading speed: 413 tok/s",
                "Re-reading everything: about 15 s", "Free: 22.6K", "Kept for the reply: 4.1K",
            ])
        #expect(
            facts.spoken
                == "19 percent used, 6.1K of 32.8K tokens, re-reading takes about 15 seconds")

        // The compaction popover states the price.
        model.inspector.ask(.compact)
        #expect(
            model.inspector.contextPromptText
                == "Compact the conversation? LOW writes a summary and carries on from it. Re-reading everything now would take about 15 s; after compacting it takes less."
        )
        #expect(model.inspector.contextPromptText?.contains("about 15 s") == true)
    }

    @Test("for a cloud model the reading facts and the price are left out")
    func contextOfACloudModel() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("paging"), on: host)
        let model = SessionModel(id: "20261126-1702-p8w2mz", client: host, env: .testing())
        try await model.attach(window: 3)
        let facts = try #require(model.inspector.contextFacts)
        #expect(facts.usage == "4.3K of 32.8K tokens · 13 %")
        #expect(facts.facts.map(\.label) == ["Free", "Kept for the reply"])
        #expect(facts.reread == nil)
        #expect(
            facts.categories.map(\.name) == [
                "Tool results", "Tool definitions", "Replies", "System prompt", "Your messages",
                "Reasoning",
            ])
        model.inspector.ask(.compact)
        #expect(
            model.inspector.contextPromptText
                == "Compact the conversation? LOW writes a summary and carries on from it.")
        model.inspector.ask(.clear)
        #expect(
            model.inspector.contextPromptText
                == "Start fresh in this session? The conversation leaves the model's context. Files are not touched."
        )
    }

    @Test("the meter's level changes at warn_at and compact_at")
    func contextLevels() {
        var m = ContextMeter()
        m.window = 64_000
        m.warnAt = 44_800
        m.compactAt = 57_600
        for (used, level) in [
            (18_200, ContextFacts.Level.ok), (44_800, .warning), (57_600, .critical),
        ] {
            m.used = used
            #expect(ContextFacts(meter: m, local: true).level == level, "\(used)")
        }
        m.used = 46_100
        #expect(
            ContextFacts(meter: m, local: false).spoken
                == "72 percent used, 46.1K of 64K tokens, compacts at 57.6K")
        m.warnAt = 0
        m.compactAt = 0
        m.used = 60_000
        let unknown = ContextFacts(meter: m, local: true)
        #expect(unknown.level == .ok && unknown.marks == nil && unknown.warnMark == nil)
    }

    @Test("the Context tab's head: the total, Compacted n times, and each category's share")
    func contextHead() {
        var m = ContextMeter()
        m.window = 64_000
        m.used = 18_200
        m.by.toolResults = 9_100
        m.by.assistant = 3_900
        m.by.system = 5_200
        let facts = ContextFacts(meter: m, local: false)
        #expect(facts.compacted == nil)
        #expect(facts.total == "18.2K" && facts.totalOf == "of 64K tokens \u{00b7} 28 %")
        #expect(facts.categories.map(\.percent) == ["50 %", "29 %", "21 %"])
        #expect(facts.usedTokens == 18_200 && facts.windowTokens == 64_000)
        m.epoch = 1
        #expect(ContextFacts(meter: m, local: false).compacted == "Compacted 1 time")
        m.epoch = 2
        #expect(ContextFacts(meter: m, local: false).compacted == "Compacted 2 times")
    }

    @Test("Compact, Clear, Reload memory files, Full report and Unpin send their commands")
    func contextCommands() async throws {
        let host = scripted()
        let model = try await session(host, state())
        let inspector = model.inspector
        #expect(inspector.pins == nil)
        inspector.ask(.compact)
        inspector.cancelContextPrompt()
        await inspector.confirmContextPrompt()
        #expect(try ops(host).isEmpty)
        inspector.ask(.compact)
        await inspector.confirmContextPrompt()
        inspector.ask(.clear)
        await inspector.confirmContextPrompt()
        await inspector.reloadMemory()
        await inspector.fullReport()
        model.apply(SessionUpdate(id: id, seq: 1, pins: [Pin(id: 1, text: "Always run cargo fmt")]))
        #expect(inspector.pins == [Pin(id: 1, text: "Always run cargo fmt")])
        await inspector.unpin(1)
        #expect(
            try ops(host) == [
                .command(.compact), .command(.clear), .command(.memoryReload),
                .command(.contextReport), .command(.unpin(id: 1)),
            ])
        #expect(inspector.contextPrompt == nil)
    }

    // MARK: Model

    @Test("the Model tab describes a local model and the session's totals")
    func localModel() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        let sid: SessionID = "20261127-0915-k3f9aq"
        let model = SessionModel(id: sid, client: host, env: .testing())
        try await model.attach()
        let facts = try #require(model.inspector.modelFacts)
        #expect(facts.name == "granite-4.2-3b" && facts.provider == "local")
        #expect(facts.isLocal && facts.state == "Ready")
        #expect(facts.detail == "port 41231 · 32.8K context")
        // One decimal only below 20 tok/s (7.9).
        #expect(facts.speeds == ["Input 413 tok/s", "Output 47 tok/s"])
        #expect(facts.effort == "Effort: default")
        #expect(facts.cost == nil)
        #expect(
            facts.session.map { "\($0.label): \($0.value)" } == [
                "Turns: 1", "Requests: 1", "Input tokens: 4.7K · 0 cached",
                "Output tokens: 998", "Time reading: 11.4 s", "Time writing: 21.4 s",
                "Time in tools: 0.0 s", "Cost: Local", "Folder: /Users/demo/code/parsekit",
            ])
        #expect(facts.sessionID == "20261127-0915-k3f9aq")
        #expect(facts.resumeCommand == "low --resume 20261127-0915-k3f9aq")
        // "This session" as a 2 x 2 grid, a time bar and the rest (D2-09).
        #expect(
            facts.tiles.map { "\($0.label): \(ModelFacts.shown($0.value))" } == [
                "Turns: 1", "Requests: 1", "Input: 4.7K", "Output: 998",
            ])
        #expect(facts.tiles[2].share == 0 && facts.tiles[2].note == "")
        #expect(
            facts.time.map { "\($0.label) \($0.shown)" } == [
                "Reading 11.4 s", "Writing 21.4 s", "Tools 0.0 s",
            ])
        #expect(
            facts.details.map { "\($0.label): \($0.value)" } == [
                "Cost: Local", "Folder: /Users/demo/code/parsekit",
            ])
    }

    @Test("what the Model tab does not know reads a dash, never 0 and never Stopped")
    func modelUnknowns() async throws {
        // A session that has not run: every tile is "—" and there is no time bar.
        let fresh = ModelFacts(
            status: Status(model: "anthropic/claude-opus-5-5"), session: "s", cwd: "")
        #expect(
            fresh.tiles.map { ModelFacts.shown($0.value) } == Array(repeating: "\u{2014}", count: 4)
        )
        #expect(fresh.tiles.allSatisfy { $0.share == nil })
        #expect(fresh.time.isEmpty)
        // A cached share of the input.
        var status = Status(model: "anthropic/claude-opus-5-5")
        status.stats.turns = 3
        status.stats.usage.input = 1200
        status.stats.usage.cacheRead = 48_000
        status.stats.usage.output = 900
        let cached = ModelFacts(status: status, session: "s", cwd: "")
        #expect(cached.tiles[2].value == "49.2K" && cached.tiles[2].note == "48K cached")
        #expect(abs((cached.tiles[2].share ?? 0) - 48_000.0 / 49_200.0) < 1e-9)
        #expect(cached.tiles[1].value == nil)
        // A local model with no server: the overview says whether it runs; neither: "—".
        let local = Status(model: "local/granite-4.2-3b")
        #expect(
            ModelFacts(status: local, session: "s", cwd: "", overviewKnown: false).state
                == "\u{2014}")
        #expect(
            ModelFacts(status: local, session: "s", cwd: "", overviewKnown: true).state == "Stopped"
        )
        let running = RunningServer(
            model: "granite-4.2-3b", pid: 7, port: 51234, ctx: 65_536, started: 0, owned: true)
        #expect(
            ModelFacts(status: local, session: "s", cwd: "", running: running, overviewKnown: false)
                .state == "Ready")
        // The inspector asks the app; without the overview it says "—".
        let host = scripted()
        let model = try await session(
            host, SessionState(id: id, cwd: "/p", totalCells: 0, cells: [], status: local))
        #expect(model.inspector.modelFacts?.state == "\u{2014}")
        model.inspector.overviewKnown = { true }
        #expect(model.inspector.modelFacts?.state == "Stopped")
        model.inspector.runningServer = { _ in running }
        #expect(model.inspector.modelFacts?.state == "Ready")
    }

    @Test("a running server's memory, KV cache type and queue reach the Model tab's facts")
    func runningServerFacts() async throws {
        let host = scripted()
        var status = Status(model: "local/granite-4.2-3b")
        status.server = ServerStatus(model: "granite-4.2-3b", port: 51234, ctx: 65_536, ready: true)
        let model = try await session(
            host, SessionState(id: id, cwd: "/p", totalCells: 0, cells: [], status: status))
        let inspector = model.inspector
        // No overview: no bar, no KV cache, no queue.
        var facts = try #require(inspector.modelFacts)
        #expect(facts.detail == "port 51234 · 65.5K context")
        #expect(facts.memory == nil && facts.waiting == nil)

        let memory = MemoryParts(
            weightsMib: 5530, kvMib: 2150, computeMib: 410, budgetMib: 10_854, ctx: 65_536,
            kv: "q8_0")
        // The server as the hub reports it now; the test changes it below.
        let running = Box(
            RunningServer(
                model: "granite-4.2-3b", pid: 7, port: 51234, ctx: 65_536, started: 0,
                owned: true, memory: memory, sessions: ["other", id], holder: "other",
                queued: [id, "third"]))
        var asked: [String] = []
        inspector.runningServer = { local in
            asked.append(local)
            return local == running.value.model ? running.value : nil
        }
        facts = try #require(inspector.modelFacts)
        #expect(asked == ["granite-4.2-3b"])
        #expect(facts.detail == "port 51234 · 65.5K context · q8_0 KV cache")
        #expect(
            facts.memory
                == ModelsModel.MemoryParts(
                    weightsMib: 5530, kvCacheMib: 2150, computeMib: 410, budgetMib: 10_854))
        // This session waits too; only the others are counted.
        #expect(facts.waiting == "1 other session is waiting for this model")
        running.value.queued = ["second", "third"]
        #expect(
            inspector.modelFacts?.waiting == "2 other sessions are waiting for this model")
        running.value.queued = [id]
        #expect(inspector.modelFacts?.waiting == nil)
        // Another model's server says nothing of this one.
        running.value.model = "bonsai"
        #expect(inspector.modelFacts?.memory == nil)
    }

    @Test("the Model tab asks for the overview once on show and again on server events only")
    func overviewOnShow() async throws {
        let host = ScriptedHost(
            projects: [project("api", "api-server")],
            sessions: ["api": [LowModelsTests.session("s1", "Fix flaky parser test")]])
        let fake = host.fake
        fake.reply(RPC.SessionAttach.self, with: state(model: "local/granite-4.2-3b"))
        fake.reply(RPC.SessionOp.self, with: Empty())
        let memory = MemoryParts(
            weightsMib: 5530, kvMib: 2150, computeMib: 410, budgetMib: 10_854, ctx: 65_536,
            kv: "q8_0")
        fake.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(
                machine: JobsFixture.machine(),
                running: [
                    RunningServer(
                        model: "granite-4.2-3b", pid: 7, port: 51234, ctx: 65_536, started: 0,
                        owned: true, memory: memory)
                ]))
        let app = AppModel(
            client: fake,
            env: .testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow))))
        await app.start()
        await app.select(id)
        let model = try #require(app.sessions.model(for: id))
        let inspector = model.inspector
        func asked() async -> Int {
            await fake.settle()
            await inspector.settle()
            await app.jobs.settle()
            return fake.params(of: "models.overview").count
        }
        let before = await asked()
        // The Model tab of a hidden inspector, another tab and updates ask nothing.
        inspector.show(.model)
        inspector.show(.changes)
        #expect(await asked() == before)
        inspector.appeared()
        inspector.show(.context)
        model.apply(SessionUpdate(id: id, seq: 1, status: Status(model: "local/granite-4.2-3b")))
        #expect(await asked() == before)
        #expect(inspector.modelFacts?.memory == nil)

        inspector.show(.model)
        #expect(await asked() == before + 1)
        #expect(inspector.modelFacts?.memory?.kvCacheMib == 2150)
        // Status updates and a load that only progresses ask nothing more.
        model.apply(SessionUpdate(id: id, seq: 2, status: Status(model: "local/granite-4.2-3b")))
        fake.emit(.app(.server(model: "granite-4.2-3b", state: .loading(neededMib: 1))))
        #expect(await asked() == before + 1)
        // A server that started, stopped or failed: once more.
        fake.emit(
            .app(.server(model: "granite-4.2-3b", state: .ready(port: 1, ctx: 2, owned: true))))
        #expect(await asked() == before + 2)
    }

    @Test("for a cloud model the Model tab asks where its key comes from")
    func cloudModel() async throws {
        let host = FakeHost()
        host.reply(
            RPC.KeysStatus.self,
            with: KeyList(keys: [
                KeyStatus(provider: "openrouter", source: .env, env: "OPENROUTER_API_KEY"),
                KeyStatus(provider: "anthropic", source: .keychain),
            ]))
        var status = Status(model: "anthropic/claude-sonnet-5")
        status.stats.costUsd = 0.0812
        status.meter.window = 200_000
        status.reasoning = .xhigh
        host.reply(
            RPC.SessionAttach.self,
            with: SessionState(id: id, cwd: "/p", totalCells: 0, cells: [], status: status))
        let model = SessionModel(id: id, client: host, env: .testing())
        try await model.attach()
        let inspector = model.inspector
        inspector.appeared()
        #expect(host.params(of: "keys.status").isEmpty)
        inspector.show(.model)
        await inspector.settle()
        #expect(host.params(of: "keys.status").count == 1)
        #expect(inspector.key.flatMap(ModelFacts.key) == "Key in the keychain")
        // Asked once: later updates and visits do not ask again.
        model.apply(SessionUpdate(id: id, seq: 1, changes: [lexer]))
        inspector.show(.plan)
        inspector.show(.model)
        await inspector.settle()
        #expect(host.params(of: "keys.status").count == 1)
        let facts = try #require(inspector.modelFacts)
        #expect(!facts.isLocal && facts.state == nil)
        #expect(facts.detail == "200K context")
        #expect(facts.cost == "$0.081")
        #expect(facts.effort == "Effort: extra high")
        #expect(facts.session.last?.label == "Folder")
        #expect(facts.session.contains { $0.label == "Cost" && $0.value == "$0.081" })
        #expect(
            ModelFacts.key(KeyStatus(provider: "x", source: .env, env: "X_KEY"))
                == "Key from X_KEY in your environment")
        #expect(ModelFacts.key(KeyStatus(provider: "x", source: .missing)) == "No key")
    }
}

/// Lines a scripted host answers with, which a test changes.
final class Lines: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [DiffLine]
    init(_ lines: [DiffLine]) { self.lines = lines }
    var value: [DiffLine] {
        get { lock.withLock { lines } }
        set { lock.withLock { lines = newValue } }
    }
}

/// Review mode shows the Review tab while the inspector is closed (design pass, 1.13): the
/// model counts both hosts, so it is shown while either is.
@MainActor
@Suite("Inspector hosts")
struct InspectorHostsTests {
    @Test("the inspector is shown while the inspector's view or review mode's is")
    func twoHosts() {
        let inspector = InspectorModel(session: "a", client: FakeHost(), env: .testing())
        inspector.appeared()
        inspector.setReviewMode(true)
        inspector.appeared()
        inspector.disappeared()
        #expect(inspector.isShown && inspector.reviewMode)
        inspector.disappeared()
        #expect(!inspector.isShown)
        inspector.disappeared()
        inspector.appeared()
        #expect(inspector.isShown)
    }
}
