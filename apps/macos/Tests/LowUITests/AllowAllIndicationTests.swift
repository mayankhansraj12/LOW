import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@testable import LowUI

/// Allow everything on the Mac (plan-frontier 3.1.3): the palette and a typed
/// `/mode allow-all` go through its confirmation; in the mode, the header has a chip that
/// returns to Ask and the idle status line says whether the sandbox is on.
@MainActor
@Suite("Allow everything: the routes and the indication")
struct AllowAllIndicationTests {
    let id: SessionID = "20261127-0915-k3f9aq"

    private func app() async throws -> (FakeHost, AppModel) {
        let fake = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: fake)
        fake.replyAllowAll(AllowAllInfo(sandbox: true))
        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: 1_795_852_800))
        env.defaults = MemoryDefaults()
        let app = AppModel(client: fake, env: env)
        await app.start()
        await app.select(id)
        return (fake, app)
    }

    @Test("the palette's Allow everything asks for the confirmation, not the mode")
    func palette() async throws {
        let (fake, app) = try await app()
        let options = PaletteOption.modes(auto: false)
        #expect(options.last?.value == PermissionMode.allowAll.rawValue)
        #expect(options.last?.title == "Allow everything")
        #expect(await app.perform(.option(.mode, PermissionMode.allowAll.rawValue)))
        #expect(fake.params(of: "permissions.allow_all_info").count == 1)
        #expect(app.allowAll.asking != nil, "the dialog asks first")
    }

    @Test("a typed /mode allow-all asks for the confirmation and sends nothing as typed")
    func typed() async throws {
        let (fake, app) = try await app()
        let session = try #require(app.sessions.model(for: id))
        #expect(ComposerModel.isAllowAllCommand("/mode allow-all"))
        #expect(ComposerModel.isAllowAllCommand(" /mode YOLO "))
        #expect(!ComposerModel.isAllowAllCommand("/mode ask"))
        #expect(!ComposerModel.isAllowAllCommand("/model allow-all"))
        let sends = fake.params(of: "session.send").count
        _ = try await session.composer.send("/mode allow-all")
        for _ in 0..<100 where app.allowAll.asking == nil {
            try await Task.sleep(for: .milliseconds(2))
        }
        #expect(fake.params(of: "session.send").count == sends)
        #expect(fake.params(of: "permissions.allow_all_info").count == 1)
        #expect(app.allowAll.asking != nil)
    }

    @Test("the idle status line says Allow everything and the sandbox")
    func statusLine() {
        let fresh = ChatStatusLine.of(.fresh, elapsed: 0)
        let on = fresh.allowingEverything(sandbox: SessionSandbox(state: .verified))
        #expect(on.text == "Allow everything")
        #expect(on.detail.hasPrefix(" · sandbox on · Enter to send"))
        #expect(on.glyph == nil && !on.stops)
        #expect(
            fresh.allowingEverything(sandbox: SessionSandbox()).spoken.hasPrefix(
                "Allow everything · sandbox off"))
        #expect(
            fresh.allowingEverything(sandbox: nil).spoken.hasPrefix(
                "Allow everything · Enter to send"))
    }

    @Test("the header's chip is named for what it does")
    func headerChip() {
        #expect(AllowAllChip.descriptor.name == A11y.stopAllowingEverything)
        #expect(AllowAllChip.descriptor.role == .button)
    }
}
