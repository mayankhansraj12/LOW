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
        #expect(model.updatesView == nil)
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
        #expect(model.updatesView?.line == "LOW 0.2.1 is available.")
        model.openWhatsNew()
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
        #expect(model.updatesView?.line == "LOW 0.2.0 is the latest version.")
        #expect(model.updatesView?.whatsNew == nil)
        model.openWhatsNew()
        #expect(urls.opened.isEmpty)
        host.fail("app.check_updates", .io, "LOW could not reach the releases page")
        await model.checkUpdates()
        let line = model.updatesView?.line ?? ""
        #expect(line.hasPrefix("Could not check: "))
        #expect(line.contains("LOW could not reach the releases page"))
    }
}

/// The in-app update (plan-in-app-update): "Update" starts an `update` job, its progress
/// with "Cancel", "Restart now" once it is ready (or a restart by itself when nothing would
/// be lost), "Try again" after a failure, the command to copy when something else updates
/// LOW, and "What's new" as the only way to the release page.
@MainActor
@Suite("Settings: the in-app update")
struct InAppUpdateTests {
    static let page = "https://example.invalid/releases/v0.3.0"
    static let mb30 = 31_457_280

    final class Box<T> {
        var value: T
        init(_ value: T) { self.value = value }
    }

    /// A model whose check found 0.3.0, and the jobs it starts numbered from 1.
    private func model(
        install: InstallUpdate? = .own(kind: .macApp), working: Int = 0, unsent: Bool = false
    ) async -> (FakeHost, SettingsModel, Box<Int>) {
        let host = FakeHost()
        host.reply(
            RPC.AppCheckUpdates.self,
            with: UpdateInfo(current: "0.2.0", latest: "0.3.0", url: Self.page, install: install))
        let jobs = JobCounter()
        host.on(RPC.JobsStart.self) { start in
            JobStarted(
                job: Job(
                    id: JobID(jobs.next()), spec: start.spec, title: "Update LOW to 0.3.0",
                    state: .queued, started: 0, updated: 0))
        }
        host.reply(RPC.JobsCancel.self, with: Empty())
        host.reply(RPC.AppUpdateRestart.self, with: Empty())
        let model = SettingsModel(client: host, env: .testing())
        model.hasReleases = true
        let quits = Box(0)
        model.update.hooks = UpdateHooks(
            working: { working }, unsentText: { unsent }, quit: { quits.value += 1 })
        await model.checkUpdates()
        return (host, model, quits)
    }

    private func event(
        _ id: Int, _ state: JobState, done: Int = 0, total: Int = 0, note: String? = nil,
        message: String? = nil, result: JobResult? = nil
    ) -> HostEvent {
        .job(
            Job(
                id: JobID(id), spec: .update, title: "Update LOW to 0.3.0", state: state,
                done: done, total: total, note: note, message: message, result: result,
                started: 0, updated: 1))
    }

    private func ready(_ id: Int, command: String? = nil) -> HostEvent {
        event(
            id, .done, done: Self.mb30, total: Self.mb30,
            message: "LOW 0.3.0 is ready. Restart LOW to finish.",
            result: .update(UpdateDone(version: "0.3.0", command: command)))
    }

    private func count(_ host: FakeHost, _ method: String) -> Int {
        host.calls.filter { $0.method == method }.count
    }

    /// Wait for the restart the model starts by itself.
    private func waitFor(_ condition: () -> Bool) async throws {
        for _ in 0..<200 where !condition() {
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    @Test("LOW.app updates itself: Update, with What's new last")
    func available() async {
        let (host, model, _) = await model()
        let view = model.updatesView
        #expect(view?.line == "LOW 0.3.0 is available.")
        #expect(view?.detail == "LOW restarts when the update is ready.")
        #expect(view?.primary == .update)
        #expect(view?.primary?.label == "Update")
        #expect(view?.whatsNew?.absoluteString == Self.page)
        #expect(view?.cancel == false && view?.progress == false)
        #expect(count(host, "jobs.start") == 0, "nothing starts before the click")
        let urls = model.env.urls as? RecordingURLOpener
        model.openWhatsNew()
        #expect(urls?.opened.map(\.absoluteString) == [Self.page])
    }

    @Test("an older host leaves install out: the line and What's new only")
    func olderHost() async {
        let (_, model, _) = await model(install: nil)
        let view = model.updatesView
        #expect(view?.line == "LOW 0.3.0 is available.")
        #expect(view?.detail == nil && view?.primary == nil && view?.command == nil)
        #expect(view?.whatsNew?.absoluteString == Self.page)
    }

    @Test("something else updates LOW: why, and the command to copy")
    func otherInstall() async {
        let (host, model, _) = await model(
            install: .other(
                kind: .homebrew, why: "Homebrew installed LOW, so Homebrew updates it.",
                command: "brew upgrade low"))
        let view = model.updatesView
        #expect(view?.line == "LOW 0.3.0 is available.")
        #expect(view?.detail == "Homebrew installed LOW, so Homebrew updates it.")
        #expect(view?.command == "brew upgrade low")
        #expect(view?.primary == nil)
        model.copyUpdateCommand()
        #expect(model.env.clipboard.text() == "brew upgrade low")
        #expect(count(host, "jobs.start") == 0)
    }

    @Test("Update follows the job: the download, the check, getting ready")
    func progress() async throws {
        let (host, model, _) = await model(working: 1)
        await model.startUpdate()
        #expect(host.params(of: "jobs.start") == [try JSONValue(encoding: JobStart(spec: .update))])
        #expect(model.update.phase == .running(done: 0, total: 0, note: nil))
        #expect(model.updatesView?.line == "Downloading LOW 0.3.0…")
        #expect(model.updatesView?.progress == true && model.updatesView?.fraction == nil)
        #expect(model.updatesView?.cancel == true)

        model.apply(
            event(
                1, .running, done: 10_485_760, total: Self.mb30, note: "Downloading LOW-0.3.0.dmg"))
        #expect(model.updatesView?.line == "Downloading LOW 0.3.0… 10.5 MB of 31.5 MB")
        let fraction = try #require(model.updatesView?.fraction)
        #expect(abs(fraction - 1.0 / 3) < 0.001)
        #expect(model.updatesView?.whatsNew?.absoluteString == Self.page)

        model.apply(
            event(1, .running, done: Self.mb30, total: Self.mb30, note: "Checking the download"))
        #expect(model.updatesView?.line == "Checking the download…")
        #expect(model.updatesView?.fraction == nil && model.updatesView?.progress == true)

        model.apply(
            event(1, .running, done: Self.mb30, total: Self.mb30, note: "Getting LOW 0.3.0 ready"))
        #expect(model.updatesView?.line == "Getting LOW 0.3.0 ready…")

        // A session works: it stays ready for "Restart now".
        model.apply(ready(1))
        #expect(model.update.phase == .ready(version: "0.3.0", command: nil))
        #expect(model.updatesView?.line == "LOW 0.3.0 is ready. Restart LOW to finish.")
        #expect(model.updatesView?.detail == "It is also installed when you quit.")
        #expect(model.updatesView?.primary == .restart)
        #expect(model.updatesView?.primary?.label == "Restart now")
        #expect(model.updatesView?.cancel == false)
        #expect(count(host, "app.update_restart") == 0)
    }

    @Test("a check or another Update waits while one runs")
    func oneAtATime() async {
        let (host, model, _) = await model()
        await model.startUpdate()
        await model.startUpdate()
        await model.checkUpdates()
        #expect(count(host, "jobs.start") == 1)
        #expect(count(host, "app.check_updates") == 1)
    }

    @Test("ready while nothing would be lost: LOW restarts by itself")
    func restartsByItself() async throws {
        let (host, model, quits) = await model()
        await model.startUpdate()
        model.apply(ready(1))
        try await waitFor { quits.value > 0 }
        #expect(count(host, "app.update_restart") == 1)
        #expect(quits.value == 1)
        #expect(model.update.phase == .restarting)
        #expect(model.updatesView?.busy == true)
        // Events after it are the old app's no more.
        model.apply(event(1, .failed, message: "late"))
        #expect(model.update.phase == .restarting)
    }

    @Test("unsent text in a composer: it waits for Restart now")
    func unsentTextWaits() async throws {
        let (host, model, quits) = await model(unsent: true)
        await model.startUpdate()
        model.apply(ready(1))
        try await Task.sleep(for: .milliseconds(30))
        #expect(count(host, "app.update_restart") == 0)
        #expect(quits.value == 0)
        await model.restartToUpdate()
        #expect(count(host, "app.update_restart") == 1)
        #expect(quits.value == 1)
    }

    @Test("Restart now while sessions work asks with the quit question first")
    func restartAsks() async {
        let (host, model, quits) = await model(working: 2)
        let asked = Box<[Int]>([])
        let answer = Box(false)
        model.update.hooks.confirm = { count in
            asked.value.append(count)
            return answer.value
        }
        await model.startUpdate()
        model.apply(ready(1))
        await model.restartToUpdate()
        #expect(asked.value == [2])
        #expect(count(host, "app.update_restart") == 0, "Cancel keeps LOW open")
        #expect(model.update.phase == .ready(version: "0.3.0", command: nil))
        answer.value = true
        await model.performUpdate(.restart)
        #expect(count(host, "app.update_restart") == 1)
        #expect(quits.value == 1)
    }

    @Test("a host with nothing ready says why, and LOW stays open")
    func restartRefused() async {
        let (host, model, quits) = await model(working: 1)
        host.fail("app.update_restart", .badParams, "no update is ready")
        await model.startUpdate()
        model.apply(ready(1))
        await model.restartToUpdate()
        #expect(quits.value == 0)
        #expect(model.updatesView?.line.hasPrefix("Could not update: ") == true)
        #expect(model.updatesView?.line.contains("no update is ready") == true)
    }

    @Test("Cancel stops the download and Update is offered again")
    func cancel() async throws {
        let (host, model, _) = await model()
        await model.startUpdate()
        model.apply(event(1, .running, done: 100, total: Self.mb30, note: "Downloading"))
        await model.cancelUpdate()
        #expect(host.params(of: "jobs.cancel") == [try JSONValue(encoding: JobRef(job: 1))])
        model.apply(event(1, .cancelled, done: 100, total: Self.mb30, message: "Cancelled."))
        #expect(model.update.phase == .idle)
        #expect(model.updatesView?.line == "LOW 0.3.0 is available.")
        #expect(model.updatesView?.primary == .update)
        // Again, to the end; the old job's late event changes nothing.
        await model.startUpdate()
        model.apply(event(1, .running, done: 200, total: Self.mb30))
        #expect(model.update.phase == .running(done: 0, total: 0, note: nil))
        #expect(count(host, "jobs.start") == 2)
    }

    @Test("a failure says why, and Try again starts it again")
    func failedAndTryAgain() async {
        let (host, model, _) = await model()
        await model.startUpdate()
        model.apply(event(1, .failed, message: "the download does not match SHA256SUMS"))
        #expect(
            model.updatesView?.line
                == "Could not update: the download does not match SHA256SUMS")
        #expect(model.updatesView?.primary == .tryAgain)
        #expect(model.updatesView?.primary?.label == "Try again")
        #expect(model.updatesView?.whatsNew?.absoluteString == Self.page)
        await model.performUpdate(.tryAgain)
        #expect(count(host, "jobs.start") == 2)
        #expect(model.update.phase == .running(done: 0, total: 0, note: nil))
    }

    @Test("a job that cannot start says why")
    func startFails() async {
        let (host, model, _) = await model()
        host.fail("jobs.start", .io, "LOW could not reach the releases page")
        await model.startUpdate()
        #expect(model.updatesView?.line.hasPrefix("Could not update: ") == true)
        #expect(model.updatesView?.primary == .tryAgain)
    }

    @Test("ready with a command to run: no restart by itself, the command to copy")
    func readyWithCommand() async throws {
        let (host, model, quits) = await model()
        await model.startUpdate()
        model.apply(ready(1, command: "sudo apt install ./low_0.3.0_amd64.deb"))
        try await Task.sleep(for: .milliseconds(30))
        #expect(count(host, "app.update_restart") == 0)
        #expect(quits.value == 0)
        #expect(model.updatesView?.command == "sudo apt install ./low_0.3.0_amd64.deb")
        #expect(model.updatesView?.primary == nil)
    }

    @Test("an update job's events reach the model before its start returns")
    func eventsFirst() async throws {
        let (_, model, _) = await model(working: 1)
        model.apply(ready(1))
        #expect(model.update.phase == .ready(version: "0.3.0", command: nil))
        #expect(model.updatesView?.line == "LOW 0.3.0 is ready. Restart LOW to finish.")
    }

    @Test("after a restart, hello's update is a toast")
    func toastWords() async throws {
        #expect(
            UpdateModel.toast(UpdateOutcome(from: "0.2.0", to: "0.3.0"))
                == Toast(id: 0, kind: .success, title: "Updated to LOW 0.3.0."))
        let failed = UpdateModel.toast(
            UpdateOutcome(from: "0.2.0", to: "0.2.0", error: "the app could not be replaced"))
        #expect(failed.kind == .error)
        #expect(
            failed.title == "LOW could not finish updating to 0.2.0: the app could not be replaced")

        var hello = try SettingsFixture.hello()
        hello.update = UpdateOutcome(from: "0.2.0", to: "0.3.0")
        let wire = try JSONValue(encoding: hello)
        #expect(wire["update"] == .object(["from": .string("0.2.0"), "to": .string("0.3.0")]))
        #expect(try wire.decode(Hello.self).update == hello.update)
        #expect(try SettingsFixture.hello().update == nil, "left out by hosts without one")
        let host = FakeHost()
        host.reply(RPC.Hello.self, with: hello)
        let app = AppModel(client: host, env: .testing())
        await app.start()
        #expect(app.toasts.contains { $0.title == "Updated to LOW 0.3.0." && $0.kind == .success })
        // The app tells the update what the quit question counts.
        #expect(app.settings.update.hooks.working() == 0)
        #expect(app.settings.update.hooks.unsentText() == false)
    }
}
