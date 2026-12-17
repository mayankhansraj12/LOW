import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The connections between packages that `SessionModel` and `AppModel` make: what the
/// transcript asks of the inspector and the composer, and what the composer, the inspector
/// and the app's menus ask of each other, against `FakeHost`.
@MainActor
@Suite("Wiring between the packages")
struct WiringTests {
    let id: SessionID = "s1"
    let lexer = ChangedFile(path: "src/lexer.rs", added: 18, removed: 4, edits: 2)

    // MARK: Helpers

    static let edit = PendingView.approval(
        PendingView.Approval(
            id: 7, title: "edit src/lexer.rs", kind: .edit, previewKind: .diff,
            preview: [DiffLine(.add, "x", n: 1)]))

    /// A session with two messages and their answers, a tool after the second, and a
    /// changed file.
    private func state(
        status: Status = Status(model: "local/m"), pending: [PendingView] = [],
        queued: [QueuedMessage]? = nil
    ) -> SessionState {
        SessionState(
            id: id, cwd: "/home/demo/code/api-server", totalCells: 5,
            cells: [
                Cell(
                    index: 0, version: 1, kind: .user, text: "Fix the lexer\nIt drops tabs.",
                    item: 1),
                Cell(index: 1, version: 1, kind: .assistant, text: "Done."),
                Cell(index: 2, version: 1, kind: .user, text: "Now add a test", item: 3),
                Cell(index: 3, version: 1, kind: .assistant, text: "Added."),
                Cell(index: 4, version: 1, kind: .tool, title: "bash cargo test", text: "ok"),
            ],
            status: status, pending: pending, changes: [lexer], queued: queued)
    }

    /// Answers ops with `{}`, diffs with one hunk, and sends as sent.
    private func script(_ fake: FakeHost, _ state: SessionState) {
        fake.reply(RPC.SessionAttach.self, with: state)
        fake.reply(RPC.SessionOp.self, with: Empty())
        fake.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        fake.reply(RPC.PrefsSet.self, with: Empty())
        fake.on(RPC.SessionCellText.self) { q in CellText(text: "**Added.**") }
        fake.on(RPC.SessionDiff.self) { q in
            Diff(
                path: q.path,
                lines: [DiffLine(.hunk, "@@ -40,8 +40,10 @@"), DiffLine(.add, "x", n: 40)])
        }
    }

    private func attached(_ state: SessionState? = nil) async throws -> (FakeHost, SessionModel) {
        let host = FakeHost()
        script(host, state ?? self.state())
        let model = SessionModel(id: id, client: host, env: .testing())
        try await model.attach()
        return (host, model)
    }

    /// The app on the shell's host, with `s1` attached to `state`.
    private func app(
        _ state: SessionState? = nil, hello: Hello = .shellTest(),
        config: JSONValue? = nil, notifier: FakeNotifier? = nil,
        defaults: MemoryDefaults = MemoryDefaults()
    ) async throws -> (ScriptedHost, AppModel, SessionModel) {
        let host = ScriptedHost(
            projects: [project("api", "api-server")],
            sessions: ["api": [session("s1", "Fix flaky parser test")]], hello: hello)
        script(host.fake, state ?? self.state())
        if let config {
            host.fake.reply(
                RPC.SettingsGet.self,
                with: Settings(file: "config.toml", exists: true, config: config))
            host.fake.reply(RPC.SettingsSet.self, with: Empty())
        }
        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        if let notifier { env.notifier = notifier }
        env.defaults = defaults
        let app = AppModel(client: host.fake, env: env)
        await app.start()
        await app.select(id)
        let model = try #require(app.sessions.model(for: id))
        return (host, app, model)
    }

    private func ops(_ fake: FakeHost) throws -> [Op] {
        try fake.params(of: "session.op").map { try #require($0["op"]).decode(Op.self) }
    }

    // MARK: 1. Transcript requests

    @Test("Rewind to here opens the inspector's rewind dialog and asks for its preview")
    func rewindFromTheTranscript() async throws {
        let (host, model) = try await attached()
        let first = try #require(model.transcript.cell(at: 0))
        model.transcript.rewind(to: first)
        #expect(model.transcript.request == nil)
        await model.settle()
        let rewind = try #require(model.inspector.rewind)
        #expect(rewind.to == 1)
        #expect(rewind.message == "Fix the lexer")
        #expect(try ops(host) == [.rewindPreview(to: 1)])
    }

    @Test("a changed file's chip shows its diff in the inspector, opened on Changes")
    func diffFromTheTranscript() async throws {
        let (host, app, model) = try await app()
        app.setInspectorTab(.context)
        model.inspector.show(.context)
        #expect(!app.window.inspectorOpen)
        model.transcript.openFile("src/lexer.rs")
        #expect(model.transcript.request == nil)
        #expect(app.window.inspectorOpen)
        #expect(app.window.tab(for: id) == .changes)
        #expect(model.inspector.tab == .changes)
        #expect(model.inspector.selectedPath == "src/lexer.rs")
        await model.settle()
        #expect(model.inspector.diff.isLoaded)
        #expect(host.fake.params(of: "session.diff").first?["path"] == "src/lexer.rs")
    }

    @Test("a mention and a suggestion go into the composer, which takes focus")
    func composerFromTheTranscript() async throws {
        let (host, model) = try await attached()
        let composer = model.composer
        let focus = composer.focusRequest
        model.transcript.suggest("Plan the parser", plan: true)
        #expect(composer.draft == "Plan the parser")
        #expect(composer.focusRequest > focus)
        model.transcript.mention("src/lexer.rs")
        #expect(composer.draft == "Plan the parser @src/lexer.rs ")
        #expect(model.transcript.request == nil)
        await model.settle()
        #expect(try ops(host) == [.setMode(.plan)])
        // A suggestion over a draft is added to it, never put in its place.
        model.transcript.suggest("and the lexer")
        #expect(composer.draft.hasPrefix("Plan the parser @src/lexer.rs"))
        #expect(composer.draft.hasSuffix("and the lexer"))
    }

    // MARK: 2. Composer and transcript

    @Test("a message the host takes brings the transcript back to the end")
    func sendingFollowsTheEnd() async throws {
        let (_, model) = try await attached()
        let transcript = model.transcript
        transcript.userScrolled(.up, distanceFromEnd: 500)
        #expect(!transcript.follow.following)
        let ends = transcript.endRequests
        model.composer.edited("Run the tests", caret: 13)
        model.composer.submit()
        await model.settle()
        #expect(transcript.follow.following)
        #expect(transcript.endRequests == ends + 1)
    }

    @Test("Comment to the agent puts the hunk's lines in the composer")
    func diffComment() async throws {
        let (_, model) = try await attached()
        model.composer.edited("See", caret: 3)
        model.inspector.select("src/lexer.rs")
        model.inspector.comment(hunk: "@@ -40,8 +40,10 @@")
        #expect(model.composer.draft == "See @src/lexer.rs:40-49 ")
    }

    @Test("after a rewind the message is back in an empty composer")
    func rewoundIntoTheComposer() async throws {
        let (host, model) = try await attached()
        model.transcript.rewind(to: try #require(model.transcript.cell(at: 0)))
        await model.settle()
        await model.inspector.confirmRewind()
        #expect(model.composer.draft == "Fix the lexer\nIt drops tabs.")
        #expect(try ops(host).last == .rewind(to: 1, conversation: true, files: true))
        // "Files only" keeps the conversation, and the message in it.
        model.composer.edited("", caret: 0)
        model.transcript.rewind(to: try #require(model.transcript.cell(at: 2)))
        await model.settle()
        model.inspector.chooseRewind(.filesOnly)
        await model.inspector.confirmRewind()
        #expect(model.composer.draft == "")
    }

    @Test("over a draft, a toast offers the rewound message and inserts it")
    func rewoundOverADraft() async throws {
        let (_, app, model) = try await app()
        model.composer.edited("half typed", caret: 10)
        model.transcript.rewind(to: try #require(model.transcript.cell(at: 2)))
        await model.settle()
        await model.inspector.confirmRewind()
        #expect(model.composer.draft == "half typed")
        // The draft's toast, then the rewind's (6.10).
        #expect(app.toasts.map(\.title) == ["Your draft was kept", "Rewound"])
        let toast = try #require(app.toasts.first)
        #expect(toast.action == .insertMessage(id, "Now add a test"))
        #expect(toast.action?.label == "Insert the old message")
        await app.perform(try #require(toast.action), from: toast.id)
        #expect(model.composer.draft == "half typed Now add a test")
        #expect(app.toasts.map(\.title) == ["Rewound"])
    }

    // MARK: 3. The Session menu and the palette's session actions

    @Test("Model… and Effort… open the composer's pickers, in the rich view")
    func pickersFromTheMenu() async throws {
        let (_, app, model) = try await app()
        app.setView(.terminal, for: id)
        await app.request(.chooseModel)
        #expect(model.viewMode == .rich)
        #expect(app.window.view(for: id) == .rich)
        #expect(model.composer.modelPickerRequest == 1)
        await app.request(.chooseEffort)
        #expect(model.composer.effortPickerRequest == 1)
    }

    @Test("Compact… asks in the Context tab; Rewind Last Turn… opens the dialog")
    func compactAndRewindFromTheMenu() async throws {
        let (host, app, model) = try await app()
        await app.request(.compact)
        #expect(model.inspector.contextPrompt == .compact)
        #expect(model.inspector.tab == .context)
        #expect(app.window.inspectorOpen && app.window.tab(for: id) == .context)
        await app.request(.rewindLastTurn)
        await model.settle()
        #expect(model.inspector.rewind?.to == 3)
        #expect(model.inspector.rewind?.message == "Now add a test")
        // `/rewind 2` goes two messages back.
        model.inspector.cancelRewind()
        host.fake.reply(RPC.SessionSend.self, with: SendResult(action: .rewind, arg: "2"))
        try await model.composer.send("/rewind 2")
        await model.settle()
        #expect(model.inspector.rewind?.to == 1)
    }

    @Test("deleting a review comment offers Undo in a toast, which brings it back")
    func undoCommentDelete() async throws {
        let (_, app, model) = try await app()
        let inspector = model.inspector
        inspector.beginComment("src/lexer.rs", line: 40, code: "")
        inspector.setCommentText("why here?")
        inspector.saveComment()
        let draft = try #require(inspector.drafts.first)
        inspector.dropComment(draft)
        #expect(inspector.drafts.isEmpty)
        let toast = try #require(app.toasts.last)
        #expect(toast.title == "Comment deleted")
        let action = try #require(toast.action)
        #expect(action.label == "Undo")
        await app.perform(action, from: toast.id)
        #expect(inspector.drafts == [draft])
        #expect(!app.toasts.contains { $0.id == toast.id })
    }

    @Test("the plan strip opens the inspector on Plan")
    func planStrip() async throws {
        let (_, app, model) = try await app()
        model.composer.openPlan()
        #expect(app.window.inspectorOpen && app.window.tab(for: id) == .plan)
        #expect(model.inspector.tab == .plan)
    }

    @Test("reasoning, the last tool, the latest and the last reply, from the palette")
    func transcriptActions() async throws {
        let (host, app, model) = try await app()
        let transcript = model.transcript
        let shown = app.env.info.showThinking
        await app.request(.toggleReasoning)
        #expect(app.env.info.showThinking == !shown)
        #expect(host.fake.params(of: "prefs.set").last?["show_thinking"] == .bool(!shown))
        let tool = try #require(transcript.cell(at: 4))
        let open = transcript.isOpen(tool)
        await app.request(.toggleLastTool)
        #expect(transcript.isOpen(tool) == !open)
        transcript.userScrolled(.up, distanceFromEnd: 400)
        await app.request(.latest)
        #expect(transcript.follow.following)
        await app.request(.copyReply)
        #expect((app.env.clipboard as? MemoryClipboard)?.contents == "**Added.**")
        #expect(app.toasts.last?.title == "Copied")
    }

    @Test("Allow once, Always allow and Deny answer the card waiting")
    func approvalActions() async throws {
        let (host, app, model) = try await app(state(pending: [WiringTests.edit]))
        await app.request(.allowOnce)
        await model.approvals.settle()
        #expect(try ops(host.fake).last == .approval(request: 7, decision: .allowOnce))
        // The card waits for the engine until it leaves; then another one arrives.
        let again = {
            model.approvals.reset(state())
            model.approvals.reset(state(pending: [WiringTests.edit]))
        }
        again()
        await app.request(.allowAlways)
        await model.approvals.settle()
        #expect(try ops(host.fake).last == .approval(request: 7, decision: .allowSession))
        again()
        await app.request(.deny)
        #expect(model.approvals.denyFormOpen)
    }

    // MARK: 4. Effort and queue data

    @Test("the effort picker offers the levels of the model's reasoning control")
    func effortLevels() async throws {
        func choices(_ control: ReasoningControl?) async throws -> [ReasoningLevel?]? {
            let status = Status(model: "local/m", reasoningControl: control)
            return try await attached(state(status: status)).1.composer.effortChoices
        }
        // Unknown: every level, and the engine takes the nearest lower one.
        #expect(try await choices(nil) == ComposerEfforts.choices)
        #expect(try await choices(ReasoningControl(adjustable: false)) == nil)
        #expect(
            try await choices(ReasoningControl(adjustable: true, levels: [.low, .high]))
                == [nil, .low, .high])
    }

    @Test("a queued row the host sends is taken back with Op::Unqueue")
    func takeBackQueued() async throws {
        let queued = [QueuedMessage(id: 9, text: "Then run clippy")]
        let (host, model) = try await attached(state(queued: queued))
        #expect(model.composer.hostQueue)
        model.composer.unqueue(9)
        await model.settle()
        #expect(try ops(host) == [.unqueue(id: 9)])
        // The composer's own rows have no engine ids to take back.
        let (own, mine) = try await attached()
        #expect(!mine.composer.hostQueue)
        mine.composer.unqueue(1)
        await mine.settle()
        #expect(own.params(of: "session.op").isEmpty)
    }

    // MARK: 5. Onboarding and the composer

    @Test("after Skip for now the composer is disabled until a model is set up")
    func noModelDisablesTheComposer() async throws {
        let (_, app, model) = try await app(hello: .shellTest(defaultModel: nil))
        #expect(app.route == .onboarding)
        await app.onboarding.skip()
        #expect(app.onboarding.banner == .noModel)
        let composer = model.composer
        composer.edited("Hello", caret: 5)
        #expect(!composer.controls.enabled)
        #expect(composer.controls.placeholder == "Set up a model to start")
        #expect(!composer.canSend)
        // A model set up elsewhere (the model manager, Settings) lifts it.
        app.env.info.update(.shellTest())
        #expect(app.onboarding.banner == nil)
        #expect(composer.controls.enabled && composer.canSend)
    }

    // MARK: 6. Settings

    @Test("a notify setting changed in Settings reaches the notification policy")
    func notifySettings() async throws {
        let config: JSONValue = ["app": ["notify": ["sound": false, "finished": true]]]
        let (_, app, _) = try await app(config: config)
        await app.settings.load()
        #expect(!app.notifications.prefs.sound)
        await app.settings.change("app.notify.sound", to: true)
        await app.settings.change("app.notify.finished", to: false)
        #expect(app.notifications.prefs.sound)
        #expect(!app.notifications.prefs.finished)
    }

    @Test("Settings › General says when the system turned notifications off, and opens them")
    func notificationsTurnedOff() async throws {
        let notifier = FakeNotifier()
        let (_, app, _) = try await app(notifier: notifier)
        #expect(!app.settings.notificationsTurnedOff)
        notifier.onPermission?(false)
        #expect(app.settings.notificationsTurnedOff)
        app.settings.openNotificationSettings()
        let urls = try #require(app.env.urls as? RecordingURLOpener)
        #expect(urls.opened.last?.scheme == "x-apple.systempreferences")
    }

    @Test("Run setup again opens onboarding at its welcome")
    func runSetupAgain() async throws {
        let (_, app, _) = try await app()
        var shown = 0
        app.showMainWindow = { shown += 1 }
        app.settings.hooks.runSetup?()
        #expect(app.route == .onboarding)
        #expect(app.onboarding.step == .welcome)
        #expect(shown == 1)
        app.route = .workspace
        app.settings.hooks.openModelManager?()
        #expect(app.route == .models && shown == 2)
    }

    @Test("text size and density come from config.toml and go back to it")
    func displayFromConfig() async throws {
        let config: JSONValue = ["app": ["text_scale": 125, "density": "compact"]]
        let (host, app, _) = try await app(config: config)
        #expect(app.display == DisplayPrefs(textScale: 1.25, compact: true))
        app.zoom(in: true)
        app.setCompact(false)
        #expect(app.display == DisplayPrefs(textScale: 1.5, compact: false))
        await eventually { host.fake.params(of: "settings.set").count == 2 }
        let sets = host.fake.params(of: "settings.set")
        #expect(sets.contains(["key": "app.text_scale", "value": 150]))
        #expect(sets.contains(["key": "app.density", "value": "comfortable"]))
        // Settings changing them changes the window.
        await app.settings.load()
        await app.settings.change("app.text_scale", to: 92)
        await app.settings.change("app.density", to: "compact")
        #expect(app.display == DisplayPrefs(textScale: 0.92, compact: true))
    }

    @Test("Tool steps comes from config.toml at start and from Settings after")
    func toolSteps() async throws {
        let config: JSONValue = ["app": ["tool_steps": "each"]]
        let (_, app, model) = try await app(config: config)
        #expect(app.toolSteps == .separate)
        #expect(model.transcript.toolSteps == .separate)
        await app.settings.load()
        await app.settings.change("app.tool_steps", to: "open")
        #expect(model.transcript.toolSteps == .open)
        #expect(AppModel.toolSteps(nil) == .grouped)
        #expect(AppModel.toolSteps("grouped") == .grouped)
    }

    @Test("Motion comes from config.toml at start and from Settings after")
    func motionSetting() async throws {
        let config: JSONValue = ["app": ["motion": "reduced"]]
        let (_, app, _) = try await app(config: config)
        #expect(app.motionSetting == "reduced")
        await app.settings.load()
        await app.settings.change("app.motion", to: "balanced")
        #expect(app.motionSetting == "balanced")
    }

    @Test("reduce_motion in config.toml reduces motion as the system's setting does")
    func reduceMotionSetting() async throws {
        let (_, plain, _) = try await app()
        #expect(!plain.reduceMotionSetting)
        let config: JSONValue = ["app": ["reduce_motion": true]]
        let (_, app, _) = try await app(config: config)
        #expect(app.reduceMotionSetting)
        #expect(AppModel.reduceMotionKey == "app.reduce_motion")
    }

    // MARK: 7. The terminal view's end

    @Test("when the terminal view ends, the window remembers the rich view")
    func terminalExit() async throws {
        let defaults = MemoryDefaults()
        let (_, app, model) = try await app(defaults: defaults)
        app.setView(.terminal, for: id)
        #expect(WindowModel(defaults: defaults).view(for: id) == .terminal)
        app.apply([.termExit(TermExit(id: id, reason: .gui))])
        #expect(model.viewMode == .rich)
        #expect(app.window.view(for: id) == .rich)
        #expect(WindowModel(defaults: defaults).view(for: id) == .rich)
    }
}
