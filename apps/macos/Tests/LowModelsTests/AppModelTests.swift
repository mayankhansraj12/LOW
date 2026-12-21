import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("AppModel on a recorded conversation")
struct AppModelTests {
    let parsekit: ProjectID = "5c1e0a9f3b7d"
    let session: SessionID = "20261127-0915-k3f9aq"

    private func playing(_ name: String) throws -> (FakeHost, AppModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named(name), on: host)
        return (host, AppModel(client: host, env: .testing()))
    }

    @Test("start says hello, then lists projects and their sessions")
    func start() async throws {
        let (host, app) = try playing("chat_basic")
        await app.start()
        #expect(app.host == .connected)
        #expect(app.env.info.hello?.defaultModel == "local/granite-4.2-3b")
        #expect(app.env.info.commands.contains { $0.name == "/mode" })
        #expect(app.projects.map(\.name) == ["parsekit", "notes"])
        #expect(app.sessionsByProject[parsekit]?.map(\.id) == [session, "20261126-1702-p8w2mz"])
        let methods = host.calls.map(\.method)
        #expect(methods.prefix(3) == ["hello", "projects.list", "sessions.list"])
        #expect(app.route == .workspace)
    }

    @Test("selecting a session opens, attaches and marks it seen; sending streams the answer")
    func selectAndSend() async throws {
        let (host, app) = try playing("chat_basic")
        await app.start()
        await app.select(session)
        let model = try #require(app.sessions.model(for: session))
        #expect(model.attachState == .attached)
        #expect(model.title == "What does this project do?")
        #expect(model.transcript.cells.map(\.kind) == [.user, .assistant])
        #expect(host.params(of: "session.open").first?["resume"]?["id"] == "20261127-0915-k3f9aq")
        // Marked seen without waiting.
        await eventually { host.calls.last?.method == "session.seen" }
        #expect(
            host.calls.map(\.method).suffix(3) == [
                "session.open", "session.attach", "session.seen",
            ])

        try await model.composer.send("Show me how to parse a number.")
        await host.settle()

        let cells = model.transcript.cells
        #expect(cells.map(\.kind) == [.user, .assistant, .user, .thinking, .assistant])
        #expect(cells[2].text == "Show me how to parse a number.")
        #expect(cells[2].item == 3)
        #expect(
            cells[3].text
                == "The user wants an example. `digit1` matches the digits and `map` turns them into a `u64`."
        )
        #expect(cells.allSatisfy { !$0.streaming })
        #expect(cells[3].elapsedMs == 880)
        // The block patch replaced only the tail: the first paragraph stayed, a code block
        // and a closing paragraph followed.
        let blocks = cells[4].blocks
        #expect(blocks.count == 3)
        #expect(blocks[0].plainText == "Use digit1 and map the text to a number:")
        #expect(blocks[1].kind == .code(lang: "rust"))
        #expect(blocks[1].plainText.hasSuffix("}"))
        #expect(cells[4].textLen == 238)
        #expect(model.status.busy == false)
        #expect(model.status.status?.lastTurn?.requests == 1)
        #expect(model.seq == 7)
    }

    @Test("approvals and questions follow `pending`, and answers go out as the engine's Op")
    func approvals() async throws {
        let (host, app) = try playing("chat_tools_approval")
        await app.start()
        let id: SessionID = "20261127-0931-r7c2xd"
        let model = SessionModel(id: id, client: host, env: app.env)
        _ = try await host.openSession(.new(project: parsekit))
        try await model.attach()
        host.start { events in
            for case .session(let update) in events { model.apply(update) }
        }
        try await model.composer.send(
            "The test number_accepts_leading_zeros fails in @src/parse.rs. Fix it.")
        await host.settle()
        guard case .approval(let edit) = model.approvals.pending.first else {
            Issue.record("expected the edit approval, got \(model.approvals.pending)")
            return
        }
        #expect(edit.title == "edit src/parse.rs")
        #expect(edit.preview.contains { $0.k == .del && $0.o == 43 })

        try await model.approvals.decide(edit.id, .allowOnce)
        await host.settle()
        guard case .ask(let question) = model.approvals.pending.first else {
            Issue.record("expected the question, got \(model.approvals.pending)")
            return
        }
        #expect(question.options == ["All tests", "Only parser tests"])
        #expect(model.inspector.changes.map(\.path) == ["src/parse.rs"])

        try await model.approvals.answer(question.id, "All tests")
        await host.settle()
        try await model.approvals.decide(3, .allowSession)
        await host.settle()
        guard case .approval(let push) = model.approvals.pending.first else {
            Issue.record("expected the risky command, got \(model.approvals.pending)")
            return
        }
        #expect(push.risk == ["force-pushes git history"])
        // Offered for this exact command line, for the session at most.
        #expect(push.suggestedRule?.hasPrefix("bash-exact(") == true)
        #expect(push.scopes == [.once, .rule])
        try await model.approvals.decide(
            4, .deny(feedback: "Don't commit; I'll review the change first."))
        await host.settle()

        #expect(model.approvals.pending.isEmpty)
        #expect(model.inspector.todos.allSatisfy { $0.status == .done })
        // The message shows as typed, with the mentioned file as an attachment, and the
        // mention's notice under it; the plan, the question and each command have a tool cell
        // of their own.
        #expect(
            model.transcript.cells.map(\.kind) == [
                .user, .notice, .tool, .assistant, .tool, .tool, .tool, .tool, .tool, .assistant,
            ])
        let message = try #require(model.transcript.cell(at: 0))
        #expect(message.text.hasSuffix("fails in @src/parse.rs. Fix it."))
        #expect(message.textLen == message.text.utf8.count)
        let tool = try #require(model.transcript.cell(at: 6))
        #expect(tool.title == "bash cargo test")
        #expect(tool.summary?.detail == "exit 0 · 8 lines")
        #expect(tool.text.hasSuffix("finished in 0.01s\n\n"))
        #expect(model.transcript.cells.allSatisfy { !$0.streaming })
        // Exactly the engine's JSON for each decision.
        let ops = host.params(of: "session.op").map { $0["op"] }
        #expect(
            ops[0] == [
                "type": "approval", "data": ["request": 1, "decision": ["type": "allow_once"]],
            ])
        #expect(ops[1] == ["type": "ask_answer", "data": ["request": 2, "answer": "All tests"]])
        #expect(
            ops[2] == [
                "type": "approval", "data": ["request": 3, "decision": ["type": "allow_session"]],
            ])
        #expect(
            ops[3]
                == [
                    "type": "approval",
                    "data": [
                        "request": 4,
                        "decision": [
                            "type": "deny",
                            "data": ["feedback": "Don't commit; I'll review the change first."],
                        ],
                    ],
                ])
    }

    @Test("a status event for a background session moves its dot")
    func statusEvents() async throws {
        let (host, app) = try playing("sidebar")
        await app.start()
        await host.settle()
        let background: SessionID = "20261126-1702-p8w2mz"
        // Listed as waiting for an approval; the fixture then reports running, then failed.
        #expect(app.sessionsByProject[parsekit]?.last?.status == .failed)
        // Each project got its own list, though both asked `sessions.list`.
        #expect(app.sessionsByProject["9a2f61c04e88"]?.map(\.title) == ["Outline the reading list"])
        let before = app.batchesApplied
        app.apply([.app(.status(id: background, status: .running))])
        #expect(app.sessionsByProject[parsekit]?.last?.status == .running)
        app.apply([.app(.titled(id: background, title: "Bench many0"))])
        #expect(app.sessionsByProject[parsekit]?.last?.title == "Bench many0")
        app.apply([.app(.notice(level: .warn, text: "careful"))])
        #expect(app.toasts.last?.text == "careful")
        #expect(app.batchesApplied == before + 3)
    }

    @Test("no config.toml means onboarding")
    func onboarding() async throws {
        let (_, app) = try playing("jobs_pull")
        await app.start()
        #expect(app.route == .onboarding)
        #expect(app.env.info.lowMemory)
        #expect(app.env.info.window == 100)
    }

    @Test("job events replace the job by id")
    func jobs() async throws {
        let (host, app) = try playing("jobs_pull")
        await app.start()
        let job = try await app.jobs.start(.pull(spec: "granite-4.2-3b"))
        #expect(job.state == .queued)
        await host.settle()
        let done = try #require(app.jobs.jobs[1])
        #expect(done.state == .done)
        #expect(done.fraction == 1)
        guard case .pull(let pulled) = done.result else {
            Issue.record("expected a pull result")
            return
        }
        #expect(pulled.model == "local/granite-4.2-3b")
    }

    @Test("without a host the app says why")
    func noHost() async {
        let app = AppModel(client: FakeHost(), env: .testing())
        await app.start()
        guard case .disconnected(let reason, _) = app.host else {
            Issue.record("expected disconnected, got \(app.host)")
            return
        }
        #expect(reason.contains("hello"))
        #expect(app.chatArea == .engineFailure)
    }
}

@MainActor
@Suite("AppModel: selecting, restoring, notifying and the window's panes")
struct AppModelShellTests {
    let api: ProjectID = "api"
    let notes: ProjectID = "notes"

    private func app(
        _ host: ScriptedHost, defaults: MemoryDefaults = MemoryDefaults()
    ) async -> AppModel {
        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        env.defaults = defaults
        let app = AppModel(client: host.fake, env: env)
        await app.start()
        return app
    }

    private func twoSessions() -> ScriptedHost {
        ScriptedHost(
            projects: [project(api, "api-server", opened: 0), project(notes, "notes", opened: 60)],
            sessions: [
                api: [session("s1", "Fix flaky parser test"), session("s2", "Add retry")],
                notes: [session("n1", "Draft the changelog")],
            ])
    }

    /// The methods called, once `session.seen` (sent without waiting) went out.
    private func methods(_ host: ScriptedHost) async -> [String] {
        await eventually { host.methods().contains("session.seen") }
        return host.methods()
    }

    @Test("selecting opens, attaches and marks seen; leaving parks; a kept one is shown again")
    func selecting() async throws {
        let host = twoSessions()
        let app = await app(host)
        host.fake.clearCalls()
        await app.select("s1")
        #expect(await methods(host) == ["session.open", "session.attach", "session.seen"])
        #expect(app.chatArea == .session("s1"))
        host.fake.clearCalls()
        await app.select("s2")
        // s1 is parked, not detached (`parksFirst`: before s2's attach returns).
        let switched = await methods(host)
        #expect(
            Set(switched) == ["session.visible", "session.open", "session.attach", "session.seen"])
        #expect(host.fake.params(of: "session.visible") == [["id": "s1", "visible": false]])
        let s1 = try #require(app.sessions.model(for: "s1"))
        #expect(s1.isParked && s1.attachState == .attached)
        host.fake.clearCalls()
        await app.select("s1")
        // Back to a kept session: told it is visible again, nothing reopened or attached.
        #expect(Set(await methods(host)) == ["session.visible", "session.seen"])
        let shown = host.fake.params(of: "session.visible")
        #expect(shown.count == 2)
        #expect(shown.contains(["id": "s2", "visible": false]))
        #expect(shown.contains(["id": "s1", "visible": true]))
        #expect(!s1.isParked && s1.attachState == .attached)
        // A session the host said was open is attached without opening it.
        app.apply([.app(.sessionOpened(id: "n1", project: notes, model: "local/granite-4.2-3b"))])
        host.fake.clearCalls()
        await app.select("n1")
        #expect(!(await methods(host)).contains("session.open"))
        #expect(host.methods().contains("session.attach"))
        #expect(app.header?.projectName == "notes" && app.header?.title == "Draft the changelog")
    }

    @Test("five session models are kept, parked; one in low-memory mode, detached")
    func keepsFive() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api")],
            sessions: [api: (1...7).map { session(SessionID("s\($0)"), "S\($0)") }])
        let app = await app(host)
        #expect(app.sessions.keep == SessionStore.keptSessions && app.sessions.keep == 5)
        for n in 1...7 { await app.select(SessionID("s\(n)")) }
        #expect(app.sessions.recent == ["s3", "s4", "s5", "s6", "s7"])
        #expect(app.sessions.model(for: "s1") == nil)
        // The two let go of are detached; the kept ones parked.
        #expect(host.fake.params(of: "session.detach").map { $0["id"] } == ["s1", "s2"])
        let parked = app.sessions.recentModels.dropLast().allSatisfy { $0.isParked }
        #expect(parked)
        app.sessions.keep = 1
        host.fake.clearCalls()
        await app.select("s1")
        #expect(app.sessions.recent == ["s1"])
        // With one kept, the session left is detached, not parked.
        #expect(host.fake.params(of: "session.detach").map { $0["id"] }.first == "s7")
        #expect(!host.fake.params(of: "session.visible").contains { $0["id"] == "s7" })

        var hello = Hello.shellTest()
        hello.lowMemory = true
        let lean = await self.app(ScriptedHost(projects: [project(api, "api")], hello: hello))
        #expect(lean.sessions.keep == SessionStore.keptSessionsLowMemory && lean.sessions.keep == 1)
    }

    @Test("a parked session whose view is gone attaches again with the cells it holds")
    func fallback() async throws {
        let host = PagingHost(total: 2_000)
        host.fake.on(RPC.SessionOpen.self) { _ in
            SessionOpened(id: "s1", project: "p", model: "m")
        }
        host.fake.on(RPC.SessionAttach.self) { p in host.state(window: p.window) }
        let store = SessionStore(client: host.fake, env: .testing())
        let model = try await store.show("s1", project: "p")
        #expect(host.fake.params(of: "session.attach").last?["window"] == 200)
        let t = model.transcript
        try await t.loadEarlier()
        t.userScrolled(.up, distanceFromEnd: 3_000)
        await store.leave("s1")
        #expect(model.isParked && t.cells.count == 400)
        let held = t.cells

        // Its parked view stopped itself: `not_attached`, then an attach for what it holds.
        host.fake.on("session.visible") { params in
            if params["visible"] == true { throw RPCError(.notAttached, "s1 is not attached") }
            return [:]
        }
        host.fake.clearCalls()
        _ = try await store.show("s1", project: "p")
        #expect(host.fake.calls.map(\.method) == ["session.visible", "session.attach"])
        #expect(host.fake.params(of: "session.attach").first?["window"] == 400)
        #expect(model.attachState == .attached && !model.isParked)
        #expect(zip(t.cells, held).allSatisfy { $0 === $1 }, "the cells it held keep their models")

        // The host restarted: `unknown_session`, so it is opened again first; at most 1,000.
        try await t.loadEarlier(limit: 500)
        try await t.loadEarlier(limit: 500)
        t.userScrolled(.up, distanceFromEnd: 9_000)
        await store.leave("s1")
        #expect(t.cells.count == 1_400)
        host.fake.on("session.visible") { params in
            if params["visible"] == true { throw RPCError(.unknownSession, "no such session") }
            return [:]
        }
        host.fake.clearCalls()
        _ = try await store.show("s1", project: "p")
        #expect(
            host.fake.calls.map(\.method) == ["session.visible", "session.open", "session.attach"])
        #expect(host.fake.params(of: "session.attach").first?["window"] == 1_000)
        #expect(model.attachState == .attached)
    }

    @Test("select parks the session it leaves before the new one's attach returns")
    func parksFirst() async throws {
        let host = twoSessions()
        let gate = Gate()
        host.fake.on(RPC.SessionAttach.self) { p in
            if p.id == "s2" { await gate.wait() }
            return SessionState(
                id: p.id, cwd: "/home/demo/code", totalCells: 0, cells: [],
                status: Status(model: "local/granite-4.2-3b"))
        }
        let app = await app(host)
        await app.select("s1")
        let s1 = try #require(app.sessions.model(for: "s1"))
        host.fake.clearCalls()
        let switching = Task { await app.select("s2") }
        // s1's park goes out while s2's attach is held.
        await eventually {
            host.methods().contains("session.attach")
                && !host.fake.params(of: "session.visible").isEmpty
        }
        #expect(app.selection == "s2")
        #expect(s1.isParked)
        #expect(host.fake.params(of: "session.visible") == [["id": "s1", "visible": false]])
        // s2's own screen shows (skeletons) while it attaches.
        #expect(app.chatArea == .session("s2"))
        #expect(app.sessions.model(for: "s2")?.transcript.isLoaded == false)
        await gate.open()
        await switching.value
        #expect(app.sessions.model(for: "s2")?.attachState == .attached)
    }

    @Test("a restart restores the selection, the route and each session's view and draft")
    func restoring() async throws {
        let defaults = MemoryDefaults()
        let host = twoSessions()
        let first = await app(host, defaults: defaults)
        await first.select("s2")
        let model = try #require(first.sessions.model(for: "s2"))
        model.composer.draft = "Not sent yet"
        first.setView(.terminal, for: "s2")
        await first.select("n1")
        first.openModels()
        // Both were marked seen (without waiting) before the calls are cleared.
        await eventually { host.fake.params(of: "session.seen").count == 2 }

        host.fake.clearCalls()
        let second = await app(host, defaults: defaults)
        #expect(second.selection == "n1")
        #expect(second.route == .models)
        #expect(
            (await methods(host)).suffix(3) == ["session.open", "session.attach", "session.seen"])
        await second.select("s2")
        #expect(second.route == .workspace)
        let restored = try #require(second.sessions.model(for: "s2"))
        #expect(restored.composer.draft == "Not sent yet")
        #expect(restored.viewMode == .terminal)
        // A saved session that is no longer listed is not restored.
        let gone = MemoryDefaults()
        var saved = WindowState()
        saved.selection = OpenRef(project: api, id: "archived-long-ago")
        gone.setValue(saved, forKey: WindowModel.key)
        let third = await app(twoSessions(), defaults: gone)
        #expect(third.selection == nil)
        #expect(third.chatArea == .pickSession(api))
    }

    @Test("a background session that needs the user gets a toast while LOW is in front")
    func notifying() async throws {
        let host = twoSessions()
        let app = await app(host)
        app.startNotifications()
        await app.select("s1")
        app.apply([
            .app(.status(id: "s2", status: .needsApproval, detail: "edit tests/parser.rs"))
        ])
        let toast = try #require(app.toasts.last)
        #expect(toast.title == "Approval needed")
        #expect(toast.message == "Add retry (api-server): edit tests/parser.rs")
        #expect(toast.kind == .warning && toast.action == .show("s2"))
        // Once per change of state; a later one replaces it; viewing withdraws it.
        app.apply([
            .app(.status(id: "s2", status: .needsApproval, detail: "edit tests/parser.rs"))
        ])
        #expect(app.toasts.count == 1)
        app.apply([.app(.status(id: "s2", status: .failed, detail: "the server closed"))])
        #expect(app.toasts.map(\.title) == ["Session failed"])
        #expect(app.toasts.last?.staysUntilClosed == true)
        await app.select("s2")
        #expect(app.toasts.isEmpty)
        // Never for the session on screen; in the background the notifier speaks instead.
        app.apply([.app(.status(id: "s2", status: .asked, detail: "Which runner?"))])
        #expect(app.toasts.isEmpty)
        app.appActiveChanged(false)
        app.apply([.app(.status(id: "n1", status: .needsApproval))])
        #expect(app.toasts.isEmpty)
        app.appActiveChanged(true)
        app.apply([.app(.status(id: "n1", status: .asked, detail: "Which one?"))])
        #expect(app.toasts.last?.title == "LOW has a question")
        #expect(app.toasts.last?.message == "Draft the changelog (notes): Which one?")
        // The Dock badge counts the sessions that need the user.
        let notifier = try #require(app.env.notifier as? RecordingNotifier)
        #expect(notifier.badge == 2)
        app.apply([.app(.status(id: "n1", status: .idle))])
        #expect(notifier.badge == 1)
    }

    @Test("a turn that finishes on screen is marked seen; off screen it stays unread")
    func seen() async throws {
        let host = twoSessions()
        let app = await app(host)
        await app.select("s1")
        await eventually { !host.fake.params(of: "session.seen").isEmpty }
        host.fake.clearCalls()
        app.apply([.app(.status(id: "s1", status: .finished))])
        try await Task.sleep(for: .milliseconds(30))
        #expect(host.fake.params(of: "session.seen").map { $0["id"] } == ["s1"])
        host.fake.clearCalls()
        app.windowFocusChanged(false)
        app.apply([.app(.status(id: "s1", status: .finished))])
        try await Task.sleep(for: .milliseconds(30))
        #expect(host.fake.params(of: "session.seen").isEmpty)
        app.windowFocusChanged(true)
        try await Task.sleep(for: .milliseconds(30))
        #expect(host.fake.params(of: "session.seen").map { $0["id"] } == ["s1"])
    }

    @Test("a new session shows Starting, then opens, attaches and is selected")
    func newSession() async throws {
        let host = twoSessions()
        let app = await app(host)
        await app.select("n1")
        host.fake.clearCalls()
        await app.newSession()
        #expect(app.selection == "new-1")
        #expect(app.sidebar.project(of: "new-1") == notes)
        #expect(app.sidebar.placeholders.isEmpty)
        #expect(
            Set(await methods(host)) == [
                "session.visible", "session.open", "session.attach", "session.seen",
            ])
        #expect(host.fake.params(of: "session.visible") == [["id": "n1", "visible": false]])
        #expect(host.fake.params(of: "session.open").first?["new"]?["project"] == "notes")
        #expect(app.header?.title == "")
        // With nothing selected: the most recently used project.
        await app.select(nil)
        await app.newSession()
        #expect(app.sidebar.project(of: "new-2") == api)
        // Without projects the folder chooser asks first.
        let empty = await self.app(ScriptedHost(projects: []))
        #expect(empty.chatArea == .noProjects)
        await empty.newSession()
        let picker = try #require(empty.env.folders as? FixedFolderPicker)
        #expect(picker.asked == 1)
    }

    @Test("Fork asks the host for the fork; a new session names no profile")
    func fork() async throws {
        let host = twoSessions()
        host.fake.replyHarness()
        host.fake.on(RPC.SessionsFork.self) { _ in
            SessionRow(
                id: "s1-fork", title: "Fork", model: "m", turns: 1, updated: 0, status: .idle)
        }
        let app = await app(host)
        await app.newSession(in: api)
        #expect(host.fake.params(of: "session.open").last?["new"]?["profile"] == nil)
        await app.fork("s1", at: 4)
        let fork = try #require(host.fake.params(of: "sessions.fork").first)
        #expect(fork["id"] == "s1" && fork["project"] == "api" && fork["at"] == 4)
    }

    @Test("a new session is a draft: New session shows it again, leaving discards it")
    func drafts() async throws {
        let host = twoSessions()
        host.fake.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
        let app = await app(host)
        let first = try #require(await app.newSession(in: api))
        #expect(app.isDraft(first))
        #expect(app.sidebar.row(first) != nil, "its row lives while it is open")
        host.fake.clearCalls()
        // New session again in the same project: the same draft, nothing opened.
        #expect(await app.newSession(in: api) == first)
        #expect(await app.newSession() == first)
        #expect(host.fake.params(of: "session.open").isEmpty)
        // Leaving it for another session discards it.
        await app.select("s1")
        #expect(host.fake.params(of: "session.close").map { $0["id"] } == ["new-1"])
        #expect(app.sidebar.row(first) == nil)
        #expect(app.sessions.model(for: first) == nil)
        #expect(!app.drafts.contains(first))
        // So does New session in another project.
        let second = try #require(await app.newSession(in: api))
        host.fake.clearCalls()
        let third = try #require(await app.newSession(in: notes))
        #expect(second == "new-2" && third == "new-3")
        #expect(host.fake.params(of: "session.close").map { $0["id"] } == ["new-2"])
        #expect(app.sidebar.row(second) == nil)
        // Something said: a session, kept when left.
        let model = try #require(app.sessions.model(for: third))
        _ = try await model.composer.send("fix the parser")
        #expect(!app.isDraft(third))
        host.fake.clearCalls()
        await app.select("s1")
        #expect(host.fake.params(of: "session.close").isEmpty)
        #expect(app.sidebar.row(third) != nil)
        // Archiving a draft only discards it.
        let fourth = try #require(await app.newSession(in: api))
        await app.requestArchive(fourth)
        #expect(app.sidebar.row(fourth) == nil)
        #expect(app.selection == nil)
        #expect(host.fake.params(of: "sessions.archive").isEmpty)
    }

    @Test("archiving offers Undo; a working session asks first")
    func archiving() async throws {
        let host = twoSessions()
        let app = await app(host)
        await app.select("s1")
        await app.requestArchive("s1")
        #expect(app.selection == nil)
        #expect(app.sidebar.row("s1") == nil)
        let toast = try #require(app.toasts.last)
        #expect(toast.title == "Session archived" && toast.action?.label == "Undo")
        await app.perform(try #require(toast.action), from: toast.id)
        #expect(app.sidebar.row("s1") != nil)

        app.apply([.app(.status(id: "s2", status: .running, detail: "Writing"))])
        await app.requestArchive("s2")
        #expect(app.confirmation == .archiveWorking("s2"))
        #expect(app.confirmation?.title == "1 session is still working.")
        #expect(app.confirmation?.message == "It stops now and can be resumed later.")
        await app.confirm()
        #expect(host.methods().contains("session.close"))
        #expect(app.sidebar.row("s2") == nil)
        #expect(AppModel.stillWorking(2) == "2 sessions are still working.")
    }

    @Test("the panes follow the keys and the width; the chip opens Changes")
    func panes() async throws {
        let app = await app(twoSessions())
        await app.select("s1")
        app.windowResized(to: 1280)
        #expect(app.window.sidebarOpen && !app.window.inspectorOpen)
        app.toggleSidebar()
        #expect(!app.window.sidebarOpen)
        app.toggleSidebar()
        app.toggleInspector()
        #expect(app.window.sidebarOpen && app.window.inspectorOpen)
        app.windowResized(to: 1000)
        #expect(app.window.sidebarOpen && !app.window.inspectorOpen)
        app.windowResized(to: 1280)
        #expect(app.window.inspectorOpen)
        app.setInspectorTab(.context)
        app.toggleChanges()
        #expect(app.window.inspectorOpen && app.window.tab(for: "s1") == .changes)
        app.toggleChanges()
        #expect(!app.window.inspectorOpen)
        app.toggleTerminalView()
        #expect(app.sessions.model(for: "s1")?.viewMode == .terminal)
        app.toggleTerminalView()
        #expect(app.sessions.model(for: "s1")?.viewMode == .rich)
    }

    @Test("keys move through the sidebar's sessions")
    func moving() async throws {
        let app = await app(twoSessions())
        await app.selectNumber(3)
        #expect(app.selection == "n1")
        await app.selectAdjacent(-1)
        #expect(app.selection == "s2")
        await app.selectAdjacent(-1)
        await app.selectAdjacent(-1)
        #expect(app.selection == "s1")
        app.apply([.app(.status(id: "n1", status: .asked))])
        await app.selectNextWaiting()
        #expect(app.selection == "n1")
        await app.selectPrevious()
        #expect(app.selection == "s1")
    }

    @Test("the engine stopping: a banner while it restarts, the error state when it persists")
    func engine() async throws {
        let app = await app(twoSessions())
        #expect(app.appBanner == nil)
        app.apply([.disconnected(reason: "the host exited with code 1", stderrTail: ["panic"])])
        #expect(app.appBanner == .engineStopped(attempt: 1, limit: 3))
        let rows = app.sidebar.content(now: shellNow, connected: false).sessions
        #expect(rows.allSatisfy { $0.state == .disconnected })
        app.apply([.disconnected(reason: "again", stderrTail: [])])
        app.apply([.disconnected(reason: "again", stderrTail: [])])
        #expect(app.appBanner == .engineStopped(attempt: 3, limit: 3))
        app.apply([.disconnected(reason: "again", stderrTail: ["last words"])])
        #expect(app.appBanner == nil)
        #expect(app.chatArea == .engineFailure)
        #expect(app.engineTail == ["last words"])
        app.copyEngineDetails()
        #expect((app.env.clipboard as? MemoryClipboard)?.contents == "again\nlast words")
    }

    @Test("no default model: onboarding, then after Skip a neutral banner; a missing folder")
    func banners() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api")], sessions: [api: [session("s1", "One")]],
            hello: .shellTest(defaultModel: nil))
        let app = await app(host)
        #expect(app.route == .onboarding)
        #expect(app.appBanner == nil)
        await app.onboarding.skip()
        #expect(app.route == .workspace)
        #expect(app.appBanner == .noModel)
        #expect(app.sessionBanner(for: "s1") == nil)
        // "Set up a model" goes back to the model step.
        app.reopenOnboarding()
        #expect(app.route == .onboarding && app.onboarding.step == .model)

        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        env.defaults = MemoryDefaults()
        let missing = AppModel(client: twoSessions().fake, env: env)
        missing.sidebar.folderExists = { _ in false }
        await missing.start()
        #expect(
            missing.sessionBanner(for: "s1") == .folderMissing(path: "/home/demo/code/api-server"))
    }

    @Test("a session open elsewhere shows why; Try again asks again")
    func openElsewhere() async throws {
        let host = twoSessions()
        host.fake.fail("session.open", .locked, "It is in use by low in a terminal (process 4242).")
        let app = await app(host)
        await app.select("s1")
        #expect(
            app.chatArea
                == .problem("s1", .elsewhere("It is in use by low in a terminal (process 4242)."))
        )
        host.fake.fail("session.open", .openFailed, "bonsai-2.5-27b could not be loaded")
        await app.retry()
        #expect(app.sessionBanner(for: "s1") == .couldNotLoad(model: "granite-4.2-3b"))
    }

    @Test("text size moves through the six steps of 3.5; density toggles")
    func display() async throws {
        #expect(DisplayPrefs.step(1, up: true) == 1.1)
        #expect(DisplayPrefs.step(1, up: false) == 0.92)
        #expect(DisplayPrefs.step(1.5, up: true) == 1.5)
        #expect(DisplayPrefs.step(0.85, up: false) == 0.85)
        #expect(DisplayPrefs.step(1.05, up: true) == 1.1)
        let defaults = MemoryDefaults()
        let app = await app(twoSessions(), defaults: defaults)
        app.zoom(in: true)
        app.zoom(in: true)
        app.setCompact(true)
        #expect(app.display == DisplayPrefs(textScale: 1.25, compact: true))
        app.zoomReset()
        #expect(app.display.textScale == 1)
        // config.toml keeps them: `WiringTests`.
    }
}
