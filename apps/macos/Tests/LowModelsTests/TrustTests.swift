import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// "Trust this folder?" (4.3): a session of an undecided folder with its own settings waits
/// for the answer, which goes to the host (`projects.update {trusted}`) before the session
/// opens; the folder is not asked about again.
@MainActor
@Suite("Workspace trust")
struct TrustTests {
    let parsekit: ProjectID = "5c1e0a9f3b7d"
    let session: SessionID = "20261127-0915-k3f9aq"

    /// chat_basic.jsonl, with parsekit undecided and waiting for an answer.
    private func playing(canAsk: Bool = true) async throws -> (FakeHost, AppModel) {
        let host = FakeHost()
        let fixture = try Fixture.named("chat_basic")
        FixturePlayer.install(fixture, on: host)
        // parsekit's sessions as the fixture lists them, and none in notes, whichever asks
        // first.
        let asked = try #require(
            fixture.lines.first {
                $0.method == "sessions.list" && $0.message["params"]?["project"] == "5c1e0a9f3b7d"
            })
        let listed = try #require(fixture.lines.first { $0.isReply && $0.id == asked.id })
        let rows = try #require(listed.message["result"]).decode(SessionList.self)
        host.on(RPC.SessionsList.self) { [parsekit] query in
            query.project == parsekit ? rows : SessionList(sessions: [])
        }
        let projects = [
            Project(
                id: parsekit, path: "/Users/demo/code/parsekit", name: "parsekit",
                lastOpened: 1_795_770_900, pinned: true, trustPending: true),
            Project(id: "9a2f61c04e88", path: "/Users/demo/notes", name: "notes", lastOpened: 0),
        ]
        host.reply(RPC.ProjectsList.self, with: ProjectList(projects: projects))
        host.on(RPC.ProjectsUpdate.self) { change in
            var p = projects[0]
            p.trusted = change.trusted ?? p.trusted
            p.trustPending = false
            return p
        }
        let app = AppModel(client: host, env: .testing())
        app.trust.canAsk = canAsk
        await app.start()
        return (host, app)
    }

    private func waitForQuestion(_ app: AppModel) async {
        for _ in 0..<1000 where app.trust.asking == nil {
            await Task.yield()
        }
    }

    @Test("the session waits for the answer, which the host has before the session opens")
    func asksFirst() async throws {
        let (host, app) = try await playing()
        let selecting = Task { await app.select(session) }
        await waitForQuestion(app)
        #expect(app.trust.asking?.name == "parsekit")
        #expect(TrustModel.title("parsekit") == "Trust parsekit?")
        #expect(!host.calls.map(\.method).contains("session.open"), "held")

        app.trust.answer(false)
        #expect(app.trust.asking == nil, "the dialog closes at once")
        await selecting.value
        #expect(host.params(of: "projects.update") == [["id": "5c1e0a9f3b7d", "trusted": false]])
        let methods = host.calls.map(\.method)
        let update = try #require(methods.firstIndex(of: "projects.update"))
        let open = try #require(methods.firstIndex(of: "session.open"))
        #expect(update < open)
        #expect(app.sessions.model(for: session)?.attachState == .attached)

        // Answered: not asked again, whatever the sidebar's list still says.
        #expect(await app.trust.ensureAnswered(app.sidebar.project(parsekit)) == nil)
        #expect(host.params(of: "projects.update").count == 1)
    }

    @Test("trusting goes out as trusted true")
    func trusting() async throws {
        let (host, app) = try await playing()
        let asked = Task { await app.trust.ensureAnswered(app.sidebar.project(parsekit)) }
        await waitForQuestion(app)
        app.trust.answer(true)
        #expect(await asked.value == true)
        #expect(host.params(of: "projects.update") == [["id": "5c1e0a9f3b7d", "trusted": true]])
    }

    @Test("a folder that needs no answer, or no window to ask in, opens at once")
    func noQuestion() async throws {
        let (host, app) = try await playing(canAsk: false)
        await app.select(session)
        #expect(app.trust.asking == nil)
        #expect(host.params(of: "projects.update").isEmpty)
        #expect(app.sessions.model(for: session)?.attachState == .attached)
        app.trust.canAsk = true
        #expect(
            await app.trust.ensureAnswered(
                Project(id: "9a2f61c04e88", path: "/Users/demo/notes", name: "notes", lastOpened: 0)
            ) == nil)
    }

    @Test("a second folder waits for the first one's answer")
    func oneAtATime() async throws {
        let (host, app) = try await playing()
        let other = Project(
            id: "9a2f61c04e88", path: "/Users/demo/notes", name: "notes", lastOpened: 0,
            trustPending: true)
        let first = Task { await app.trust.ensureAnswered(app.sidebar.project(parsekit)) }
        await waitForQuestion(app)
        let second = Task { await app.trust.ensureAnswered(other) }
        for _ in 0..<50 { await Task.yield() }
        #expect(app.trust.asking?.name == "parsekit")
        app.trust.answer(true)
        #expect(await first.value == true)
        await waitForQuestion(app)
        #expect(app.trust.asking?.name == "notes")
        app.trust.answer(false)
        #expect(await second.value == false)
        #expect(host.params(of: "projects.update").count == 2)
    }
}
