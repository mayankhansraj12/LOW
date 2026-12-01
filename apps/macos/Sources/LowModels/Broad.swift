import Foundation
import LowClient
import LowProtocol

/// A very broad folder (`Project.broad`: the home folder, `/`, the top-level Desktop;
/// docs/trust.md): no chat works in one without asking. "New session" without a project
/// named goes to a scratch folder instead; a new session in the project by name, or a
/// folder added that is one, asks first: "This is your home folder." (or "This is a very
/// broad folder."), "LOW can read everything in it.", with "Use a scratch folder" (the
/// default), "Work here" and "Cancel". "Work here" goes to the host with
/// `projects.update {work_here}` and is kept in `acks.toml`, so the folder is not asked
/// about again, here or in the terminal.
@MainActor @Observable public final class BroadModel {
    /// What the dialog asks about.
    public struct Ask: Equatable, Sendable {
        public let project: Project
        public let kind: BroadFolder

        public init(project: Project, kind: BroadFolder) {
            self.project = project
            self.kind = kind
        }
    }

    /// What the user chose.
    public enum Choice: Equatable, Sendable {
        /// "Use a scratch folder": the default, also Return.
        case scratch
        /// "Work here": remembered for the folder.
        case workHere
        /// "Cancel", also Esc.
        case cancel
    }

    /// The folder the dialog asks about.
    public private(set) var asking: Ask?
    /// A window can show the dialog (`BroadDialog` is on screen). Without one nothing is
    /// asked, and a scratch folder is used.
    @ObservationIgnored public var canAsk = false

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private var answer: CheckedContinuation<Choice, Never>?
    /// Others waiting for the dialog to be free.
    @ObservationIgnored private var queue: [CheckedContinuation<Void, Never>] = []
    /// Folders answered "Work here" while the app runs, whatever a list on its way says.
    @ObservationIgnored private var answered: Set<ProjectID> = []

    // The words, as `low_view::words` has them (`tests/fixtures/ui/words.json`).
    public nonisolated static let homeTitle = "This is your home folder."
    public nonisolated static let wideTitle = "This is a very broad folder."
    public nonisolated static let detail = "LOW can read everything in it."
    public nonisolated static let useScratch = "Use a scratch folder"
    public nonisolated static let workHere = "Work here"
    public nonisolated static let cancel = "Cancel"
    /// The new-session view's line: where the chat works.
    public nonisolated static func workingIn(_ path: String) -> String { "Working in \(path)" }
    /// Beside it in a scratch folder.
    public nonisolated static let chooseFolder = "Choose a folder…"

    public nonisolated static func title(_ kind: BroadFolder) -> String {
        kind == .home ? homeTitle : wideTitle
    }

    public init(client: any LowClient) {
        self.client = client
    }

    /// Whether a new chat in `project` asks first: the kind of broad folder it is.
    public func needsAnswer(_ project: Project?) -> BroadFolder? {
        guard let project, let kind = project.broad, !answered.contains(project.id) else {
            return nil
        }
        return kind
    }

    /// Ask about `project` when it is a broad folder nobody chose "Work here" in; "Work
    /// here" is with the host when this returns (or could not be written: `failed` says
    /// so). The choice, or `nil` when nothing needed asking. With no window to ask in, a
    /// scratch folder.
    public func ask(_ project: Project?, failed: (any Error) -> Void = { _ in }) async -> Choice? {
        guard let project, let kind = needsAnswer(project) else { return nil }
        guard canAsk else { return .scratch }
        while asking != nil {
            await withCheckedContinuation { queue.append($0) }
        }
        // Answered while this one waited for the dialog.
        guard !answered.contains(project.id) else { return nil }
        asking = Ask(project: project, kind: kind)
        let choice = await withCheckedContinuation { answer = $0 }
        if choice == .workHere {
            answered.insert(project.id)
            do {
                _ = try await client.updateProject(ProjectUpdate(id: project.id, workHere: true))
            } catch {
                failed(error)
            }
        }
        if !queue.isEmpty { queue.removeFirst().resume() }
        return choice
    }

    /// The user's choice in the dialog.
    public func choose(_ choice: Choice) {
        guard let answer else { return }
        self.answer = nil
        asking = nil
        answer.resume(returning: choice)
    }
}
