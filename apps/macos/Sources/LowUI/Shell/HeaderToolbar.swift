import LowModels
import LowProtocol
import SwiftUI

// The header (4.1, 6.1.2) as the window's unified toolbar (9.2): one solid band in
// `background` with one bottom hairline, the same over every column and on every route.
// LOW's own sidebar toggle leads (the system's is removed, so there is one on every route),
// then project › title; at the chat column's trailing edge the Allow everything chip (while
// the session is in that mode; a click returns it to Ask), the view switch, the Review chip,
// the inspector toggle and More. With no session it holds the toggle and the word LOW; on a
// page (Usage, Models) the toggle, the page's title, and the page's controls at the trailing
// edge, in place of a head of its own (D13).

/// The toolbar of the main window.
struct WorkspaceToolbar: ToolbarContent {
    let model: AppModel

    var body: some ToolbarContent {
        ToolbarItem(placement: .navigation) {
            HeaderLead(model: model)
        }
        // The primary-action end: the trailing edge of the chat column, not after the title.
        ToolbarItem(placement: .primaryAction) {
            HeaderTrail(model: model)
        }
    }
}

extension View {
    /// The window's toolbar as one solid band (4.1): the items, the system's sidebar toggle
    /// removed, a visible `background` fill, and from macOS 26 no glass behind the items
    /// and a hard top scroll edge, so the transcript never shows under them. `panes` gives
    /// the inspector's drawn width, kept clear at the band's end.
    func headerBand(_ model: AppModel, look: Look, panes: PaneMetrics) -> some View {
        modifier(HeaderBand(model: model, look: look, panes: panes))
    }
}

private struct HeaderBand: ViewModifier {
    let model: AppModel
    let look: Look
    let panes: PaneMetrics

    func body(content: Content) -> some View {
        let band =
            content
            .toolbarBackground(look.color(.background), for: .windowToolbar)
            .toolbarBackground(.visible, for: .windowToolbar)
        if #available(macOS 26, *) {
            band
                .toolbar { GlasslessToolbar(model: model, inspector: panes.bandRoom) }
                .scrollEdgeEffectStyle(.hard, for: .top)
        } else {
            band.toolbar { WorkspaceToolbar(model: model) }
        }
    }
}

/// The toolbar from macOS 26: the same items with no glass behind them, and a flexible
/// space between them, which puts the controls at the column's trailing edge (the system
/// otherwise sets them right after the crumb). While the inspector shows and the toolbar
/// lays items out over it too, a clear item as wide as the inspector ends the band, so the
/// controls stay at the chat column's trailing edge rather than over the inspector.
@available(macOS 26, *)
private struct GlasslessToolbar: ToolbarContent {
    let model: AppModel
    /// The room to keep for the inspector: its drawn width, or 0.
    let inspector: CGFloat

    var body: some ToolbarContent {
        ToolbarItem(placement: .navigation) {
            HeaderLead(model: model)
        }
        .sharedBackgroundVisibility(.hidden)
        ToolbarSpacer(.flexible)
        ToolbarItem(placement: .primaryAction) {
            HeaderTrail(model: model)
        }
        .sharedBackgroundVisibility(.hidden)
        if inspector > 0 {
            ToolbarItem(placement: .primaryAction) {
                InspectorRoom(width: inspector)
            }
            .sharedBackgroundVisibility(.hidden)
        }
    }
}

/// The room the inspector's column takes at the band's end: nothing drawn, no hits. The
/// toolbar ends 8 before the window's edge, so the controls end 8 before the inspector's
/// divider, as they end 8 before the window's edge without it (6.1.2's side padding).
struct InspectorRoom: View {
    let width: CGFloat

    var body: some View {
        Color.clear
            .frame(width: width, height: 1)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// The band's leading part: the sidebar toggle, then the crumb or the page's title.
struct HeaderLead: View {
    let model: AppModel

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            SidebarToggle(
                isOn: Binding(
                    get: { model.window.sidebarOpen }, set: { model.window.setSidebar($0) }))
            switch model.route {
            case .usage: PageTitle(text: UsageWords.title)
            case .models: PageTitle(text: ModelsWords.title)
            default: HeaderCrumb(model: model)
            }
        }
    }
}

/// The band's trailing part: the session's controls, or the page's.
struct HeaderTrail: View {
    let model: AppModel

    var body: some View {
        switch model.route {
        case .usage: UsageHeadControls(model: model.usage)
        case .models: ModelsHeadControls(model: model.models)
        default: HeaderControls(model: model)
        }
    }
}

/// LOW's sidebar toggle (6.1.2): pressed while the sidebar is open. The band has the only
/// one in the window; a page's own head (drawn alone, outside the window) has another.
struct SidebarToggle: View {
    let isOn: Binding<Bool>
    @Environment(\.sidebarToggles) private var count

    var body: some View {
        IconButton(.sidebar, name: A11y.sidebar, isOn: isOn, shortcut: .sidebar)
            .onAppear { count?.onScreen += 1 }
            .onDisappear { count?.onScreen -= 1 }
    }
}

/// How many sidebar toggles a window has on screen: what a test gives the window to count
/// them on every route.
@MainActor final class SidebarToggleCount {
    var onScreen = 0
}

private struct SidebarTogglesKey: EnvironmentKey {
    static let defaultValue: SidebarToggleCount? = nil
}

extension EnvironmentValues {
    var sidebarToggles: SidebarToggleCount? {
        get { self[SidebarTogglesKey.self] }
        set { self[SidebarTogglesKey.self] = newValue }
    }
}

/// A page's title on the band, in `subheading`.
struct PageTitle: View {
    let text: String
    @Environment(\.look) private var look

    var body: some View {
        Text(text)
            .lowFont(.subheading)
            .foregroundStyle(look.color(.textStrong))
            .lineLimit(1)
            .accessibility(A11yDescriptor(.heading, text))
    }
}

/// What the header says about the session on screen, for the views and the outline.
enum HeaderContent: Equatable {
    /// A page (Usage, Models): the band holds the page's title and controls instead.
    case none
    /// No session: the word LOW.
    case app
    case session(HeaderInfo, view: ViewMode?, changes: ChangesChip.Totals?)

    static let word = "LOW"

    @MainActor init(_ model: AppModel) {
        guard model.route == .workspace else {
            self = .none
            return
        }
        guard let header = model.header else {
            self = .app
            return
        }
        let session = model.sessions.model(for: header.session)
        self = .session(
            header, view: session?.viewMode,
            changes: session.flatMap { ChangesChip.totals($0.inspector.changes) })
    }

    /// The roles, names and values of the header, left to right (8.3).
    @MainActor static func descriptors(_ model: AppModel, keymap: Keymap) -> [A11yDescriptor] {
        var out = [
            IconButton.descriptor(
                name: A11y.sidebar, isOn: model.window.sidebarOpen,
                shortcut: keymap.chord(.sidebar))
        ]
        switch HeaderContent(model) {
        case .none:
            break
        case .app:
            out.append(A11yDescriptor(.text, HeaderContent.word))
        case .session(let header, let view, let changes):
            if let name = header.projectName {
                out.append(A11yDescriptor(.menuButton, name))
            }
            out.append(A11yDescriptor(.heading, SessionListRow.shownTitle(header.title)))
            let session = model.sessions.model(for: header.session)
            if view != nil, session?.composer.mode == .allowAll {
                out.append(AllowAllChip.descriptor)
            }
            if view != nil, let chip = session?.agents.chip {
                out.append(AgentsChip.descriptor(chip))
            }
            if let view {
                let switcher = Segmented<ViewMode>.descriptor(
                    name: A11y.view, labels: [A11y.rich, A11y.terminal],
                    selected: view == .rich ? 0 : 1)
                out.append(switcher.group)
                out += switcher.segments
            }
            if let changes { out.append(ChangesChip.descriptor(changes)) }
            if view != nil {
                out.append(
                    IconButton.descriptor(
                        name: A11y.inspector, isOn: HeaderControls.inspectorShown(model),
                        shortcut: keymap.chord(.inspector)))
                out.append(IconButton.descriptor(name: A11y.moreActions, hasMenu: true))
            }
        }
        return out
    }
}

/// Project › title, or the word LOW.
struct HeaderCrumb: View {
    let model: AppModel
    @Environment(\.look) private var look

    var body: some View {
        switch HeaderContent(model) {
        case .none:
            EmptyView()
        case .app:
            Text(HeaderContent.word)
                .lowFont(.uiStrong)
                .foregroundStyle(look.color(.textStrong))
        case .session(let header, _, _):
            HStack(spacing: Tokens.Space.sp6) {
                if let name = header.projectName, let project = header.project {
                    ProjectCrumb(name: name, project: project, model: model)
                    LowIcon(.chevronRight, size: .mini)
                        .foregroundStyle(look.color(.textDisabled))
                }
                SessionTitle(header: header, model: model)
            }
        }
    }
}

/// The project's name (`ui`, `text_muted`); a click opens its menu.
struct ProjectCrumb: View {
    let name: String
    let project: ProjectID
    let model: AppModel
    @State private var menuOpen = false
    @Environment(\.look) private var look

    var body: some View {
        Button {
            menuOpen = true
        } label: {
            Interactive(isSelected: menuOpen) { state in
                Text(name)
                    .lowFont(.ui)
                    .lineLimit(1)
                    .foregroundStyle(
                        look.color(state.isHovered || menuOpen ? .text : .textMuted)
                    )
                    .focusRing(state.isFocused, corner: Tokens.Radius.xs)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        // Where the session works, always to hand (docs/trust.md).
        .help(model.sidebar.project(project).map { NewSessionView.folder($0.path) } ?? "")
        .background {
            if menuOpen {
                NativeMenuHost(entries: menu, above: false, look: look) { menuOpen = false }
            }
        }
        .accessibility(A11yDescriptor(.menuButton, name))
    }

    /// New session here · Show in the file manager · Copy path.
    private var menu: [MenuEntry] {
        let model = model
        let project = project
        return [
            .item(MenuItem("New session here") { Task { await model.newSession(in: project) } }),
            .item(MenuItem("Show in the file manager") { model.reveal(project) }),
            .item(MenuItem("Copy path") { model.copyPath(project) }),
        ]
    }
}

/// The session's title (`ui_strong`, `text_strong`, cut with an ellipsis; "New session"
/// until it has one). A double click, or Enter with focus on it, renames it in place: a
/// small field where Enter saves and Esc cancels.
struct SessionTitle: View {
    let header: HeaderInfo
    let model: AppModel
    @State private var draft = ""
    @FocusState private var fieldFocused: Bool
    @Environment(\.look) private var look

    /// The rename field's name. (8.3 names no such element.)
    static let fieldName = "Title"

    var body: some View {
        let shown = SessionListRow.shownTitle(header.title)
        if model.renaming == header.session {
            FieldBox(size: .small, state: ControlState(isFocused: fieldFocused)) {
                TextField("", text: $draft)
                    .textFieldStyle(.plain)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.text))
                    .tint(look.color(.accent))
                    .focused($fieldFocused)
                    .focusEffectDisabled()
                    .onSubmit { Task { await model.commitRename(draft) } }
                    .onExitCommand { model.cancelRename() }
                    .accessibility(FieldLook.descriptor(SessionTitle.fieldName, value: draft))
            }
            .frame(minWidth: 160, idealWidth: 280, maxWidth: 360)
            .onAppear {
                draft = header.title
                fieldFocused = true
            }
            .onChange(of: fieldFocused) { _, focused in
                if !focused && model.renaming == header.session { model.cancelRename() }
            }
        } else {
            Text(shown)
                .lowFont(.uiStrong)
                .foregroundStyle(look.color(.textStrong))
                .lineLimit(1)
                .truncationMode(.tail)
                .help(shown)
                .contentShape(Rectangle())
                .onTapGesture(count: 2) { startRename() }
                .focusable(!header.isPlaceholder, interactions: .activate)
                .onKeyPress(.return) {
                    startRename()
                    return .handled
                }
                .accessibility(A11yDescriptor(.heading, shown))
                .accessibilityAction(named: Text("Rename")) { startRename() }
        }
    }

    private func startRename() {
        guard !header.isPlaceholder else { return }
        Task { await model.startRename(header.session) }
    }
}

/// The Allow everything chip, the Sub-agents chip, the view switch, the Review chip, the
/// inspector toggle and More: 8 after the switch, 4 between the controls at the right.
struct HeaderControls: View {
    let model: AppModel
    @Environment(\.look) private var look

    /// A side pane opens and closes by its width on `smooth` (1.7 #13).
    private func paned(_ change: () -> Void) {
        withAnimation(look.spring(.smooth), change)
    }

    var body: some View {
        if case .session(let header, let view?, let changes) = HeaderContent(model),
            let session = model.sessions.model(for: header.session)
        {
            HStack(spacing: Tokens.Space.sp4) {
                if session.composer.mode == .allowAll {
                    AllowAllChip { session.composer.setMode(.ask) }
                }
                if let chip = session.agents.chip {
                    AgentsChip(
                        chip: chip, agents: session.agents,
                        compact: AgentsChip.compact(model)
                    ) { paned { model.toggleAgents() } }
                    .transition(
                        look.reducesMotion
                            ? .identity
                            : .asymmetric(
                                insertion: .opacity.combined(
                                    with: .scale(scale: Tokens.Motion.pillScale)
                                ).animation(look.animation(.base)),
                                removal: .opacity.animation(look.animation(.fast))))
                }
                Segmented(
                    A11y.view,
                    selection: Binding(
                        get: { view }, set: { model.setView($0, for: session.id) }),
                    segments: [
                        Segment(ViewMode.rich, A11y.rich, icon: .chat),
                        Segment(ViewMode.terminal, A11y.terminal, icon: .terminal),
                    ]
                )
                .lowHelp("Terminal view", shortcut: .viewTerminal)
                .padding(.trailing, Tokens.Space.sp4)
                if let changes {
                    ChangesChip(totals: changes) { paned { model.toggleChanges() } }
                }
                IconButton(
                    .inspector, name: A11y.inspector,
                    isOn: Binding(
                        get: { HeaderControls.inspectorShown(model) },
                        set: { _ in paned { HeaderControls.toggleInspector(model) } }),
                    shortcut: .inspector)
                IconButton(.more, name: A11y.moreActions, menu: moreMenu(session.id))
            }
        }
    }

    /// The session on screen is in review mode (4.5), where the inspector's pane is closed.
    @MainActor static func reviewing(_ model: AppModel) -> InspectorModel? {
        guard model.route == .workspace,
            let session = model.selection.flatMap({ model.sessions.model(for: $0) }),
            session.viewMode == .rich, session.inspector.reviewMode
        else { return nil }
        return session.inspector
    }

    /// The toggle's pressed look: the inspector is on screen.
    @MainActor static func inspectorShown(_ model: AppModel) -> Bool {
        model.window.inspectorOpen && reviewing(model) == nil
    }

    /// The toggle, ⌥⌘B and View › Inspector: in review mode they leave it, giving the chat
    /// back with the inspector as the window had it (plan 1.13); otherwise they open or
    /// close the inspector.
    @MainActor static func toggleInspector(_ model: AppModel) {
        if let review = reviewing(model) {
            review.setReviewMode(false)
        } else {
            model.toggleInspector()
        }
    }

    /// Rename, Copy resume command, Archive. "Export…" and "Delete…" are left out: the host
    /// can do neither yet.
    private func moreMenu(_ id: SessionID) -> [MenuEntry] {
        let model = model
        return [
            .item(MenuItem("Rename") { Task { await model.startRename(id) } }),
            .item(MenuItem("Copy resume command") { model.copyResumeCommand(id) }),
            .item(MenuItem("Archive") { Task { await model.requestArchive(id) } }),
        ]
    }
}

/// The Sub-agents chip (plan-parallel-agents 4.2): while the running turn has sub-agents,
/// "3 sub-agents" ("3 sub-agents · 1 waiting", "· 1 failed", "· 1 stopped"), the count alone
/// in a compact window. `accent` while they work, `warn` with the diamond while one waits
/// for the user, quiet with `check`, `cross` or `dash` once all ended and the turn goes on.
/// Its glyph is a still picture. A click, Enter or Space shows the Agents tab; again, it
/// closes the inspector (⇧⌘G). Named "Sub-agents"; its value is the counts in words. After
/// "Stop this sub-agent" it says "Stopped".
struct AgentsChip: View {
    let chip: AgentChip
    let agents: AgentsModel
    let compact: Bool
    let action: () -> Void
    @Environment(\.keymap) private var keymap

    /// Role, name and value (4.12): the name does not change as the counts do.
    static func descriptor(_ chip: AgentChip) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.subAgents, value: chip.value)
    }

    /// The variant, glyph and glyph colour of a tone (4.2's table).
    static func look(_ tone: AgentChipTone) -> (ChipVariant, Glyph, ColorRole) {
        switch tone {
        case .live: (.accent, .ringDot, .accent)
        case .waiting: (.warn, .diamondFilled, .warning)
        case .done: (.quiet, .check, .successQuiet)
        case .failed: (.quiet, .cross, .errorQuiet)
        case .stopped: (.quiet, .dash, .textMuted)
        }
    }

    /// The tooltip: the counts, the batch's time, then the chord.
    static func tooltip(_ chip: AgentChip, time: String?) -> String {
        ([chip.value.replacingOccurrences(of: ", ", with: " · ")] + [time].compactMap { $0 })
            .joined(separator: " · ")
    }

    /// The count alone (4.2): in a compact window (below 640), and when the chat column the
    /// header's controls end at is narrower than `roomyColumn`, so the controls stay in
    /// the band rather than in its overflow menu.
    @MainActor static func compact(_ model: AppModel) -> Bool {
        let w = model.window
        let column =
            w.width - (w.sidebarOpen ? w.sidebarWidth : 0)
            - (w.inspectorOpen ? w.inspectorWidth : 0)
        return w.width < Double(Tokens.Layout.breakpointCompact) || column < roomyColumn
    }

    /// The chat column's width from which the chip has room for its words.
    static let roomyColumn = 800.0

    /// What "Stop this sub-agent" announces (4.12).
    static let stopped = "Stopped"

    var body: some View {
        let (variant, glyph, role) = AgentsChip.look(chip.tone)
        let time = agents.batchStartMs.map { AgentFormat.clock(ms: agents.nowMs - $0) }
        Chip(
            compact ? chip.compact : chip.label, variant: variant, mark: .glyph(glyph),
            markRole: role, name: A11y.subAgents, action: action
        )
        .help(
            IconButton.tooltip(
                AgentsChip.tooltip(chip, time: time), shortcut: keymap.chord(.agents))
        )
        .accessibilityValue(Text(chip.value))
        .onChange(of: agents.stops) {
            AccessibilityNotification.Announcement(AgentsChip.stopped).post()
        }
    }
}

/// The chip a session in Allow everything shows in the header (plan-frontier 3.1.3):
/// "Allow everything" on `warning_soft` with the shield in `warning`. A click returns the
/// session to Ask, which its name says.
struct AllowAllChip: View {
    let action: () -> Void

    static let descriptor = Chip.descriptor(A11y.stopAllowingEverything, clickable: true)

    var body: some View {
        Chip(
            A11y.allowEverything, variant: .warn, mark: .icon(.shield),
            name: A11y.stopAllowingEverything, action: action
        )
        .lowHelp("Back to Ask")
    }
}

/// The Review chip (6.1.2): "Review 4", the number of changed files, in `small` at weight
/// 500, neutral, in a ghost button `control` high. No coloured counts in the chrome: they are
/// in its tooltip ("4 files, 50 added, 8 removed"). It opens the inspector on Review and
/// closes it when it is already there (⇧⌘D).
struct ChangesChip: View {
    struct Totals: Equatable {
        var files: Int
        var added: Int
        var removed: Int
    }

    let totals: Totals
    let action: () -> Void
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    /// The session's changed files added up; nil when there are none (the chip hides).
    static func totals(_ changes: [ChangedFile]) -> Totals? {
        guard !changes.isEmpty else { return nil }
        return Totals(
            files: changes.count, added: changes.map(\.added).reduce(0, +),
            removed: changes.map(\.removed).reduce(0, +))
    }

    /// What the chip reads: "Review 4".
    static func label(_ totals: Totals) -> String {
        "\(A11y.review) \(totals.files)"
    }

    /// The counts in words: "2 files, 42 added, 4 removed".
    static func counts(_ totals: Totals) -> String {
        let files = totals.files == 1 ? "1 file" : "\(totals.files) files"
        return "\(files), \(totals.added) added, \(totals.removed) removed"
    }

    /// Role, name and value (8.3): "2 files, 42 added, 4 removed".
    static func descriptor(_ totals: Totals) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.review, value: counts(totals))
    }

    var body: some View {
        Button(action: action) {
            Text(ChangesChip.label(totals))
                .lowFont(.small, weight: .medium, tabular: true)
                .lineLimit(1)
        }
        .lowButtonStyle(.ghost)
        .help(IconButton.tooltip(ChangesChip.counts(totals), shortcut: keymap.chord(.changes)))
        .accessibility(ChangesChip.descriptor(totals))
    }
}
