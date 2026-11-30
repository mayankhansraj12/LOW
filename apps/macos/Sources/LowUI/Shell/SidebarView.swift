import Foundation
import LowModels
import LowProtocol
import SwiftUI

/// The sidebar (6.1.1): "New session" and the search field at the top, the projects and
/// their sessions in a list that scrolls, and at the foot the local model, downloads, the
/// model manager and settings. Opaque `sidebar` fill, no material. A folder dropped on it
/// becomes a project (7.4).
public struct SidebarView: View {
    let model: AppModel
    @Environment(\.look) private var look

    public init(model: AppModel) {
        self.model = model
    }

    public var body: some View {
        VStack(spacing: 0) {
            BrandRow(model: model)
            SidebarTop(model: model)
            SidebarList(model: model)
            SidebarFoot(model: model)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(look.color(.sidebar).ignoresSafeArea())
        .dropDestination(for: URL.self) { urls, _ in
            let folders = urls.filter { url in
                var isFolder: ObjCBool = false
                return FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder)
                    && isFolder.boolValue
            }
            guard !folders.isEmpty else { return false }
            Task { for folder in folders { await model.addProject(path: folder.path) } }
            return true
        }
    }
}

/// The brand row at the top (6.1.1): the mark 20 wide and the wordmark, drawn from their
/// paths, 36 high. The mark's hole is the app's status light: a ring at rest (the hole
/// itself), filled `accent` while a session works, `warning` while one needs the user,
/// `error` after a failure not yet seen; a change cross-fades in `fast_ms`. Its accessible
/// name is "LOW" and its value the light in words. The launch animation docks onto it, so
/// the row hides its own lockup while the launch plays; while the row is not shown it is
/// not the launch's target.
struct BrandRow: View {
    let model: AppModel
    @Environment(\.look) private var look
    @Environment(LaunchStage.self) private var launch: LaunchStage?

    /// The mark's width in the row.
    static let markWidth: CGFloat = 20

    /// Role, name and value (8.3).
    static func descriptor(_ light: BrandLight) -> A11yDescriptor {
        A11yDescriptor(.status, A11y.brand, value: light.words ?? "")
    }

    var body: some View {
        let size = BrandLockup.size(markWidth: Self.markWidth)
        let light = model.sidebar.brandLight
        HStack(spacing: 0) {
            BrandLockupView(light: light)
                .frame(width: size.width, height: size.height)
                .onGeometryChange(for: CGRect.self) {
                    $0.frame(in: .global)
                } action: {
                    launch?.dockFrame = $0
                }
                // A closed sidebar is no place to dock: the launch lands without it.
                .onDisappear { launch?.dockFrame = nil }
                .opacity(launch?.playing == true ? 0 : 1)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: 36)
        .accessibility(Self.descriptor(light), grouping: .combine)
    }
}

/// The lockup in `text_strong` with the light in its hole.
struct BrandLockupView: View {
    let light: BrandLight
    @Environment(\.look) private var look

    /// The light's colour; nil at rest, when the hole shows through.
    static func role(_ light: BrandLight) -> ColorRole? {
        switch light {
        case .rest: nil
        case .working: .accent
        case .needsYou: .warning
        case .failed: .error
        }
    }

    var body: some View {
        let role = Self.role(light)
        ZStack {
            BrandLockupShape().fill(look.color(.textStrong), style: Brand.fill)
            BrandHole()
                .fill(role.map { look.color($0) } ?? .clear)
                .animation(look.animation(.fast), value: role)
        }
        .accessibilityHidden(true)
    }
}

/// The mark's hole in a lockup's frame.
struct BrandHole: Shape {
    func path(in rect: CGRect) -> Path {
        Path(ellipseIn: BrandLockup.hole(in: rect))
    }
}

/// "New session" and the search field with its filter menu.
struct SidebarTop: View {
    let model: AppModel
    @FocusState private var searchFocused: Bool
    @State private var projectMenu = false
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    /// The filter button's value (8.3): the choices in effect, "Grouped by project,
    /// archived shown".
    @MainActor static func filterValue(_ sidebar: SidebarModel) -> String {
        let grouping = sidebar.grouping == .byProject ? "Grouped by project" : "Most recent first"
        return sidebar.showArchived ? grouping + ", archived shown" : grouping
    }

    /// Role, name and value of the filter button (8.3).
    @MainActor static func filterDescriptor(_ sidebar: SidebarModel) -> A11yDescriptor {
        IconButton.descriptor(name: A11y.filterSessions, hasMenu: true, value: filterValue(sidebar))
    }

    /// Role, name and state of "New session" (8.3): disabled while the engine is down.
    static func newSessionDescriptor(_ keymap: Keymap, enabled: Bool) -> A11yDescriptor {
        LowButton.descriptor(
            A11y.newSession, keycap: keymap.chord(.newSession), isEnabled: enabled)
    }

    var body: some View {
        @Bindable var sidebar = model.sidebar
        let enabled = model.host == .connected
        VStack(spacing: Tokens.Space.sp8) {
            Button {
                Task { await model.newSession() }
            } label: {
                HStack(spacing: Tokens.Space.sp6) {
                    LowIcon(.plus)
                    Text(A11y.newSession).lineLimit(1)
                    Spacer(minLength: Tokens.Space.sp8)
                }
            }
            .lowButtonStyle(.secondary)
            // No keycap at rest in the sidebar: the chord is in the tooltip (2.2, 5.8).
            .lowHelp(A11y.newSession, shortcut: .newSession)
            .disabled(!enabled)
            .accessibility(SidebarTop.newSessionDescriptor(keymap, enabled: enabled))
            .background {
                if projectMenu {
                    NativeMenuHost(entries: projectEntries, above: false, look: look) {
                        projectMenu = false
                    }
                }
            }
            HStack(spacing: Tokens.Space.sp4) {
                SearchField(A11y.searchSessions, text: $sidebar.search)
                    .focused($searchFocused)
                IconButton(
                    .filter, name: A11y.filterSessions, size: .small,
                    value: SidebarTop.filterValue(model.sidebar), menu: filterEntries)
            }
        }
        .padding([.horizontal, .top], Tokens.Space.sp8)
        .onChange(of: model.searchFocusSerial) { searchFocused = true }
        .onChange(of: model.projectMenuSerial) {
            if enabled { projectMenu = true }
        }
    }

    /// ⇧⌘N: the projects, then "Add a project…".
    private var projectEntries: [MenuEntry] {
        let model = model
        var entries: [MenuEntry] = model.sidebar.projects.map { project in
            let id = project.id
            return .item(
                MenuItem(project.name, id: id.rawValue) { Task { await model.newSession(in: id) } })
        }
        if !entries.isEmpty { entries.append(.separator) }
        entries.append(
            .item(
                MenuItem("Add a project…") {
                    Task { await model.addProject(thenStartSession: true) }
                }))
        return entries
    }

    /// "Group by project" or "Most recent first", and "Show archived" (6.1.1).
    private var filterEntries: [MenuEntry] {
        let sidebar = model.sidebar
        let archived = sidebar.showArchived
        return [
            .item(
                MenuItem("Group by project", isCurrent: sidebar.grouping == .byProject) {
                    sidebar.setGrouping(.byProject)
                }),
            .item(
                MenuItem("Most recent first", isCurrent: sidebar.grouping == .recent) {
                    sidebar.setGrouping(.recent)
                }),
            .separator,
            .item(
                MenuItem("Show archived", isCurrent: archived) {
                    Task { try? await sidebar.setShowArchived(!archived) }
                }),
        ]
    }
}

/// The list of projects and sessions (6.1.1): padding 8; a heading and its sessions 2
/// apart, a project 10 below the last row of the one before. Up and Down move across
/// projects; the list is windowed.
struct SidebarList: View {
    let model: AppModel
    @FocusState private var focus: String?
    @Environment(\.look) private var look

    /// The list's role and name (8.3).
    static let descriptor = A11yDescriptor(.list, A11y.sessions)

    /// "No sessions match 'xyz'".
    static func noMatch(_ query: String) -> String {
        "No sessions match '\(query)'"
    }

    static let noProjects = "No projects yet"
    static let addProject = "Add a project"
    static let noSessions = "No sessions yet"

    /// Space above an item: 10 before a project after another, 2 after a heading.
    static func gap(before index: Int, in items: [SidebarItem]) -> CGFloat {
        guard index > 0 else { return 0 }
        if case .project = items[index] { return 10 }
        if case .project = items[index - 1] { return Tokens.Space.sp2 }
        return 0
    }

    var body: some View {
        // Times are drawn again when the window gains focus; no timer runs for them.
        let _ = model.clockTick
        let content = model.sidebar.content(
            now: model.unixNow, utcOffset: model.utcOffset, connected: model.host == .connected,
            selection: model.selection)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                switch content {
                case .loading:
                    Skeleton(lines: SidebarModel.skeletonRows)
                        .padding(.horizontal, Tokens.Space.sp8)
                case .noProjects:
                    VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                        Text(SidebarList.noProjects)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                        LowButton(SidebarList.addProject, variant: .ghost, size: .small) {
                            Task { await model.addProject() }
                        }
                    }
                    .padding(.horizontal, Tokens.Space.sp8)
                case .noMatch(let query):
                    Text(SidebarList.noMatch(query))
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .padding(.horizontal, Tokens.Space.sp8)
                case .items(let items):
                    ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                        row(item)
                            .focused($focus, equals: item.id)
                            .padding(.top, SidebarList.gap(before: index, in: items))
                    }
                }
            }
            .padding(Tokens.Space.sp8)
            .onKeyPress(.upArrow) { move(-1, in: content.items) }
            .onKeyPress(.downArrow) { move(1, in: content.items) }
        }
        .scrollIndicators(.automatic)
        .accessibility(SidebarList.descriptor, grouping: .contain)
        .onChange(of: model.window.focusRequest?.serial) {
            guard model.window.focusRequest?.pane == .sidebar else { return }
            let rows = content.items.filter(\.takesFocus)
            let selected = model.selection.map { "session:" + $0.rawValue }
            focus = rows.first { $0.id == selected }?.id ?? rows.first?.id
        }
    }

    @ViewBuilder private func row(_ item: SidebarItem) -> some View {
        switch item {
        case .project(let head):
            ProjectRowView(head: head, model: model).equatable()
        case .session(let s):
            SessionRowView(item: s, isSelected: model.selection == s.id, model: model)
                .equatable()
        case .showMore(let project, let count):
            ShowMoreRow(count: count) { model.sidebar.showMore(project) }
        case .noSessions:
            Text(SidebarList.noSessions)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .padding(.leading, 30)
                .frame(maxWidth: .infinity, minHeight: look.size.row, alignment: .leading)
        case .loading:
            Skeleton(lines: 2)
                .padding(.leading, 30)
                .padding(.trailing, Tokens.Space.sp8)
                .frame(height: look.size.sessionRow)
        }
    }

    /// Up and Down: the row above or below the focused one, across projects.
    private func move(_ delta: Int, in items: [SidebarItem]) -> KeyPress.Result {
        let rows = items.filter(\.takesFocus)
        guard let focus, let here = rows.firstIndex(where: { $0.id == focus }) else {
            return .ignored
        }
        let next = here + delta
        guard rows.indices.contains(next) else { return .handled }
        self.focus = rows[next].id
        return .handled
    }
}

extension SidebarItem {
    /// Projects, sessions and "Show more" take focus; notes and skeletons do not.
    var takesFocus: Bool {
        switch self {
        case .project, .session, .showMore: true
        case .noSessions, .loading: false
        }
    }
}

/// The foot (6.1.1): the model manager's package draws it (the local model, downloads and
/// the navigation rows "Local models" and "Settings"); given the app, its rows open the
/// model manager and Settings.
struct SidebarFoot: View {
    let model: AppModel

    var body: some View {
        SidebarFooter(model: model)
    }
}
