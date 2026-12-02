import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// "Check for updates" (docs/updates.md): disabled with its reason while LOW has no
/// releases address, one `app.check_updates` per click, and the line under the button for a
/// newer version, the same one and a failure.
@MainActor
@Suite("Settings: check for updates")
struct UpdatesTests {
    private func model(
        _ answer: UpdateInfo? = nil, hello: Hello? = nil
    ) -> (FakeHost, SettingsModel, RecordingURLOpener) {
        let host = FakeHost()
        if let answer { host.reply(RPC.AppCheckUpdates.self, with: answer) }
        let urls = RecordingURLOpener()
        var env = AppEnvironment.testing()
        env.urls = urls
        if let hello { env.info.update(hello) }
        return (host, SettingsModel(client: host, env: env), urls)
    }

    private func checks(_ host: FakeHost) -> Int {
        host.calls.filter { $0.method == "app.check_updates" }.count
    }

    @Test("without a releases address the buttons say why and ask nobody")
    func noAddress() async throws {
        // A host without a releases address (an older host) leaves `has_releases` out.
        var hello = try SettingsFixture.hello()
        hello.hasReleases = false
        let (host, model, _) = model(UpdateInfo(current: "0.2.0"), hello: hello)
        #expect(!model.hasReleases)
        #expect(model.updatesDisabledReason == "LOW has no public address yet.")
        await model.checkUpdates()
        #expect(checks(host) == 0)
        #expect(model.updatesLine == nil)
        #expect(SettingsModel.updatesHelp == "LOW asks its releases page only when you click.")
    }

    @Test("a host with a releases address says so in hello and enables the buttons")
    func helloSaysSo() async throws {
        // hello.jsonl's host has LOW's built-in releases address.
        let hello = try SettingsFixture.hello()
        #expect(hello.hasReleases)
        let data = try JSONEncoder().encode(hello)
        let decoded = try JSONDecoder().decode(Hello.self, from: data)
        #expect(decoded.hasReleases)
        let (host, model, _) = model(UpdateInfo(current: "0.2.0", latest: "0.2.0"), hello: hello)
        #expect(model.hasReleases)
        #expect(model.updatesDisabledReason == nil)
        await model.checkUpdates()
        #expect(checks(host) == 1)
    }

    @Test("a click asks once and the line says a newer version is available")
    func newer() async {
        let page = "https://example.invalid/releases/v0.2.1"
        let (host, model, urls) = model(
            UpdateInfo(current: "0.2.0", latest: "0.2.1", url: page))
        model.hasReleases = true
        #expect(model.updatesDisabledReason == nil)
        await model.checkUpdates()
        #expect(checks(host) == 1)
        #expect(model.updatesLine?.text == "LOW 0.2.1 is available.")
        model.openReleasePage()
        #expect(urls.opened.map(\.absoluteString) == [page])
        await model.checkUpdates()
        #expect(checks(host) == 2, "one request per click")
    }

    @Test("the same version is the latest, and a failure says why")
    func sameAndFailed() async {
        let (host, model, urls) = model(
            UpdateInfo(current: "0.2.0", latest: "0.2.0", url: "https://example.invalid/r"))
        model.hasReleases = true
        await model.checkUpdates()
        #expect(model.updatesLine?.text == "LOW 0.2.0 is the latest version.")
        #expect(model.updatesLine?.page == nil)
        model.openReleasePage()
        #expect(urls.opened.isEmpty)
        host.fail("app.check_updates", .io, "LOW could not reach the releases page")
        await model.checkUpdates()
        let line = model.updatesLine?.text ?? ""
        #expect(line.hasPrefix("Could not check: "))
        #expect(line.contains("LOW could not reach the releases page"))
    }
}
