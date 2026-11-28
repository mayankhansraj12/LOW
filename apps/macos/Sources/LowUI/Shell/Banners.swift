import Foundation
import LowModels
import LowProtocol
import SwiftUI

// Banners (5.15, 6.11): the app's across the top of the chat area (a sidebar that runs the
// window's full height leaves no room above it), and the session's under it. One of each.

/// The words, kind and buttons of a banner.
struct BannerWords: Equatable {
    var text: String
    var kind: BannerKind
    var actions: [String]

    /// The app's banner (6.11, 6.12).
    static func app(_ banner: AppBanner) -> BannerWords {
        switch banner {
        case .engineStopped(let attempt, let limit):
            BannerWords(
                text: "LOW's engine stopped. Restarting (attempt \(attempt) of \(limit)).",
                kind: .error, actions: [])
        case .noModel:
            BannerWords(
                text: OnboardingModel.Banner.noModel.text, kind: .neutral,
                actions: OnboardingModel.Banner.noModel.action.map { [$0] } ?? [])
        case .configProblem(let problem):
            BannerWords(
                text: ProblemWords.config(problem), kind: .error,
                actions: AppBannerView.configButtons.map(\.label))
        }
    }

    /// A session's banner (6.11).
    static func session(_ banner: SessionBanner) -> BannerWords {
        switch banner {
        case .folderMissing(let path):
            let shown = (path as NSString).abbreviatingWithTildeInPath
            return BannerWords(
                text: "The folder \(shown) was not found.", kind: .warning,
                actions: [ProblemAction.locateProject.label, ProblemAction.removeProject.label])
        case .couldNotLoad(let model):
            return BannerWords(
                text: "\(model) could not be loaded.", kind: .error,
                actions: ["Try again", "Open the model manager"])
        case .openFailed(let text):
            return BannerWords(text: text, kind: .error, actions: ["Try again"])
        case .downloading(let name, let percent):
            let banner = OnboardingModel.Banner.downloading(name: name, percent: percent)
            return BannerWords(text: banner.text, kind: .neutral, actions: [])
        case .problem(let banner):
            return BannerWords(
                text: banner.text, kind: BannerKind(banner.level),
                actions: banner.buttons.map(\.label))
        }
    }

    /// Roles and names: the banner, then its buttons.
    var descriptors: [A11yDescriptor] {
        [Banner.descriptor(text, kind: kind)] + actions.map { LowButton.descriptor($0) }
    }
}

/// The app's banner, when there is one.
struct AppBannerView: View {
    let model: AppModel

    var body: some View {
        if let banner = model.appBanner {
            let words = BannerWords.app(banner)
            Banner(words.text, kind: words.kind, actions: actions(banner, words.actions))
        }
    }

    private func actions(_ banner: AppBanner, _ labels: [String]) -> [BannerAction] {
        let model = model
        switch banner {
        case .engineStopped:
            return []
        case .noModel:
            // Onboarding's model step.
            return [BannerAction(labels[0]) { model.reopenOnboarding() }]
        case .configProblem:
            return AppBannerView.configButtons.map { button in
                BannerAction(button.label) { Task { await model.perform(button.action, for: nil) } }
            }
        }
    }

    /// "Open config.toml" and "Reload" (6.11).
    nonisolated static let configButtons = [
        ProblemButton(.openConfig), ProblemButton(.reloadConfig),
    ]
}

/// The banner of the session on screen, when there is one.
struct SessionBannerView: View {
    let model: AppModel
    let session: SessionID
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        if let banner = model.sessionBanner(for: session) {
            let words = BannerWords.session(banner)
            Banner(words.text, kind: words.kind, actions: actions(banner, words.actions))
        }
    }

    private func actions(_ banner: SessionBanner, _ labels: [String]) -> [BannerAction] {
        let model = model
        let session = session
        switch banner {
        case .folderMissing:
            guard let project = model.sidebar.project(of: session) else { return [] }
            return [
                BannerAction(labels[0]) { Task { await model.locateProject(project) } },
                BannerAction(labels[1]) { model.requestRemove(project) },
            ]
        case .couldNotLoad:
            return [
                BannerAction(labels[0]) { Task { await model.retry() } },
                BannerAction(labels[1]) { model.openModels() },
            ]
        case .openFailed:
            return [BannerAction(labels[0]) { Task { await model.retry() } }]
        case .downloading:
            return []
        case .problem(let banner):
            let run = ProblemButtonRunner(
                model: model, session: session, openSettings: openSettings)
            return banner.buttons.map { button in BannerAction(button.label) { run(button.action) }
            }
        }
    }
}

extension BannerKind {
    init(_ level: ProblemLevel) {
        switch level {
        case .warning: self = .warning
        case .error: self = .error
        }
    }
}

/// Carries out a problem's button: Settings and the file panel here, the rest in the app
/// model.
@MainActor struct ProblemButtonRunner {
    let model: AppModel
    let session: SessionID?
    let openSettings: OpenSettingsAction

    func callAsFunction(_ action: ProblemAction) {
        let model = model
        let session = session
        switch action {
        case .openProviders:
            model.settings.open(.providers)
            openSettings()
        case .locateServer:
            guard let path = MachineCard.chooseServer() else { return }
            Task { await model.locateServer(at: path) }
        default:
            Task { await model.perform(action, for: session) }
        }
    }
}
