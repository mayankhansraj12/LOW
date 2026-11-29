import LowModels
import LowProtocol
import SwiftUI

// The header (6.1.2) as the window's unified toolbar (9.2): the system's sidebar toggle,
// then project › title, and at the right the Allow everything chip (while the session is in
// that mode; a click returns it to Ask), the view switch, the changes chip, the inspector
// toggle and More. With no session selected it holds only the sidebar toggle and the word
// LOW; on the model manager's page, only the sidebar toggle.

/// The toolbar of the main window.
struct WorkspaceToolbar: ToolbarContent {
    let model: AppModel

    var body: some ToolbarContent {
        ToolbarItem(placement: .navigation) {
            HeaderCrumb(model: model)
        }
        ToolbarItem(placement: .automatic) {
            HeaderControls(model: model)
        }
    }
}

/// What the header says about the session on screen, for the views and the outline.
enum HeaderContent: Equatable {
    /// The model manager's page replaces the header.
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
            if view != nil, model.sessions.model(for: header.session)?.composer.mode == .allowAll {
                out.append(AllowAllChip.descriptor)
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
                        name: A11y.inspector, isOn: model.window.inspectorOpen,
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
                .padding(.horizontal, Tokens.Space.sp8)
        case .session(let header, _, _):
            HStack(spacing: Tokens.Space.sp6) {
                if let name = header.projectName, let project = header.project {
                    ProjectCrumb(name: name, project: project, model: model)
                    LowIcon(.chevronRight, size: .mini)
                        .foregroundStyle(look.color(.textDisabled))
                }
                SessionTitle(header: header, model: model)
            }
            .padding(.horizontal, Tokens.Space.sp8)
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
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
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

/// The view switch, the changes chip, the inspector toggle and More: 8 after the switch,
/// 4 between the controls at the right.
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
                        get: { model.window.inspectorOpen },
                        set: { open in paned { model.window.setInspector(open) } }),
                    shortcut: .inspector)
                IconButton(.more, name: A11y.moreActions, menu: moreMenu(session.id))
            }
            .padding(.horizontal, Tokens.Space.sp8)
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

/// The changes chip (6.1.2): `+18` in `diff_add` and `−4` in `diff_del`, `code_small` at
/// weight 500, in a ghost button `control` high. It opens the inspector on Changes and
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

    /// The session's changed files added up; nil when there are none (the chip hides).
    static func totals(_ changes: [ChangedFile]) -> Totals? {
        guard !changes.isEmpty else { return nil }
        return Totals(
            files: changes.count, added: changes.map(\.added).reduce(0, +),
            removed: changes.map(\.removed).reduce(0, +))
    }

    /// Role, name and value (8.3): "2 files, 42 added, 4 removed".
    static func descriptor(_ totals: Totals) -> A11yDescriptor {
        let files = totals.files == 1 ? "1 file" : "\(totals.files) files"
        return A11yDescriptor(
            .button, A11y.changes,
            value: "\(files), \(totals.added) added, \(totals.removed) removed")
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: Tokens.Space.sp6) {
                ForEach(FileRow.counts(added: totals.added, removed: totals.removed), id: \.0) {
                    text, role in
                    Text(text).foregroundStyle(look.color(role))
                }
            }
            .lowFont(.codeSmall, weight: .medium)
        }
        .lowButtonStyle(.ghost)
        .lowHelp(A11y.changes, shortcut: .changes)
        .accessibility(ChangesChip.descriptor(totals))
    }
}
