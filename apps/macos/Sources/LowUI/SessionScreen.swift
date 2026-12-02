import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

// Frozen after P0: how a session's panes fit together. Each pane package owns its view;
// this file only places them. Change it through the lead. The header lives in the shell
// (`Shell/HeaderToolbar.swift`), and whether the inspector is open, and how wide, is the
// window's (`WindowModel`, from the environment), so the pane rule of 4.5 can decide.

/// One session: the transcript with a pending approval as its last block, the composer and
/// the status bar, or the terminal view in their place; the inspector on the side.
///
/// Review mode (4.5, `InspectorModel.reviewMode`) puts `ReviewModeView` in place of the
/// transcript and the composer, and closes the inspector meanwhile. The transcript stays in
/// the tree, hidden, so its scroll position survives; the status line stays, so a running
/// turn shows. A card that starts waiting brings the "Approval needed" pill, which returns
/// to the chat.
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
    @Environment(\.look) private var look

    public init(model: SessionModel, inspector: Bool = true) {
        self.model = model
        self.inspector = inspector
    }

    /// Review mode is on: the Review tab has the chat's place.
    var reviewing: Bool { model.viewMode == .rich && model.inspector.reviewMode }

    /// A card waits while the chat is hidden: the pill returns to it. It floats 12 above
    /// the bottom, or above the Review send bar while there are drafts (1.8), so the two
    /// never cover each other.
    @ViewBuilder private var approvalPill: some View {
        if model.approvals.pending.contains(where: {
            if case .approval = $0 { true } else { false }
        }) {
            JumpPillButton(pill: .approval) { model.inspector.setReviewMode(false) }
                .padding(
                    .bottom, SessionScreen.pillLift(sendBar: model.inspector.sendCount > 0, look)
                )
                .animation(look.animation(.base), value: model.inspector.sendCount > 0)
        }
    }

    /// How far the approval pill floats above review mode's bottom edge: 12, plus the send
    /// bar's height while it shows.
    static func pillLift(sendBar: Bool, _ look: Look) -> CGFloat {
        Tokens.Space.sp12 + (sendBar ? look.size.reviewSend : 0)
    }

    public var body: some View {
        Group {
            switch model.viewMode {
            case .rich:
                VStack(spacing: 0) {
                    ZStack {
                        VStack(spacing: 0) {
                            // A card that waits is the transcript's last block (5.21).
                            TranscriptView(model: model.transcript, approvals: model.approvals)
                            if let block = model.problemBlock {
                                ProblemBlockView(block: block) { [model] in model.onProblem?($0) }
                            }
                            ComposerView(model: model.composer)
                        }
                        // The whole chat area takes dropped files; the composer shows it.
                        .onDrop(of: [.fileURL], delegate: ChatDrop(composer: model.composer))
                        .opacity(reviewing ? 0 : 1)
                        .allowsHitTesting(!reviewing)
                        .accessibilityHidden(reviewing)
                        if reviewing {
                            ReviewModeView(model: model.inspector)
                                .overlay(alignment: .bottom) { approvalPill }
                                .transition(.opacity)
                        }
                    }
                    .animation(look.animation(.slow), value: reviewing)
                    StatusBarView(model: model.status)
                }
                .background(ApprovalWindowKeys(model: model.approvals))
                // ⌃T, ⌃O, End, ⌥↑, ⌥↓, ⇧⌘C and ⇧⌘I (7.1, Session).
                .background(
                    SessionKeyMonitor(keymap: keymap) { [model] request in
                        // The file chooser is the window's (plan-attachments 7.2).
                        if request == .attachFiles {
                            AddButton.pickFiles(into: model.composer)
                        } else {
                            model.perform(request)
                        }
                    })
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
                        InspectorView(
                            model: session.inspector, approvals: session.approvals,
                            agents: session.agents
                        )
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
    /// makes itself (a narrow window where only one pane fits) shows at once. Closed while
    /// review mode has the chat's place, giving its room back.
    private var shown: Binding<Bool> {
        let reviewing = session?.inspector.reviewMode == true
        guard let window else {
            return Binding(
                get: { showInspector && !reviewing }, set: { showInspector = $0 })
        }
        let open = window.inspectorOpen && !reviewing
        return Binding(
            get: { open },
            set: { on in
                // Closing it in review mode leaves the mode, not the window's choice.
                if reviewing { return }
                window.setInspector(on)
            })
    }
}
