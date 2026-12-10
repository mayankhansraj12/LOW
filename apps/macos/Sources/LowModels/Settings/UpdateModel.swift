import Foundation
import LowClient
import LowProtocol
import Observation

/// Where an in-app update is (plan-in-app-update, "View"): from "Update" to the restart that
/// puts it in place. low-view's `UpdatePhase`.
public enum UpdatePhase: Hashable, Sendable {
    case idle
    /// "Update" was clicked; the host job has not answered yet.
    case starting
    /// The host job runs: `done` of `total` bytes (0: not known yet), and the host's note
    /// ("Downloading LOW-0.3.0.dmg", "Checking the download", "Getting LOW 0.3.0 ready").
    case running(done: Int, total: Int, note: String?)
    /// The update is ready and runs when LOW restarts. `command`: what the user runs to
    /// finish, when LOW cannot put it in place itself.
    case ready(version: String, command: String?)
    /// "Restart now" was clicked (or LOW restarts by itself); the app quits next.
    case restarting
    /// The update failed, for "Try again": the host's words.
    case failed(String)

    /// An update job is on the way: "Check now" and "Update" wait.
    public var isBusy: Bool {
        switch self {
        case .starting, .running, .restarting: true
        case .idle, .ready, .failed: false
        }
    }
}

/// What the app gives the update besides the host: the quit question's facts and the quit.
public struct UpdateHooks {
    /// Sessions with a turn at work, as the quit question counts them.
    public var working: @MainActor () -> Int
    /// A composer holds text that was not sent.
    public var unsentText: @MainActor () -> Bool
    /// Ask before quitting while sessions work, with the quit question's words; true goes on.
    /// `nil`: go on without asking.
    public var confirm: (@MainActor (Int) async -> Bool)?
    /// Quit the app without the quit question; the host puts the update in place once it
    /// has quit and opens LOW again.
    public var quit: (@MainActor () -> Void)?

    public init(
        working: @escaping @MainActor () -> Int = { 0 },
        unsentText: @escaping @MainActor () -> Bool = { false },
        confirm: (@MainActor (Int) async -> Bool)? = nil,
        quit: (@MainActor () -> Void)? = nil
    ) {
        self.working = working
        self.unsentText = unsentText
        self.confirm = confirm
        self.quit = quit
    }
}

/// The in-app update (Settings › General and About): an `update` job downloads the latest
/// LOW, checks it and gets it ready, then LOW restarts into it (`app.update_restart`), by
/// itself when nothing would be lost. Settings owns one and hands it the `update` jobs'
/// events.
@MainActor @Observable public final class UpdateModel {
    public private(set) var phase: UpdatePhase = .idle
    /// The version the update gets ready, from the check (or the job's title).
    public private(set) var version: String?

    @ObservationIgnored public var hooks = UpdateHooks()
    @ObservationIgnored let client: any LowClient
    /// The `update` job followed, once its start returned or its first event came.
    @ObservationIgnored private(set) var job: JobID?

    public init(client: any LowClient) {
        self.client = client
    }

    // MARK: Words (low-view's `updates_view`)

    /// "LOW restarts when the update is ready." under "LOW X is available."
    public static let availableDetail = "LOW restarts when the update is ready."
    /// Under "LOW X is ready. Restart LOW to finish."
    public static let readyDetail = "It is also installed when you quit."
    public static let checkingDownload = "Checking the download…"
    public static let restartingLine = "Restarting LOW…"

    public static func available(_ version: String) -> String { "LOW \(version) is available." }
    public static func ready(_ version: String) -> String {
        "LOW \(version) is ready. Restart LOW to finish."
    }
    public static func gettingReady(_ version: String) -> String {
        "Getting LOW \(version) ready…"
    }
    public static func failed(_ reason: String) -> String { "Could not update: \(reason)" }

    /// "Downloading LOW 0.3.0… 12.4 MB of 41.0 MB", or without the sizes while the total is
    /// not known.
    public static func downloading(_ version: String, done: Int, total: Int) -> String {
        let line = "Downloading LOW \(version)…"
        guard total > 0 else { return line }
        return "\(line) \(megabytes(done)) of \(megabytes(total))"
    }

    /// Bytes in MB of 1,000,000 with one decimal: "12.4 MB".
    static func megabytes(_ bytes: Int) -> String {
        let tenths = (max(0, bytes) + 50_000) / 100_000
        return "\(tenths / 10).\(tenths % 10) MB"
    }

    /// The toast after a restart into an update (`Hello.update`): "Updated to LOW 0.3.0.",
    /// or why it was not put in place.
    public static func toast(_ outcome: UpdateOutcome) -> Toast {
        if let error = outcome.error {
            return Toast(
                id: 0, kind: .error,
                title: "LOW could not finish updating to \(outcome.to): \(error)")
        }
        return Toast(id: 0, kind: .success, title: "Updated to LOW \(outcome.to).")
    }

    // MARK: Actions

    /// "Update" (and "Try again"): start the `update` job for `version`. Nothing while one
    /// runs or one is ready.
    public func start(version: String?) async {
        switch phase {
        case .idle, .failed: break
        case .starting, .running, .ready, .restarting: return
        }
        self.version = version ?? self.version
        phase = .starting
        do {
            let started = try await client.startUpdate()
            // Its events may have come first: those are newer than the start's answer.
            if job != started.id { follow(started) }
        } catch {
            if phase == .starting { phase = .failed(SettingsModel.message(error)) }
        }
    }

    /// "Cancel" while it downloads: the installation stays as it is, and "Update" is offered
    /// again once the host says the job stopped.
    public func cancel() async {
        guard case .running = phase, let job else { return }
        do {
            try await client.cancelJob(job)
        } catch {
            phase = .failed(SettingsModel.message(error))
        }
    }

    /// "Restart now": ask first while sessions work (the quit question's words), then tell
    /// the host to put the update in place once the app has quit, and quit without asking
    /// again. A host that has nothing ready says why.
    public func restart() async {
        guard case .ready = phase else { return }
        let working = hooks.working()
        if working > 0, let confirm = hooks.confirm, !(await confirm(working)) { return }
        await restartNow()
    }

    private func restartNow() async {
        guard case .ready = phase else { return }
        phase = .restarting
        do {
            try await client.updateRestart()
        } catch {
            phase = .failed(SettingsModel.message(error))
            return
        }
        hooks.quit?()
    }

    // MARK: Host events

    /// An `update` job's event (any window's: there is one at a time).
    func follow(_ event: Job) {
        // Once restarting, the app is on its way out.
        if phase == .restarting { return }
        // An older job's late event does not replace the newer one's state.
        if let job, event.id.rawValue < job.rawValue { return }
        job = event.id
        if version == nil { version = Self.version(inTitle: event.title) }
        switch event.state {
        case .queued, .running, .unknown:
            phase = .running(done: event.done, total: event.total, note: event.note)
        case .done:
            if case .update(let done) = event.result {
                version = done.version
                phase = .ready(version: done.version, command: done.command)
                restartIfQuiet()
            } else {
                phase = .idle
            }
        case .failed:
            phase = .failed(event.message ?? "the update stopped")
        case .cancelled:
            phase = .idle
        }
    }

    /// Ready, and nothing would be lost: no session works, no composer holds unsent text,
    /// and LOW can put it in place itself. Then LOW restarts by itself.
    private func restartIfQuiet() {
        guard case .ready(_, nil) = phase, hooks.working() == 0, !hooks.unsentText() else {
            return
        }
        Task { await restartNow() }
    }

    /// "Update LOW to 0.3.0" → "0.3.0".
    static func version(inTitle title: String) -> String? {
        let prefix = "Update LOW to "
        guard title.hasPrefix(prefix) else { return nil }
        let rest = title.dropFirst(prefix.count).trimmingCharacters(in: .whitespaces)
        return rest.isEmpty ? nil : rest
    }
}

/// What the "Check for updates" area shows (General and About). low-view's `UpdatesView`.
public struct UpdatesView: Hashable, Sendable {
    /// The main button.
    public enum Button: Hashable, Sendable {
        case update
        case restart
        case tryAgain

        public var label: String {
            switch self {
            case .update: "Update"
            case .restart: "Restart now"
            case .tryAgain: "Try again"
            }
        }
    }

    /// "LOW 0.3.0 is available."
    public var line: String
    /// A second, quieter line.
    public var detail: String?
    /// A progress bar: shown when true, with `fraction` once the size is known.
    public var progress: Bool = false
    public var fraction: Double?
    /// A command to show with "Copy".
    public var command: String?
    public var primary: Button?
    /// The main button is at work ("Restart now" while LOW restarts).
    public var busy: Bool = false
    /// Offer "Cancel".
    public var cancel: Bool = false
    /// The release page, for "What's new": the only place the app offers it.
    public var whatsNew: URL?

    public init(
        line: String, detail: String? = nil, progress: Bool = false, fraction: Double? = nil,
        command: String? = nil, primary: Button? = nil, busy: Bool = false,
        cancel: Bool = false, whatsNew: URL? = nil
    ) {
        self.line = line
        self.detail = detail
        self.progress = progress
        self.fraction = fraction
        self.command = command
        self.primary = primary
        self.busy = busy
        self.cancel = cancel
        self.whatsNew = whatsNew
    }
}

extension SettingsModel {
    /// "What's new".
    public static let whatsNew = "What's new"

    /// The newer version the last check found, if any.
    private var newer: UpdateInfo? {
        guard case .found(let info) = updates, let latest = info.latest, latest != info.current
        else { return nil }
        return info
    }

    /// What the "Check for updates" area shows, or nothing before a check.
    public var updatesView: UpdatesView? {
        let page = newer?.url.flatMap(URL.init(string:))
        let version = update.version ?? newer?.latest ?? ""
        switch update.phase {
        case .starting:
            return UpdatesView(
                line: UpdateModel.downloading(version, done: 0, total: 0), progress: true,
                whatsNew: page)
        case .running(let done, let total, let note):
            let note = note ?? ""
            let line: String
            var fraction: Double?
            if note.hasPrefix("Getting") {
                line = UpdateModel.gettingReady(version)
            } else if note.hasPrefix("Checking") {
                line = UpdateModel.checkingDownload
            } else {
                line = UpdateModel.downloading(version, done: done, total: total)
                fraction = total > 0 ? min(1, Double(done) / Double(total)) : nil
            }
            return UpdatesView(
                line: line, progress: true, fraction: fraction, cancel: true, whatsNew: page)
        case .ready(let version, let command):
            return UpdatesView(
                line: UpdateModel.ready(version),
                detail: command == nil ? UpdateModel.readyDetail : nil, command: command,
                primary: command == nil ? .restart : nil, whatsNew: page)
        case .restarting:
            return UpdatesView(
                line: UpdateModel.restartingLine, primary: .restart, busy: true, whatsNew: page)
        case .failed(let reason):
            return UpdatesView(
                line: UpdateModel.failed(reason), primary: .tryAgain, whatsNew: page)
        case .idle:
            break
        }
        if checkingUpdates { return UpdatesView(line: "Checking…") }
        switch updates {
        case nil:
            return nil
        case .failed(let message):
            return UpdatesView(line: "Could not check: \(message)")
        case .found(let info):
            guard let latest = info.latest else { return nil }
            guard latest != info.current else {
                return UpdatesView(line: "LOW \(info.current) is the latest version.")
            }
            var view = UpdatesView(line: UpdateModel.available(latest), whatsNew: page)
            switch info.install {
            case .own:
                view.detail = UpdateModel.availableDetail
                view.primary = .update
            case .other(_, let why, let command):
                view.detail = why.isEmpty ? nil : why
                view.command = command
            case .unknown, nil:
                // An older host: the release page only.
                break
            }
            return view
        }
    }

    /// "Update" and "Try again": get the version the check found ready.
    public func startUpdate() async {
        await update.start(version: newer?.latest)
    }

    /// "Cancel" while the update downloads.
    public func cancelUpdate() async {
        await update.cancel()
    }

    /// "Restart now".
    public func restartToUpdate() async {
        await update.restart()
    }

    /// The main button of the area, whichever it is.
    public func performUpdate(_ button: UpdatesView.Button) async {
        switch button {
        case .update, .tryAgain: await startUpdate()
        case .restart: await restartToUpdate()
        }
    }

    /// "Copy" beside the command that updates this installation.
    public func copyUpdateCommand() {
        if let command = updatesView?.command { env.clipboard.copy(command) }
    }

    /// "What's new": the release page, the one place the app opens it.
    public func openWhatsNew() {
        if let page = updatesView?.whatsNew { env.urls.open(page) }
    }
}
