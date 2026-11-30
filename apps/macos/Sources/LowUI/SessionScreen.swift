import LowModels
import LowProtocol
import SwiftUI

// Frozen after P0: how a session's panes fit together. Each pane package owns its view;
// this file only places them. Change it through the lead. The header lives in the shell
// (`Shell/HeaderToolbar.swift`), and whether the inspector is open, and how wide, is the
// window's (`WindowModel`, from the environment), so the pane rule of 4.5 can decide.

/// One session: the transcript with a pending approval as its last block, the composer and
/// the status bar, or the terminal view in their place; the inspector on the side.
///
/// The workspace builds a session's screen afresh on each switch but keeps one inspector
/// for every session (`SessionInspector`, outside the screen's identity): a new inspector
/// is a new split view, whose setup lays out everything beside it again.
public struct SessionScreen: View {
    @Bindable var model: SessionModel
    /// The screen has the inspector on its side; `false`: whoever shows it adds one.
    var inspector = true
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.keymap) private var keymap

    public init(model: SessionModel, inspector: Bool = true) {
        self.model = model
        self.inspector = inspector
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
        .modifier(SessionInspector(session: inspector ? model : nil))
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
}

/// The inspector beside a session's screen (4.4): open and as wide as the window says, on
/// the session's inspector. Its content is the session's alone; the column, a split view
/// in AppKit, stays while the session on screen changes. `nil`: no inspector here.
///
/// After a switch the inspector fills in once the session has attached and its transcript
/// had a frame to itself: the chat comes first, then the Review tab's diffs.
public struct SessionInspector: ViewModifier {
    let session: SessionModel?
    @Environment(WindowModel.self) private var window: WindowModel?
    @Environment(\.look) private var look
    /// Without a window model (previews, tests), the inspector's own state.
    @State private var showInspector = false
    /// The session whose inspector is drawn; another one waits (`Wait`).
    @State private var drawn: SessionID?

    /// How long the inspector of a session just shown waits after it attached: two frames
    /// at 60 Hz, for the transcript's.
    static let afterTranscript: Duration = .milliseconds(34)

    private struct Wait: Equatable {
        var id: SessionID
        var attached: Bool
    }

    public init(session: SessionModel?) {
        self.session = session
    }

    public func body(content: Content) -> some View {
        if let session {
            content.inspector(isPresented: shown) {
                Group {
                    if drawn == session.id {
                        InspectorView(model: session.inspector, approvals: session.approvals)
                            .id(session.id)
                    } else {
                        look.color(.background)
                    }
                }
                .task(id: Wait(id: session.id, attached: session.attachState == .attached)) {
                    guard drawn != session.id, session.attachState == .attached else { return }
                    // The first session the window shows is drawn at once.
                    if drawn != nil { try? await Task.sleep(for: Self.afterTranscript) }
                    if !Task.isCancelled { drawn = session.id }
                }
                .onGeometryChange(for: Double.self) {
                    Double($0.size.width)
                } action: {
                    window?.setInspectorWidth($0)
                }
                // 300, 360 and 640 (4.4); the ideal is the width the window remembers. The
                // outermost modifier, for the split view to read it: wrapped in another, the
                // column falls back to a fixed width that no drag changes.
                .inspectorColumnWidth(
                    min: Tokens.Layout.inspectorMin,
                    ideal: window.map { CGFloat($0.inspectorWidth) }
                        ?? Tokens.Layout.inspectorDefault,
                    max: Tokens.Layout.inspectorMax
                )
            }
        } else {
            content
        }
    }

    /// Whether the window has the inspector open, read here so that a change the window
    /// makes itself (a narrow window where only one pane fits) shows at once.
    private var shown: Binding<Bool> {
        guard let window else { return $showInspector }
        let open = window.inspectorOpen
        return Binding(get: { open }, set: { window.setInspector($0) })
    }
}
