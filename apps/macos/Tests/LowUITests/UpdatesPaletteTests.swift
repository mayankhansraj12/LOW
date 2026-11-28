import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@testable import LowUI

/// The palette's "Check for updates": Settings opens on About, with its row highlighted,
/// and one `app.check_updates` runs.
@MainActor
@Suite("Palette: check for updates")
struct UpdatesPaletteTests {
    final class Count {
        var value = 0
    }

    @Test("the action opens About and checks once")
    func checkFromThePalette() async throws {
        #expect(PaletteRoute.of(.action("app.check_updates")) == .checkForUpdates)
        let host = FakeHost()
        host.reply(
            RPC.AppCheckUpdates.self,
            with: UpdateInfo(
                current: "0.2.0", latest: "0.2.1", url: "https://example.invalid/r/v0.2.1"))
        let app = AppModel(client: host, env: .testing())
        app.settings.hasReleases = true
        let opened = Count()
        PaletteRoute.perform(
            .action("app.check_updates"), on: app, openSettings: { opened.value += 1 },
            quit: {})
        for _ in 0..<200 where app.settings.updates == nil {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(opened.value == 1)
        #expect(app.settings.section == .about)
        #expect(app.settings.isHighlighted("about.updates"))
        #expect(app.settings.updatesLine?.text == "LOW 0.2.1 is available.")
        #expect(host.calls.filter { $0.method == "app.check_updates" }.count == 1)
    }
}
