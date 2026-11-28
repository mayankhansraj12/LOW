import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The first message typed while the first session's model downloads (ui-spec 6.3, 12.5):
/// the chat area's composer holds it and it is sent once the session opens.
@MainActor
@Suite("The first message during the first download")
struct FirstMessageTests {
    let api: ProjectID = "api"

    @Test("a message sent is held, not sent, then sent to the session that opens")
    func held() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api-server")], sessions: [api: [session("s1", "One")]])
        host.fake.on(RPC.SessionSend.self) { _ in SendResult(action: .sent) }
        let app = AppModel(client: host.fake, env: .testing())
        await app.start()
        app.takeFirstMessage()
        let first = try #require(app.firstMessage)
        first.draft = "Explain how this project is organised"
        _ = try await first.send()
        #expect(first.held == "Explain how this project is organised")
        #expect(first.draft == "Explain how this project is organised")
        #expect(host.fake.params(of: "session.send").isEmpty)

        await app.select("s1")
        await app.sendFirstMessage(to: "s1")
        #expect(
            host.fake.params(of: "session.send").first?["text"]
                == "Explain how this project is organised")
        #expect(app.firstMessage == nil)
    }

    @Test("a draft not sent moves to the session's composer")
    func draft() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api-server")], sessions: [api: [session("s1", "One")]])
        let app = AppModel(client: host.fake, env: .testing())
        await app.start()
        app.takeFirstMessage()
        app.firstMessage?.draft = "half a thought"
        await app.select("s1")
        await app.sendFirstMessage(to: "s1")
        #expect(app.sessions.model(for: "s1")?.composer.draft == "half a thought")
        #expect(host.fake.params(of: "session.send").isEmpty)
    }
}
