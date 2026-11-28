import LowModels
import LowProtocol
import SwiftUI

/// The main window (4.2): onboarding over the whole window, or the workspace and the model
/// manager in the shell (`Shell/Panes.swift`). It sets the look and the key map for
/// everything inside, from `hello` and the user's text size and density, and the window's
/// smallest size (640 x 400).
public struct RootView: View {
    let model: AppModel

    public init(model: AppModel) {
        self.model = model
    }

    public var body: some View {
        let look = model.look
        Group {
            switch model.route {
            case .onboarding:
                OnboardingView(model: model.onboarding)
                    .onExitCommand {
                        // Esc leaves a route other than the workspace (7.1), once there is a
                        // config to work with.
                        if model.env.info.hello?.hasConfig == true { model.route = .workspace }
                    }
            case .workspace, .models:
                WorkspaceView(model: model)
            }
        }
        .frame(minWidth: PaneRule.windowMinWidth, minHeight: PaneRule.windowMinHeight)
        .lowRoot(look)
        .environment(\.keymap, model.keymap)
        .preferredColorScheme(look.palette.dark ? .dark : .light)
    }
}
