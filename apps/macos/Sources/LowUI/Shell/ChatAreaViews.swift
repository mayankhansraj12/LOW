import Foundation
import LowModels
import LowProtocol
import SwiftUI

// What the chat area shows when it does not show a session (6.11, 6.12): the empty states,
// three skeleton blocks while a session opens, and the engine's error state.

/// The words of the chat area's empty states (6.12).
enum ChatAreaWords {
    static let noProjectsTitle = "Open a project folder"
    static let noProjectsText =
        "LOW works inside a folder: it reads, edits and runs code there. You can also drop a "
        + "folder on this window."
    static let addProject = "Add a project…"
    static let newSession = "New session"
    static let elsewhereTitle = "This session is open elsewhere"
    static let tryAgain = "Try again"

    static func startIn(_ project: String) -> String {
        "Start a session in \(project)"
    }

    /// Roles, names and values of what the chat area shows.
    @MainActor static func descriptors(_ model: AppModel) -> [A11yDescriptor] {
        // Adding a project and starting a session need the engine (6.11).
        let connected = model.host == .connected
        switch model.chatArea {
        case .engineFailure:
            return [EmptyState.descriptor(EngineFailureView.title, message: EngineFailureView.text)]
                + EngineFailureView.actions.map { LowButton.descriptor($0) }
        case .noProjects:
            return [
                EmptyState.descriptor(noProjectsTitle, message: noProjectsText),
                LowButton.descriptor(addProject, isEnabled: connected),
            ]
        case .pickSession(let project):
            guard let name = project.flatMap({ model.sidebar.project($0)?.name }) else { return [] }
            return [
                EmptyState.descriptor(startIn(name), message: nil),
                LowButton.descriptor(newSession, isEnabled: connected),
            ]
        case .opening:
            return [Skeleton.descriptor]
        case .problem(_, .elsewhere(let text)):
            return [
                EmptyState.descriptor(elsewhereTitle, message: text),
                LowButton.descriptor(tryAgain),
            ]
        case .problem:
            return []
        case .session:
            return []
        }
    }
}

/// The chat area without a session on screen.
struct ChatAreaPlaceholder: View {
    let model: AppModel

    var body: some View {
        let model = model
        switch model.chatArea {
        case .engineFailure:
            EngineFailureView(model: model)
        case .noProjects:
            EmptyState(
                ChatAreaWords.noProjectsTitle, message: ChatAreaWords.noProjectsText, icon: .folder,
                primary: EmptyStateAction(ChatAreaWords.addProject) {
                    Task { await model.addProject() }
                }
            )
            .disabled(model.host != .connected)
            .dropDestination(for: URL.self) { urls, _ in
                guard let folder = urls.first(where: \.hasDirectoryPath) ?? urls.first else {
                    return false
                }
                Task { await model.addProject(path: folder.path) }
                return true
            }
        case .pickSession(let project):
            if let project, let name = model.sidebar.project(project)?.name {
                VStack(spacing: Tokens.Space.sp16) {
                    EmptyState(
                        ChatAreaWords.startIn(name), icon: .chat,
                        primary: EmptyStateAction(ChatAreaWords.newSession) {
                            Task { await model.newSession(in: project) }
                        }
                    )
                    // Its own height, so the choice sits right under it.
                    .fixedSize(horizontal: false, vertical: true)
                    // The profile the session starts as (5.17, F5-03).
                    if model.profiles.count > 1 {
                        ProfileChoice(
                            profiles: model.profiles,
                            current: model.newProfile ?? model.defaultProfile
                        ) { model.newProfile = $0 == model.defaultProfile ? nil : $0 }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .disabled(model.host != .connected)
            } else {
                Color.clear
            }
        case .opening:
            OpeningView()
        case .problem(_, .elsewhere(let text)):
            EmptyState(
                ChatAreaWords.elsewhereTitle, message: text,
                primary: EmptyStateAction(ChatAreaWords.tryAgain) { Task { await model.retry() } })
        case .problem, .session:
            // The session's banner says what happened.
            Color.clear
        }
    }
}

/// A session on its way: three skeleton blocks in the transcript's column, after 150 ms
/// (6.1.3).
struct OpeningView: View {
    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp24) {
            ForEach(0..<3, id: \.self) { _ in Skeleton(lines: 3) }
        }
        .padding(Tokens.Layout.columnPad)
        .frame(maxWidth: Tokens.Layout.column)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

/// The engine stopped three times in a minute (6.11): the `error` icon, "The engine keeps
/// stopping", what that means, the last 50 lines it printed in a code block at most 240
/// high, and Try again (primary) · Copy details · Open the logs folder. The anatomy is the
/// empty state's (5.16), which has no room for the code block or a third button.
struct EngineFailureView: View {
    let model: AppModel
    @Environment(\.look) private var look

    static let title = "The engine keeps stopping"
    static let text = "Your sessions are saved. They resume when it runs again."
    static let actions = ["Try again", "Copy details", "Open the logs folder"]
    static let tailLines = 50

    var body: some View {
        let model = model
        VStack(spacing: 0) {
            LowIcon(.error, size: .large)
                .foregroundStyle(look.color(.textMuted))
                .padding(.bottom, Tokens.Space.sp8)
            Text(EngineFailureView.title)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            Text(EngineFailureView.text)
                .lowFont(.ui)
                .foregroundStyle(look.color(.textMuted))
                .multilineTextAlignment(.center)
                .frame(maxWidth: EmptyState.textWidth)
                .padding(.top, Tokens.Space.sp4)
            let tail = model.engineTail.suffix(EngineFailureView.tailLines)
            if !tail.isEmpty {
                ScrollView {
                    Text(tail.joined(separator: "\n"))
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.textMuted))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(Tokens.Space.sp12)
                }
                .frame(maxWidth: Tokens.Layout.column, maxHeight: 240)
                .fixedSize(horizontal: false, vertical: true)
                .background(
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                        .fill(look.color(.surface))
                )
                .padding(.top, Tokens.Space.sp16)
                .padding(.horizontal, Tokens.Space.sp24)
            }
            HStack(spacing: Tokens.Space.sp8) {
                LowButton(EngineFailureView.actions[1]) { model.copyEngineDetails() }
                LowButton(EngineFailureView.actions[2]) { model.openLogs() }
                LowButton(EngineFailureView.actions[0], variant: .primary) {
                    model.restartEngine()
                }
            }
            .padding(.top, Tokens.Space.sp16)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibility(
            EmptyState.descriptor(EngineFailureView.title, message: EngineFailureView.text),
            grouping: .contain)
    }
}
