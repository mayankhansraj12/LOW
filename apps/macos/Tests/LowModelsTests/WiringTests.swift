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

    /// A session with a question and its answer, a second message, and a changed file.
    private func state(status: Status = Status(model: "local/m"), queued: [QueuedMessage]? = nil)
        -> SessionState
    {
        SessionState(
            id: id, cwd: "/home/demo/code/api-server", totalCells: 4,
            cells: [
                Cell(
                    index: 0, version: 1, kind: .user, text: "Fix the lexer\nIt drops tabs.",
                    item: 1),
                Cell(index: 1, version: 1, kind: .assistant, text: "Done."),
                Cell(index: 2, version: 1, kind: .user, text: "Now add a test", item: 3),
                Cell(index: 3, version: 1, kind: .assistant, text: "Added."),
            ],
            status: status, changes: [lexer], queued: queued)
    }

    /// Answers ops with `{}`, diffs with one hunk, and sends as sent.
    private func script(_ fake: FakeHost, _ state: SessionState) {
        fake.reply(RPC.SessionAttach.self, with: state)
        fake.reply(RPC.SessionOp.self, with: Empty())
        fake.reply(RPC.SessionSend.self, with: SendResult(action: .sent))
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
    private func app(_ state: SessionState? = nil, defaults: MemoryDefaults = MemoryDefaults())
        async throws -> (ScriptedHost, AppModel, SessionModel)
    {
        let host = ScriptedHost(
            projects: [project("api", "api-server")],
            sessions: ["api": [session("s1", "Fix flaky parser test")]])
        script(host.fake, state ?? self.state())
        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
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
}
