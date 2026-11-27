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
        #expect(push.suggestedRule == nil)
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
    }
}
