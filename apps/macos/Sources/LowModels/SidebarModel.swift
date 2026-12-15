import Foundation
import LowClient
import LowProtocol
import Observation

/// A project heading as the sidebar draws it (5.13).
public struct ProjectHead: Hashable, Sendable {
    public var id: ProjectID
    public var name: String
    public var path: String
    public var isOpen: Bool
    public var isPinned: Bool
    /// Its folder is gone: the `alert` icon, and its sessions in `text_disabled`.
    public var isMissing: Bool
    /// Sessions listed under it.
    public var sessions: Int
    /// Sessions that wait for the user.
    public var needYou: Int
}

/// A session row as the sidebar draws it (5.13).
public struct SessionItem: Hashable, Sendable {
    public var id: SessionID
    public var project: ProjectID
    public var projectName: String
    /// As the host has it; empty until the session has a title ("New session").
    public var title: String
    public var state: RowState
    public var line2: String
    /// The host's words for the state, for the spoken value.
    public var detail: String?
    /// The time of last activity: "now", "2m", "12 Nov".
    public var time: String
    /// Finished while not on screen: the title is strong.
    public var isUnread: Bool
    /// Its project's folder is gone.
    public var isDisabled: Bool
    /// A new session that has not started yet.
    public var isPlaceholder: Bool
    public var isArchived: Bool
    /// A turn runs (archiving or quitting asks first, 7.8).
    public var isWorking: Bool
    /// The session's model ("local/bonsai-2.5-27b"), for the row's tooltip (4.3).
    public var model: String = ""
    /// While searching: the title's letters the query matched, as positions of its
    /// Unicode scalars ("New session" for an empty title), drawn in `text_strong`.
    public var matched: [Int] = []
    /// Its live sub-agents (plan-parallel-agents 4.6): the marker at the end of the second
    /// line, the `agents` glyph and the count, drawn while above 0.
    public var agents: Int = 0

    /// The row's accessible value with its sub-agents: "…, 3 sub-agents working".
    public var agentsValue: String? { RowText.agents(agents) }
}

/// One line of the sidebar's list.
public enum SidebarItem: Hashable, Sendable, Identifiable {
    case project(ProjectHead)
    case session(SessionItem)
    /// "Show 7 more" under a project's first sessions.
    case showMore(project: ProjectID, count: Int)
    /// "No sessions yet".
    case noSessions(project: ProjectID)
    /// A skeleton row while the project's sessions load.
    case loading(project: ProjectID, index: Int)

    public var id: String {
        switch self {
        case .project(let p): "project:" + p.id.rawValue
        case .session(let s): "session:" + s.id.rawValue
        case .showMore(let p, _): "more:" + p.rawValue
        case .noSessions(let p): "none:" + p.rawValue
        case .loading(let p, let i): "loading:\(p.rawValue):\(i)"
        }
    }
}

/// What the sidebar's list shows (6.1.1, "States of the whole sidebar").
public enum SidebarContent: Hashable, Sendable {
    /// The projects have not been listed yet.
    case loading
    /// "No projects yet" and "Add a project".
    case noProjects
    /// "No sessions match 'xyz'".
    case noMatch(String)
    case items([SidebarItem])

    public var items: [SidebarItem] {
        if case .items(let items) = self { return items }
        return []
    }

    /// The session rows, top to bottom.
    public var sessions: [SessionItem] {
        items.compactMap {
            if case .session(let s) = $0 { return s }
            return nil
        }
    }
}

/// The sidebar (6.1.1): the projects and their sessions as the host lists them, kept
/// current by `app.event`; the sessions this app opened that the host does not list yet;
/// search, the open and closed projects, "Show more", grouping and archived sessions; and
/// what the user does to them through the host (rename, archive, pin, remove).
@MainActor @Observable public final class SidebarModel: AppPart {
    public enum Grouping: String, Codable, CaseIterable, Sendable {
        /// Sessions under their projects (the default).
        case byProject
        /// One flat list, most recent first.
        case recent
    }

    /// A new session on its way, shown as a "Starting" row until `session.open` answers.
    public struct Placeholder: Hashable, Sendable {
        public var id: SessionID
        public var project: ProjectID
        public var model: String
        public var since: Int
    }

    /// Pinned first, then by last use, as `projects.list` orders them.
    public private(set) var projects: [Project] = []
    /// Saved sessions by project, newest first when listed; afterwards rows move only when
    /// the user sends a message (7.8).
    public private(set) var listed: [ProjectID: [SessionRow]] = [:]
    /// Archived sessions, while "Show archived" is on.
    public private(set) var archived: [ProjectID: [SessionRow]] = [:]
    /// Sessions open in the host that it does not list yet (new ones before they are saved).
    public private(set) var unlisted: [ProjectID: [SessionRow]] = [:]
    public private(set) var placeholders: [Placeholder] = []
    /// `projects.list` has answered.
    public private(set) var projectsLoaded = false
    /// Projects whose sessions have been listed.
    public private(set) var loaded: Set<ProjectID> = []
    /// Projects whose folder is missing.
    public private(set) var missing: Set<ProjectID> = []
    public var search = ""
    public private(set) var collapsed: Set<ProjectID> = []
    public private(set) var grouping: Grouping = .byProject
    public private(set) var showArchived = false
    /// Rows shown under a project beyond the first five.
    public private(set) var extra: [ProjectID: Int] = [:]
    /// Each session's live sub-agents, from its status (`AppEvent.status.agents`); a
    /// session with none is not in it.
    public private(set) var agents: [SessionID: Int] = [:]

    /// Whether a project's folder exists. The app looks at the disk; tests and the demo,
    /// whose folders are not on this machine, leave the default.
    @ObservationIgnored public var folderExists: @MainActor (String) -> Bool = { _ in true }
    /// The background commands that run in an open session (`AgentsModel.runningProcesses`;
    /// set by the app): an idle row's second line says "1 background command running".
    @ObservationIgnored public var runningProcesses: @MainActor (SessionID) -> Int = { _ in 0 }
    /// Statuses that arrived before their session's row.
    @ObservationIgnored private var early: [SessionID: (SessionStatus, String?)] = [:]
    @ObservationIgnored private var nextPlaceholder = 1
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    /// Sessions shown under a project before "Show more" (7.7), and how many it adds.
    public static let firstShown = 5
    public static let moreStep = 10
    /// Skeleton rows per project while its sessions load (5.16).
    public static let skeletonRows = 4
    /// The defaults key.
    public static let key = "sidebar"
    /// The one heading of the scratch folders' sessions (6.12: a session started without a
    /// project works in a scratch folder, listed under "No project").
    public static let noProject = ProjectID("scratch:")
    public static let noProjectName = "No project"

    private struct Saved: Codable {
        var collapsed: [ProjectID] = []
        var grouping: Grouping = .byProject
        var showArchived = false
    }

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        if let saved = env.defaults.value(Saved.self, forKey: SidebarModel.key) {
            collapsed = Set(saved.collapsed)
            grouping = saved.grouping
            showArchived = saved.showArchived
        }
        // The status line says whom a queued session waits behind, by title.
        LocalQueues.of(env).title = { [weak self] id in self?.row(id)?.title }
    }

    private func save() {
        let saved = Saved(
            collapsed: collapsed.sorted(), grouping: grouping, showArchived: showArchived)
        env.defaults.setValue(saved, forKey: SidebarModel.key)
    }

    // MARK: Reading

    /// The rows of each project: the unlisted ones first, then the listed ones.
    public var sessionsByProject: [ProjectID: [SessionRow]] {
        var out = listed
        for (project, rows) in unlisted { out[project] = rows + (out[project] ?? []) }
        return out
    }

    public func project(_ id: ProjectID) -> Project? {
        projects.first { $0.id == id }
    }

    /// The project a session belongs to, including new sessions and placeholders.
    public func project(of session: SessionID) -> ProjectID? {
        if let p = placeholders.first(where: { $0.id == session }) { return p.project }
        for (project, rows) in unlisted where rows.contains(where: { $0.id == session }) {
            return project
        }
        for (project, rows) in listed where rows.contains(where: { $0.id == session }) {
            return project
        }
        for (project, rows) in archived where rows.contains(where: { $0.id == session }) {
            return project
        }
        return nil
    }

    public func row(_ session: SessionID) -> SessionRow? {
        for rows in [unlisted, listed, archived] {
            for list in rows.values {
                if let row = list.first(where: { $0.id == session }) { return row }
            }
        }
        return nil
    }

    public func isPlaceholder(_ session: SessionID) -> Bool {
        placeholders.contains { $0.id == session }
    }

    /// Every session, in the sidebar's project order, archived ones left out.
    public var allSessions: [SessionRow] {
        projects.flatMap { p in (unlisted[p.id] ?? []) + (listed[p.id] ?? []) }
    }

    /// Sessions that wait for the user (the Dock badge, 6.7).
    public var needYouCount: Int {
        allSessions.filter { RowState($0.status).needsUser }.count
    }

    /// Sessions with a turn at work.
    public var workingCount: Int {
        allSessions.filter { $0.status.isActive }.count
    }

    /// The most recently used project: where "New session" starts without a selection.
    public var mostRecentProject: Project? {
        projects.max { $0.lastOpened < $1.lastOpened }
    }

    // MARK: What the list shows

    /// The list for a moment: `now` is Unix seconds, `connected` whether the host is up,
    /// `selection` is always shown even beyond "Show more".
    public func content(
        now: Int, utcOffset: Int = 0, connected: Bool = true, selection: SessionID? = nil
    ) -> SidebarContent {
        guard projectsLoaded else { return .loading }
        guard !projects.isEmpty else { return .noProjects }
        let query = search.trimmingCharacters(in: .whitespaces)
        let searching = !query.isEmpty
        func item(_ row: SessionRow, _ project: Project, archived: Bool = false) -> SessionItem {
            sessionItem(
                row, project: project, now: now, utcOffset: utcOffset, connected: connected,
                archived: archived)
        }
        func rows(of project: Project) -> [SessionItem] {
            var out = placeholders.filter { $0.project == project.id }.reversed().map {
                placeholderItem($0, project: project, now: now, utcOffset: utcOffset)
            }
            out += ((unlisted[project.id] ?? []) + (listed[project.id] ?? [])).map {
                item($0, project)
            }
            if showArchived {
                out += (archived[project.id] ?? []).map { item($0, project, archived: true) }
            }
            if searching {
                out = out.compactMap { item in
                    guard let match = SidebarModel.match(query, item.title) else { return nil }
                    var item = item
                    item.matched = match.positions
                    return item
                }
            }
            return out
        }

        if grouping == .recent {
            var all: [(SessionItem, Int)] = []
            for project in projects {
                let updated = Dictionary(
                    ((unlisted[project.id] ?? []) + (listed[project.id] ?? [])
                        + (archived[project.id] ?? [])).map { ($0.id, $0.updated) },
                    uniquingKeysWith: { a, _ in a })
                for s in rows(of: project) {
                    let time = updated[s.id] ?? placeholders.first { $0.id == s.id }?.since ?? 0
                    all.append((s, time))
                }
            }
            let sorted = all.enumerated().sorted { a, b in
                a.element.1 != b.element.1 ? a.element.1 > b.element.1 : a.offset < b.offset
            }
            let items = sorted.map { SidebarItem.session($0.element.0) }
            if searching && items.isEmpty { return .noMatch(query) }
            return .items(items)
        }

        var items: [SidebarItem] = []
        /// A heading and its rows: skeletons while they load, "No sessions yet", or the
        /// first rows and "Show more".
        func group(_ head: ProjectHead, _ sessions: [SessionItem], loading: Bool) {
            let id = head.id
            items.append(.project(head))
            guard head.isOpen else { return }
            if loading && sessions.isEmpty {
                for i in 0..<SidebarModel.skeletonRows {
                    items.append(.loading(project: id, index: i))
                }
                return
            }
            if sessions.isEmpty {
                items.append(.noSessions(project: id))
                return
            }
            var shown = searching ? sessions.count : SidebarModel.firstShown + extra[id, default: 0]
            if let selection, let at = sessions.firstIndex(where: { $0.id == selection }) {
                shown = max(shown, at + 1)
            }
            items += sessions.prefix(shown).map { .session($0) }
            let hidden = sessions.count - shown
            if hidden > 0 {
                items.append(.showMore(project: id, count: min(hidden, SidebarModel.moreStep)))
            }
        }
        for project in projects where !project.scratch {
            let sessions = rows(of: project)
            if searching && sessions.isEmpty { continue }
            let open = searching || !collapsed.contains(project.id)
            group(
                head(project, sessions: sessions, isOpen: open), sessions,
                loading: !loaded.contains(project.id))
        }
        // The scratch folders, last, as one heading: "No project".
        let scratch = projects.filter(\.scratch)
        if !scratch.isEmpty {
            let sessions = scratch.flatMap(rows(of:))
            if !(searching && sessions.isEmpty) {
                let open = searching || !collapsed.contains(SidebarModel.noProject)
                let head = ProjectHead(
                    id: SidebarModel.noProject, name: SidebarModel.noProjectName, path: "",
                    isOpen: open, isPinned: false, isMissing: false,
                    sessions: sessions.filter { !$0.isPlaceholder && !$0.isArchived }.count,
                    needYou: sessions.filter { $0.state.needsUser }.count)
                group(head, sessions, loading: scratch.contains { !loaded.contains($0.id) })
            }
        }
        if searching && items.isEmpty { return .noMatch(query) }
        return .items(items)
    }

    private func head(_ project: Project, sessions: [SessionItem], isOpen: Bool) -> ProjectHead {
        ProjectHead(
            id: project.id, name: project.name, path: project.path, isOpen: isOpen,
            isPinned: project.pinned, isMissing: missing.contains(project.id),
            sessions: sessions.filter { !$0.isPlaceholder && !$0.isArchived }.count,
            needYou: sessions.filter { $0.state.needsUser }.count)
    }

    private func sessionItem(
        _ row: SessionRow, project: Project, now: Int, utcOffset: Int, connected: Bool,
        archived: Bool
    ) -> SessionItem {
        let state = RowState(row.status, connected: connected)
        return SessionItem(
            id: row.id, project: project.id,
            projectName: project.scratch ? SidebarModel.noProjectName : project.name,
            title: row.title,
            state: state,
            line2: state == .idle && runningProcesses(row.id) > 0
                ? ProcessWordsText.running(runningProcesses(row.id))
                : RowText.secondLine(
                    state: state, detail: row.detail, model: row.model, turns: row.turns),
            detail: SidebarModel.carriesDetail(state)
                ? row.detail.flatMap { $0.isEmpty ? nil : $0 } : nil,
            time: RowText.relative(now: now, then: row.updated, utcOffset: utcOffset),
            isUnread: row.status == .finished, isDisabled: missing.contains(project.id),
            isPlaceholder: false, isArchived: archived, isWorking: row.status.isActive,
            model: row.model, agents: row.status.isActive ? agents[row.id] ?? 0 : 0)
    }

    /// The states whose second line carries the host's detail (5.13); with the engine
    /// down, a detail is out of date.
    nonisolated static func carriesDetail(_ state: RowState) -> Bool {
        switch state {
        case .running, .needsApproval, .failed, .finished: true
        case .idle, .starting, .asked, .queued, .disconnected: false
        }
    }

    private func placeholderItem(_ p: Placeholder, project: Project, now: Int, utcOffset: Int)
        -> SessionItem
    {
        SessionItem(
            id: p.id, project: project.id, projectName: project.name, title: "",
            state: .starting,
            line2: RowText.secondLine(state: .starting, detail: nil, model: p.model, turns: 0),
            detail: nil, time: RowText.relative(now: now, then: p.since, utcOffset: utcOffset),
            isUnread: false, isDisabled: false, isPlaceholder: true, isArchived: false,
            isWorking: true, model: p.model)
    }

    /// Whether a title matches a search, by the shared fuzzy scorer (6.1.1). The rows keep
    /// their order: the sidebar filters, it does not rank.
    public nonisolated static func matches(_ query: String, _ title: String) -> Bool {
        match(query, title) != nil
    }

    /// The match of a search in a title, with the letters it matched.
    public nonisolated static func match(_ query: String, _ title: String) -> Fuzzy.Match? {
        let shown = title.isEmpty ? "New session" : title
        return Fuzzy.match(query.trimmingCharacters(in: .whitespaces), in: shown)
    }

    // MARK: Changing what is shown

    public func setOpen(_ project: ProjectID, _ open: Bool) {
        if open { collapsed.remove(project) } else { collapsed.insert(project) }
        save()
    }

    /// "Show n more": ten more rows.
    public func showMore(_ project: ProjectID) {
        extra[project, default: 0] += SidebarModel.moreStep
    }

    public func setGrouping(_ grouping: Grouping) {
        self.grouping = grouping
        save()
    }

    /// "Show archived": lists each project's archived sessions too.
    public func setShowArchived(_ show: Bool) async throws {
        showArchived = show
        save()
        if show {
            for project in projects { try await refreshArchived(project.id) }
        } else {
            archived = [:]
        }
    }

    // MARK: Listing

    /// `projects.list`, then each project's sessions.
    public func refresh() async throws {
        let list = try await client.projects()
        projects = list
        projectsLoaded = true
        missing = Set(list.filter { $0.missing || !folderExists($0.path) }.map(\.id))
        let ids = Set(list.map(\.id))
        listed = listed.filter { ids.contains($0.key) }
        unlisted = unlisted.filter { ids.contains($0.key) }
        archived = archived.filter { ids.contains($0.key) }
        loaded.formIntersection(ids)
        // One project that cannot be listed does not keep the others from the sidebar.
        var failure: Error?
        for project in list {
            do {
                try await refreshSessions(project.id)
            } catch {
                failure = failure ?? error
            }
        }
        if let failure { throw failure }
    }

    /// `sessions.list` of one project (and its archived sessions while they are shown).
    public func refreshSessions(_ project: ProjectID) async throws {
        let rows = try await client.sessions(in: project)
        listed[project] = SidebarModel.merged(old: listed[project] ?? [], new: rows)
        loaded.insert(project)
        let ids = Set(rows.map(\.id))
        if let new = unlisted[project] {
            let rest = new.filter { !ids.contains($0.id) }
            unlisted[project] = rest.isEmpty ? nil : rest
        }
        applyEarly()
        if showArchived { try await refreshArchived(project) }
    }

    private func refreshArchived(_ project: ProjectID) async throws {
        archived[project] = try await client.sessions(in: project, archived: true)
    }

    /// The new list in the old order: rows move to the top only when the user sent a
    /// message in them since (their `turns` grew) or when they are new; the others keep
    /// their places (7.8: a change of state never moves a row).
    public nonisolated static func merged(old: [SessionRow], new: [SessionRow]) -> [SessionRow] {
        guard !old.isEmpty else { return new }
        let before = Dictionary(old.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let moved = new.filter { row in before[row.id].map { row.turns > $0.turns } ?? true }
        let movedIDs = Set(moved.map(\.id))
        let now = Dictionary(new.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let stayed = old.compactMap { now[$0.id] }.filter { !movedIDs.contains($0.id) }
        return moved + stayed
    }

    // MARK: New sessions

    /// Show a "Starting" row for a new session in a project until it opens.
    public func addPlaceholder(project: ProjectID, model: String, now: Int) -> Placeholder {
        let p = Placeholder(
            id: SessionID("starting-\(nextPlaceholder)"), project: project, model: model,
            since: now)
        nextPlaceholder += 1
        placeholders.append(p)
        return p
    }

    public func removePlaceholder(_ id: SessionID) {
        placeholders.removeAll { $0.id == id }
    }

    /// A session opened that the host may not list yet: give it a row.
    public func addOpened(_ id: SessionID, project: ProjectID, model: String, now: Int) {
        guard row(id) == nil else { return }
        var row = SessionRow(id: id, title: "", model: model, turns: 0, updated: now)
        if let (status, detail) = early.removeValue(forKey: id) {
            row.status = status
            row.detail = detail
        }
        unlisted[project, default: []].insert(row, at: 0)
    }

    // MARK: Events

    public func apply(_ event: HostEvent) {
        guard case .app(let e) = event else { return }
        switch e {
        case .status(let id, let status, let detail, let count):
            let live = status.isActive && count > 0 ? count : nil
            if agents[id] != live { agents[id] = live }
            if !update(
                id,
                {
                    $0.status = status; $0.detail = detail
                })
            {
                early[id] = (status, detail)
            }
        case .titled(let id, let title):
            update(id) { $0.title = title }
        case .sessionOpened(let id, let project, let model):
            addOpened(
                id, project: project, model: model, now: Int(env.clock.now().timeIntervalSince1970))
        case .sessionClosed(let id):
            agents[id] = nil
            for (project, rows) in unlisted where rows.contains(where: { $0.id == id }) {
                let rest = rows.filter { $0.id != id }
                unlisted[project] = rest.isEmpty ? nil : rest
            }
        default:
            break
        }
    }

    /// Change a session's row wherever it is listed. Returns whether there was one.
    @discardableResult
    private func update(_ id: SessionID, _ change: (inout SessionRow) -> Void) -> Bool {
        var found = false
        for (project, rows) in unlisted {
            if let i = rows.firstIndex(where: { $0.id == id }) {
                change(&unlisted[project]![i])
                found = true
            }
        }
        for (project, rows) in listed {
            if let i = rows.firstIndex(where: { $0.id == id }) {
                change(&listed[project]![i])
                found = true
            }
        }
        for (project, rows) in archived {
            if let i = rows.firstIndex(where: { $0.id == id }) {
                change(&archived[project]![i])
                found = true
            }
        }
        return found
    }

    private func applyEarly() {
        for (id, value) in early where row(id) != nil {
            update(id) {
                $0.status = value.0
                $0.detail = value.1
            }
            early[id] = nil
        }
    }

    // MARK: Through the host

    public func rename(_ session: SessionID, to title: String) async throws {
        guard let project = project(of: session) else { return }
        try await client.renameSession(session, in: project, to: title)
        update(session) { $0.title = title }
    }

    public func archive(_ session: SessionID, archived: Bool = true) async throws {
        guard let project = project(of: session) else { return }
        try await client.archiveSession(session, in: project, archived: archived)
        if archived {
            listed[project]?.removeAll { $0.id == session }
            unlisted[project]?.removeAll { $0.id == session }
        }
        try await refreshSessions(project)
    }

    /// A session closed before its first message leaves the sidebar (the host keeps
    /// nothing of it).
    public func drop(_ session: SessionID) {
        for project in unlisted.keys {
            unlisted[project]?.removeAll { $0.id == session }
            if unlisted[project]?.isEmpty == true { unlisted[project] = nil }
        }
        for project in listed.keys {
            listed[project]?.removeAll { $0.id == session && $0.turns == 0 }
        }
    }

    public func setPinned(_ project: ProjectID, _ pinned: Bool) async throws {
        _ = try await client.updateProject(ProjectUpdate(id: project, pinned: pinned))
        try await refresh()
    }

    public func remove(_ project: ProjectID) async throws {
        try await client.removeProject(project)
        projects.removeAll { $0.id == project }
        listed[project] = nil
        unlisted[project] = nil
        archived[project] = nil
    }

    public func add(path: String) async throws -> Project {
        let project = try await client.addProject(path: path)
        try await refresh()
        return project
    }
}
