import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// `host.external`: `low app` and `/app` in a terminal open a session or a folder in the
/// app that runs.
@MainActor
@Suite("Requests from other LOW processes")
struct ExternalTests {
    let parsekit: ProjectID = "5c1e0a9f3b7d"
    let session: SessionID = "20261127-0915-k3f9aq"

    private func playing() throws -> (FakeHost, AppModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        return (host, AppModel(client: host, env: .testing()))
    }

    /// Wait (briefly) until `done` holds: requests are served in a task of their own. At
    /// most 3 seconds, scaled by `Slowdown`: on a loaded machine a few turns of the main
    /// queue can take a second.
    private func eventually(_ done: () -> Bool) async {
        let end = Date().addingTimeInterval(Slowdown.seconds(3))
        while !done() && Date() < end {
            try? await Task.sleep(for: .milliseconds(2))
        }
    }

    @Test("a hand-off from the terminal shows the session in its project")
    func handOff() async throws {
        let (host, app) = try playing()
        await app.start()
        #expect(app.selection == nil)
        host.emit(
            .external(
                .open(
                    project: "/Users/demo/code/parsekit", session: session,
                    ownedServer: "granite-4.2-3b")))
        await host.settle()
        await eventually { app.sessions.model(for: session)?.attachState == .attached }
        #expect(app.selection == session)
        #expect(app.route == .workspace)
        #expect(host.params(of: "session.open").first?["resume"]?["id"] == "20261127-0915-k3f9aq")
    }

    @Test("a request that comes before the start finished waits for it")
    func early() async throws {
        let (host, app) = try playing()
        host.emit(.external(.open(project: nil, session: session, ownedServer: nil)))
        await app.start()
        await host.settle()
        await eventually { app.selection == session }
        #expect(app.selection == session)
    }

    /// A model freed after its start leaves its address to the next: that one still waits
    /// for its own start. Several in turn, so some take an earlier one's address.
    @Test("a request before the start waits in each of several models in turn")
    func earlyInTurn() async throws {
        var addresses: Set<ObjectIdentifier> = []
        var reused = 0
        for _ in 0..<12 {
            let (host, app) = try playing()
            if !addresses.insert(ObjectIdentifier(app)).inserted { reused += 1 }
            host.emit(.external(.open(project: nil, session: session, ownedServer: nil)))
            await app.start()
            await host.settle()
            await eventually { app.selection == session }
            #expect(app.selection == session, "after \(reused) models at a freed address")
        }
    }

    @Test("focus changes nothing; an unknown session is said")
    func focusAndUnknown() async throws {
        let (host, app) = try playing()
        await app.start()
        host.emit(.external(.focus))
        host.emit(.external(.unknown(kind: "launch")))
        await host.settle()
        #expect(app.selection == nil)
        host.emit(.external(.open(project: nil, session: "nowhere", ownedServer: nil)))
        await host.settle()
        await eventually { !app.toasts.isEmpty }
        #expect(app.toasts.contains { $0.title.contains("nowhere") })
        #expect(app.selection == nil)
    }
}
