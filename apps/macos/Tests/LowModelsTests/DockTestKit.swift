import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// What the composer, approval and status tests share: JSON from text, the fixtures' hello
/// and sessions, and models attached to a hand-made state.
@MainActor
enum DockTestKit {
    static let id: SessionID = "s1"

    /// A JSON tree from its text, to compare params with the protocol's examples.
    static func json(_ text: String) throws -> JSONValue {
        try Wire.decode(JSONValue.self, from: Data(text.utf8))
    }

    /// The `op` of every `session.op` the host received, in order.
    static func ops(_ host: FakeHost) -> [JSONValue] {
        host.params(of: "session.op").compactMap { $0["op"] }
    }

    /// The `hello` reply of hello.jsonl: the slash commands and the rest.
    static func hello(autoAllowed: Bool = false) throws -> Hello {
        let fixture = try Fixture.named("hello")
        let reply = try #require(fixture.lines.first { $0.isReply && $0.id == 1 })
        var hello = try #require(reply.message["result"]).decode(Hello.self)
        hello.autoAllowed = autoAllowed
        return hello
    }

    /// A session state with a status and what else a test needs.
    static func state(
        _ status: Status = Status(model: "local/granite-4.2-3b"), cells: [Cell] = [],
        pending: [PendingView] = [], todos: [Todo] = [], cwd: String = "/p"
    ) -> SessionState {
        SessionState(
            id: id, cwd: cwd, totalCells: cells.count, cells: cells, status: status,
            pending: pending, todos: todos)
    }

    /// A composer reset to a state, its file queries without a delay.
    static func composer(
        _ host: FakeHost = FakeHost(), _ state: SessionState = state(),
        env: AppEnvironment? = nil
    ) throws -> ComposerModel {
        let env = try env ?? AppEnvironment.testing(hello: hello())
        let model = ComposerModel(session: id, client: host, env: env)
        model.reset(state)
        model.fileDelay = .zero
        return model
    }

    /// A session of a fixture, attached, with its updates applied as they arrive.
    static func session(_ fixture: String, _ id: SessionID, env: AppEnvironment? = nil)
        async throws -> (FakeHost, SessionModel)
    {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named(fixture), on: host)
        let model = SessionModel(id: id, client: host, env: try env ?? .testing(hello: hello()))
        model.composer.fileDelay = .zero
        try await model.attach()
        host.start { events in
            for case .session(let u) in events { model.apply(u) }
        }
        return (host, model)
    }

    /// Type a text into the composer as the text view reports it: caret at the end.
    static func type(_ text: String, into composer: ComposerModel) {
        composer.edited(text, caret: text.utf16.count)
    }

    /// An update after `seq` with a status.
    static func update(
        _ seq: Int, status: Status? = nil, cells: [CellPatch] = [], pending: [PendingView]? = nil,
        todos: [Todo]? = nil
    ) -> SessionUpdate {
        SessionUpdate(
            id: id, seq: seq, cells: cells, status: status, pending: pending, todos: todos)
    }
}
