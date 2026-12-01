import LowModels
import LowProtocol
import SwiftUI

/// "This is your home folder." (or "This is a very broad folder.") before a chat works in
/// a very broad folder (docs/trust.md), while `BroadModel.asking` names one: "LOW can read
/// everything in it.", the folder's path, and "Cancel" (Esc), "Work here" and "Use a
/// scratch folder", the default (Return). The scrim does not close it.
public struct BroadDialogView: View {
    let broad: BroadModel
    let ask: BroadModel.Ask
    @Environment(\.look) private var look

    public init(broad: BroadModel, ask: BroadModel.Ask) {
        self.broad = broad
        self.ask = ask
    }

    public var body: some View {
        DialogShell(BroadModel.title(ask.kind), message: BroadModel.detail) {
            Text(NewSessionView.folder(ask.project.path))
                .lowFont(.codeSmall)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .truncationMode(.middle)
        } actions: {
            LowButton(BroadModel.cancel, variant: .ghost) { broad.choose(.cancel) }
            LowButton(BroadModel.workHere) { broad.choose(.workHere) }
            LowButton(BroadModel.useScratch, variant: .primary) { broad.choose(.scratch) }
                .keyboardShortcut(.defaultAction)
        }
    }
}

private struct BroadPresenter: ViewModifier {
    let broad: BroadModel

    func body(content: Content) -> some View {
        content
            .lowSheet(
                isPresented: Binding(
                    get: { broad.asking != nil },
                    set: { if !$0 { broad.choose(.cancel) } })
            ) {
                if let ask = broad.asking {
                    BroadDialogView(broad: broad, ask: ask)
                        .interactiveDismissDisabled()
                        .onExitCommand { broad.choose(.cancel) }
                }
            }
            // Asked only while a window can show the question.
            .onAppear { broad.canAsk = true }
            .onDisappear { broad.canAsk = false }
    }
}

extension View {
    /// Mount the broad-folder question of `broad` here (once per window, over the
    /// workspace).
    public func broadDialog(_ broad: BroadModel) -> some View {
        modifier(BroadPresenter(broad: broad))
    }
}

private struct IsScratchKey: EnvironmentKey {
    static let defaultValue: (@MainActor (String) -> Bool)? = nil
}

private struct ChooseFolderKey: EnvironmentKey {
    static let defaultValue: (@MainActor () -> Void)? = nil
}

extension EnvironmentValues {
    /// Whether a session's folder is a scratch folder ("No project"); the window sets it,
    /// and the new-session view offers "Choose a folder…" there.
    public var isScratchFolder: (@MainActor (String) -> Bool)? {
        get { self[IsScratchKey.self] }
        set { self[IsScratchKey.self] = newValue }
    }

    /// "Choose a folder…": pick a folder of the user's and start a session there.
    public var chooseFolder: (@MainActor () -> Void)? {
        get { self[ChooseFolderKey.self] }
        set { self[ChooseFolderKey.self] = newValue }
    }
}
