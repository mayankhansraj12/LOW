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
        }
    }

    /// A session's banner (6.11).
    static func session(_ banner: SessionBanner) -> BannerWords {
        switch banner {
        case .folderMissing(let path):
            let shown = (path as NSString).abbreviatingWithTildeInPath
            return BannerWords(
                text: "The folder \(shown) was not found.", kind: .warning,
                actions: ["Remove the project"])
        case .couldNotLoad(let model):
            return BannerWords(
                text: "\(model) could not be loaded.", kind: .error,
                actions: ["Try again", "Open the model manager"])
        case .openFailed(let text):
            return BannerWords(text: text, kind: .error, actions: ["Try again"])
        case .downloading(let name, let percent):
            let banner = OnboardingModel.Banner.downloading(name: name, percent: percent)
            return BannerWords(text: banner.text, kind: .neutral, actions: [])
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
        }
    }
}

/// The banner of the session on screen, when there is one.
struct SessionBannerView: View {
    let model: AppModel
    let session: SessionID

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
            return [BannerAction(labels[0]) { model.requestRemove(project) }]
        case .couldNotLoad:
            return [
                BannerAction(labels[0]) { Task { await model.retry() } },
                BannerAction(labels[1]) { model.openModels() },
            ]
        case .openFailed:
            return [BannerAction(labels[0]) { Task { await model.retry() } }]
        case .downloading:
            return []
        }
    }
}
