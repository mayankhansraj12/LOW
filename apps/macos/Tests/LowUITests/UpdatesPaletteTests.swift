import Foundation
import LowClient
import LowModels
import LowProtocol
import SwiftUI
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
        #expect(app.settings.updatesView?.line == "LOW 0.2.1 is available.")
        #expect(host.calls.filter { $0.method == "app.check_updates" }.count == 1)
    }

    @Test("the update area draws every state, in General and About")
    func everyState() async throws {
        let host = FakeHost()
        host.reply(
            RPC.AppCheckUpdates.self,
            with: UpdateInfo(
                current: "0.2.0", latest: "0.3.0", url: "https://example.invalid/r/v0.3.0",
                install: .own(kind: .macApp)))
        host.on(RPC.JobsStart.self) { start in
            JobStarted(
                job: Job(
                    id: 1, spec: start.spec, title: "Update LOW to 0.3.0", state: .queued,
                    started: 0, updated: 0))
        }
        let model = SettingsModel(client: host, env: .testing())
        model.hasReleases = true
        model.update.hooks = UpdateHooks(working: { 1 })
        await model.checkUpdates()
        func job(_ state: JobState, done: Int = 0, note: String? = nil) -> HostEvent {
            .job(
                Job(
                    id: 1, spec: .update, title: "Update LOW to 0.3.0", state: state, done: done,
                    total: 31_457_280, note: note, message: state == .failed ? "no room" : nil,
                    result: state == .done ? .update(UpdateDone(version: "0.3.0")) : nil,
                    started: 0, updated: 1))
        }
        var lines: [String] = []
        func draw() {
            lines.append(model.updatesView?.line ?? "")
            for section in [SettingsSection.general, .about] {
                model.open(section)
                let renderer = ImageRenderer(
                    content: SettingsWindow(model: model).frame(width: 900, height: 640))
                renderer.scale = 1
                #expect(renderer.cgImage != nil, "\(section): \(lines.last ?? "")")
            }
        }
        draw()
        await model.startUpdate()
        draw()
        model.apply(job(.running, done: 10_485_760, note: "Downloading LOW-0.3.0.dmg"))
        draw()
        model.apply(job(.running, done: 31_457_280, note: "Checking the download"))
        draw()
        model.apply(job(.done, done: 31_457_280))
        draw()
        model.apply(job(.failed))
        draw()
        #expect(
            lines == [
                "LOW 0.3.0 is available.", "Downloading LOW 0.3.0…",
                "Downloading LOW 0.3.0… 10.5 MB of 31.5 MB", "Checking the download…",
                "LOW 0.3.0 is ready. Restart LOW to finish.", "Could not update: no room",
            ])
    }
}
