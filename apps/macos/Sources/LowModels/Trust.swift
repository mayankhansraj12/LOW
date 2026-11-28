import Foundation
import LowClient
import LowProtocol

/// Workspace trust (ui-spec.md 4.3): "Trust <folder>?" before the first session of a folder
/// that is undecided and has its own settings or commands (`Project.trustPending`). The
/// session waits for the answer: "Trust", or "Don't trust" (the default, also Esc), goes to
/// the host with `projects.update {trusted}` and is kept in `trust.toml`, so the folder is
/// not asked about again; then the session opens with the answer applied.
@MainActor @Observable public final class TrustModel {
    /// The folder the dialog asks about.
    public private(set) var asking: Project?
    /// A window can show the dialog (`TrustDialog` is on screen). Without one nothing is
    /// asked and the folder stays untrusted, as `low -p` leaves it.
    @ObservationIgnored public var canAsk = false

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private var answer: CheckedContinuation<Bool, Never>?
    /// Others waiting for the dialog to be free.
    @ObservationIgnored private var queue: [CheckedContinuation<Void, Never>] = []
    /// Folders answered while the app runs, whatever a list on its way says.
    @ObservationIgnored private var answered: Set<ProjectID> = []

    public nonisolated static func title(_ name: String) -> String { "Trust \(name)?" }
    public nonisolated static let message =
        "This folder has its own settings or commands for LOW, in .low/ or imported by LOW.md. They are used only in folders you trust, since anyone could have written them. You can change this in Settings › Projects."
    public nonisolated static let trust = "Trust"
    public nonisolated static let dontTrust = "Don't trust"
    /// Beside "Trusted" in Settings › Projects for a folder nobody has answered yet.
    public nonisolated static let notDecided = "Not decided yet"

    public init(client: any LowClient) {
        self.client = client
    }

    /// Whether opening a session of `project` waits for an answer.
    public func needsAnswer(_ project: Project?) -> Bool {
        guard canAsk, let project else { return false }
        return project.trustPending && !answered.contains(project.id)
    }

    /// Ask about `project` when it needs an answer and record the answer; returns once the
    /// host has it (or could not write it: the toast says so through `failed`). The
    /// answer, or `nil` when nothing was asked.
    @discardableResult
    public func ensureAnswered(
        _ project: Project?, failed: (any Error) -> Void = { _ in }
    ) async -> Bool? {
        guard needsAnswer(project), let project else { return nil }
        while asking != nil {
            await withCheckedContinuation { queue.append($0) }
        }
        // Answered while this one waited for the dialog.
        guard !answered.contains(project.id) else { return nil }
        asking = project
        let trusted = await withCheckedContinuation { answer = $0 }
        answered.insert(project.id)
        do {
            _ = try await client.updateProject(ProjectUpdate(id: project.id, trusted: trusted))
        } catch {
            failed(error)
        }
        if !queue.isEmpty { queue.removeFirst().resume() }
        return trusted
    }

    /// The user's answer in the dialog: "Trust" (`true`) or "Don't trust" (`false`, also
    /// Esc).
    public func answer(_ trusted: Bool) {
        guard let answer else { return }
        self.answer = nil
        asking = nil
        answer.resume(returning: trusted)
    }
}
