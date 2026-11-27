import LowModels
import LowProtocol
import SwiftUI

/// The main window: onboarding, the workspace (sidebar and session) or the model manager.
public struct RootView: View {
    let model: AppModel

    public init(model: AppModel) {
        self.model = model
    }

    public var body: some View {
        switch model.route {
        case .onboarding:
            OnboardingView(model: model.onboarding)
        case .models:
            ModelsView(model: model.models)
        case .workspace:
            NavigationSplitView {
                SidebarView(model: model)
                    .navigationSplitViewColumnWidth(min: 200, ideal: 240, max: 360)
            } detail: {
                if let id = model.selection, let session = model.sessions.model(for: id) {
                    SessionScreen(model: session)
                } else {
                    ContentUnavailableView(
                        "No session", systemImage: "bubble.left.and.text.bubble.right",
                        description: Text("Choose a session in the sidebar."))
                }
            }
            .overlay(alignment: .bottom) { ToastsView(model: model) }
        }
    }
}

/// Short messages at the bottom of the window.
struct ToastsView: View {
    let model: AppModel

    var body: some View {
        VStack(spacing: 6) {
            ForEach(model.toasts) { toast in
                HStack(spacing: 8) {
                    Image(
                        systemName: toast.level == .error
                            ? "exclamationmark.triangle" : "info.circle")
                    Text(toast.text).lineLimit(3)
                    Button {
                        model.dismissToast(toast.id)
                    } label: {
                        Image(systemName: "xmark")
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel("Dismiss")
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8))
            }
        }
        .padding(12)
    }
}
