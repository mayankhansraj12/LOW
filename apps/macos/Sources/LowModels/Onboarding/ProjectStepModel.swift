import Foundation
import LowClient
import LowProtocol
import Observation

extension OnboardingModel {
    /// Step 3, "Open a project" (ui-spec 6.3): a folder chosen or dropped, the folders
    /// found from the terminal, and how much LOW asks before acting.
    @MainActor @Observable public final class ProjectStep {
        /// A permission mode as its radio card says it.
        public struct ModeOption: Hashable, Sendable, Identifiable {
            public var mode: PermissionMode
            public var title: String
            public var detail: String
            /// "Recommended".
            public var tag: String?

            public var id: PermissionMode { mode }
        }

        /// The three cards, in order; "Ask first" is chosen at first.
        public static let modes: [ModeOption] = [
            ModeOption(
                mode: .ask, title: "Ask first", detail: "Edits and commands ask before they run.",
                tag: "Recommended"),
            ModeOption(
                mode: .acceptEdits, title: "Accept edits",
                detail: "File edits inside the project run without asking. Commands still ask."),
            ModeOption(
                mode: .plan, title: "Plan only", detail: "Read-only. LOW proposes and you decide."),
        ]

        /// The folder chosen with "Choose a folder…" or dropped.
        public private(set) var folder: URL?
        /// The projects LOW knows already (`projects.list`): folders where `low` ran.
        public private(set) var found: [Project] = []
        public private(set) var ticked: Set<ProjectID> = []
        public private(set) var mode: PermissionMode = .ask

        @ObservationIgnored private let ctx: OnboardingContext
        @ObservationIgnored private var loaded = false

        init(ctx: OnboardingContext) {
            self.ctx = ctx
        }

        /// "Start" applies: a folder is chosen or ticked.
        public var canStart: Bool { folder != nil || !ticked.isEmpty }

        /// The folder's path as the drop area shows it: "~/code/api-server".
        public var folderPath: String? {
            folder.map { OnboardingFormat.prettyPath($0.path) }
        }

        /// A found project's path: "~/code/api-server".
        public func path(of project: Project) -> String {
            OnboardingFormat.prettyPath(project.path)
        }

        /// "last used 2 days ago".
        public func lastUsed(_ project: Project) -> String {
            let then = Date(timeIntervalSince1970: TimeInterval(project.lastOpened))
            return "last used \(OnboardingFormat.ago(then, now: ctx.env.clock.now()))"
        }

        // MARK: What the user does

        /// Read the projects found from the terminal, once.
        func load() async {
            guard !loaded else { return }
            loaded = true
            found = (try? await ctx.client.projects()) ?? []
        }

        /// "Choose a folder…".
        public func chooseFolder() async {
            if let url = await ctx.env.folders.pickFolder(prompt: "Choose") {
                folder = url
            }
        }

        /// A folder dropped on the drop area. Returns whether it was one.
        @discardableResult
        public func drop(_ urls: [URL]) -> Bool {
            guard let url = urls.first(where: ProjectStep.isFolder) else { return false }
            folder = url
            return true
        }

        public func toggle(_ id: ProjectID) {
            if ticked.remove(id) == nil { ticked.insert(id) }
        }

        public func choose(_ mode: PermissionMode) {
            guard ProjectStep.modes.contains(where: { $0.mode == mode }) else { return }
            self.mode = mode
        }

        // MARK: Start

        /// Add the chosen folder and the ticked ones (`projects.add`; one already listed
        /// comes back as it is), the chosen folder first.
        func add() async throws -> [Project] {
            var paths: [String] = []
            if let folder { paths.append(folder.path) }
            paths += found.filter { ticked.contains($0.id) }.map(\.path)
            var added: [Project] = []
            for path in paths {
                let project = try await ctx.client.addProject(path: path)
                if !added.contains(where: { $0.id == project.id }) { added.append(project) }
            }
            return added
        }

        nonisolated static func isFolder(_ url: URL) -> Bool {
            var isDirectory: ObjCBool = false
            return url.isFileURL
                && FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory)
                && isDirectory.boolValue
        }
    }
}
