import LowModels
import LowProtocol
import SwiftUI

// Frozen after P0: how a session's panes fit together. Each pane package owns its view;
// this file only places them. Change it through the lead. The header lives in the shell
// (`Shell/HeaderToolbar.swift`), and whether the inspector is open, and how wide, is the
// window's (`WindowModel`, from the environment), so the pane rule of 4.5 can decide.

/// One session: the transcript with a pending approval as its last block, the composer and
/// the status bar, or the terminal view in their place; the inspector on the side.
public struct SessionScreen: View {
    @Bindable var model: SessionModel
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.keymap) private var keymap
    /// Without a window model (previews, tests), the inspector's own state.
    @State private var showInspector = false

    public init(model: SessionModel) {
        self.model = model
    }

    public var body: some View {
        Group {
            switch model.viewMode {
            case .rich:
                VStack(spacing: 0) {
                    // A card that waits is the transcript's last block (5.21).
                    TranscriptView(model: model.transcript, approvals: model.approvals)
                    if let block = model.problemBlock {
                        ProblemBlockView(block: block) { [model] in model.onProblem?($0) }
                    }
                    ComposerView(model: model.composer)
                    StatusBarView(model: model.status)
                }
                .background(ApprovalWindowKeys(model: model.approvals))
                // ⌃T, ⌃O, End, ⌥↑, ⌥↓ and ⇧⌘C (7.1, Session).
                .background(SessionKeyMonitor(keymap: keymap) { [model] in model.perform($0) })
            case .terminal:
                TerminalView(model: model.terminal) {
                    model.viewMode = .rich
                    window?.setView(.rich, for: model.id)
                }
            }
        }
        .inspector(isPresented: inspectorShown) {
            InspectorView(model: model.inspector, approvals: model.approvals)
                // 300, 360 and 640 (4.4); the ideal is the width the window remembers.
                .inspectorColumnWidth(
                    min: Tokens.Layout.inspectorMin,
                    ideal: window.map { CGFloat($0.inspectorWidth) }
                        ?? Tokens.Layout.inspectorDefault,
                    max: Tokens.Layout.inspectorMax
                )
                .onGeometryChange(for: Double.self) {
                    Double($0.size.width)
                } action: {
                    window?.setInspectorWidth($0)
                }
        }
        // On the screen, not in the inspector: a rewind can start with the inspector closed.
        .rewindDialog(model.inspector)
        // The window's tab (⇧⌘D, opening by itself) and the inspector's (its tab bar) are
        // one: each follows the other.
        .onChange(of: window?.tab(for: model.id), initial: true) { _, tab in
            if let tab, tab != model.inspector.tab { model.inspector.show(tab) }
        }
        .onChange(of: model.inspector.tab) { _, tab in
            if let window, window.tab(for: model.id) != tab { window.setTab(tab, for: model.id) }
        }
    }

    private var inspectorShown: Binding<Bool> {
        guard let window else { return $showInspector }
        return Binding(get: { window.inspectorOpen }, set: { window.setInspector($0) })
    }
}
