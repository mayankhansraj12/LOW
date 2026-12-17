import AppKit
import LowModels
import LowProtocol
import SwiftUI

/// The workspace route (6.1) and the model manager's (4.2) in one frame (9.2): a
/// `NavigationSplitView` under the unified toolbar, the sidebar its first column at
/// 216 to 420, the chat area its detail, and the inspector the trailing column that the
/// session screen presents. Which side panes are open follows the rule of 4.5 through the
/// window model, which every pane reads from the environment. Toasts, the palette's scrim
/// and the confirmation dialogs sit over all of it.
public struct WorkspaceView: View {
    let model: AppModel
    /// The panes' drawn widths, which the header band reads.
    @State private var panes = PaneMetrics()
    @Environment(\.look) private var look
    @Environment(\.openSettings) private var openSettings

    public init(model: AppModel) {
        self.model = model
    }

    public var body: some View {
        let window = model.window
        NavigationSplitView(
            columnVisibility: Binding(
                get: { window.sidebarOpen ? .all : .detailOnly },
                set: { window.setSidebar($0 != .detailOnly) })
        ) {
            SidebarView(model: model)
                // LOW's own toggle leads the header on every route; the system's goes (4.1).
                .toolbar(removing: .sidebarToggle)
                // Before the column's width, which must be the outermost modifier for the
                // split view to read it: wrapped, the column falls back to a fixed width.
                .onGeometryChange(for: Double.self) {
                    Double($0.size.width)
                } action: {
                    window.setSidebarWidth($0)
                }
                .navigationSplitViewColumnWidth(
                    min: PaneRule.sidebarMin, ideal: window.sidebarWidth, max: PaneRule.sidebarMax
                )
        } detail: {
            WorkspaceDetail(model: model, panes: panes)
        }
        .overlay { ToastsOverlay(model: model) }
        .agentSheetOverlay(model)  // The sub-agent sheet (6.18), a modal over the toasts.
        // Over the toasts (4.3); its keys are taken before any view's, the terminal's too.
        .paletteOverlay(model) { [openSettings] target in
            PaletteRoute.perform(
                target, on: model, openSettings: { openSettings() },
                quit: { NSApplication.shared.terminate(nil) })
        }
        .confirmationDialog(
            model.confirmation?.title ?? "",
            isPresented: Binding(
                get: { model.confirmation != nil },
                set: { if !$0 { model.confirmation = nil } }),
            titleVisibility: .visible, presenting: model.confirmation
        ) { asked in
            Button(asked.actionLabel, role: .destructive) {
                Task { await model.confirm(asked) }
            }
            Button("Cancel", role: .cancel) { model.confirmation = nil }
        } message: { asked in
            Text(asked.message)
        }
        // Asked before an undecided folder's first session opens (docs/trust.md).
        .trustDialog(model.trust)
        // Asked before a chat works in a very broad folder, the home folder (docs/trust.md).
        .broadDialog(model.broad)
        // Asked the first time Allow everything is chosen in a project (6.15).
        .allowAllDialog(model)
        .onGeometryChange(for: Double.self) {
            Double($0.size.width)
        } action: {
            model.windowResized(to: $0)
        }
        .background {
            WindowHooks(model: model, grow: window.growRequest, route: model.route, panes: panes)
        }
        .environment(window)
        .environment(\.openUsage) { [model] in model.openUsage($0) }
        .environment(\.isScratchFolder) { [model] path in
            model.sidebar.projects.contains { $0.scratch && $0.path == path }
        }
        .environment(\.chooseFolder) { [model] in
            Task { await model.addProject(thenStartSession: true) }
        }
    }
}

/// The detail column: the app's banner, then the model manager's page, or the session's
/// banner and the session screen, or what the chat area shows without a session.
struct WorkspaceDetail: View {
    let model: AppModel
    let panes: PaneMetrics
    @Environment(\.look) private var look

    var body: some View {
        let model = model
        VStack(spacing: 0) {
            AppBannerView(model: model)
            if model.route == .usage {
                UsageView(model: model.usage, onExit: { model.back() })
            } else if model.route == .models {
                // Its head is the window's toolbar; Esc goes back to the sessions; "Start a
                // session" after a download starts one with that model.
                ModelsView(
                    model: model.models, head: false, onExit: { model.back() },
                    onStartSession: { name in Task { await model.newSession(model: name) } },
                    sessionTitle: { id in
                        model.sidebar.row(id).map { $0.title.isEmpty ? "New session" : $0.title }
                    },
                    onOpenSession: { id in Task { await model.select(id) } })
            } else {
                switch model.chatArea {
                case .session(let id):
                    if let session = model.sessions.model(for: id) {
                        SessionBannerView(model: model, session: id)
                        KeptScreens(sessions: model.sessions, shown: id)
                            // Beside the inspector: the launch's mark is centred on it.
                            .launchPane(.content)
                            .onChange(of: Activity(session), initial: true) { _, now in
                                model.window.noteActivity(
                                    session: id, changes: now.changes, plan: now.plan)
                            }
                            // Outside the screens' identity: one inspector for every session.
                            .modifier(SessionInspector(session: session))
                    }
                case .problem(let id, _):
                    SessionBannerView(model: model, session: id)
                    ChatAreaPlaceholder(model: model)
                default:
                    ChatAreaPlaceholder(model: model)
                    if let first = model.waitingComposer {
                        // The first message, sent once the first session opens (6.3).
                        ComposerView(model: first)
                            .padding(.bottom, Tokens.Space.sp8)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // The chat pane, below the toolbar: the launch's mark stands in its middle.
        .launchPane(.column)
        // The band's one bottom hairline, from the sidebar's edge to the window's (4.1).
        .overlay(alignment: .top) { CardDivider() }
        .background(look.color(.background))
        // One solid band on every route (4.1), its items from the route.
        .headerBand(model, look: look, panes: panes)
    }

    /// What makes the inspector open by itself once (4.4).
    private struct Activity: Equatable {
        var changes: Bool
        var plan: Bool

        @MainActor init(_ session: SessionModel) {
            changes = !session.inspector.changes.isEmpty
            plan = !session.inspector.todos.isEmpty
        }
    }
}

/// The screens of the sessions shown last (L-04, ui-spec 10.2): the store keeps five
/// session models (one in low-memory mode), parked while another is shown, and their screens stay in the tree, so going
/// back to one shows it as it was left, its rows made and its scroll where it was. Only
/// the shown one is drawn, hit-tested, enabled and read by assistive technology; the
/// others are hidden, disabled (no focus, no key equivalents) and left out of the
/// accessibility tree. A session left behind is detached, so a hidden screen receives no
/// updates and asks for no frame.
struct KeptScreens: View {
    let sessions: SessionStore
    let shown: SessionID

    /// The screens in the tree: the kept models, the shown one always among them.
    @MainActor static func kept(_ sessions: SessionStore, shown: SessionID) -> [SessionID] {
        let recent = sessions.recent.filter { sessions.model(for: $0) != nil }
        return recent.contains(shown) ? recent : recent + [shown]
    }

    var body: some View {
        ZStack {
            ForEach(KeptScreens.kept(sessions, shown: shown), id: \.self) { id in
                if let session = sessions.model(for: id) {
                    let on = id == shown
                    SessionScreen(model: session, inspector: false)
                        .opacity(on ? 1 : 0)
                        .allowsHitTesting(on)
                        .disabled(!on)
                        .accessibilityHidden(!on)
                        .zIndex(on ? 1 : 0)
                }
            }
        }
    }
}
