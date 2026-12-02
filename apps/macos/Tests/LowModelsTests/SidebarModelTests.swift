import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// 2026-11-27 12:00 UTC: the clock of the shell's tests.
let shellNow = 1_795_780_800

extension Hello {
    /// A host with a config and a default local model.
    static func shellTest(defaultModel: String? = "local/granite-4.2-3b", hasConfig: Bool = true)
        -> Hello
    {
        Hello(
            version: "0.1.0", hasConfig: hasConfig, defaultModel: defaultModel, totalRamMb: 16384,
            paths: HostPaths(
                config: "/home/demo/.config/low", data: "/home/demo/.local/share/low",
                state: "/home/demo/.local/state/low", cache: "/home/demo/.cache/low"),
            theme: .lowDark)
    }
}

func project(_ id: ProjectID, _ name: String, pinned: Bool = false, opened: Int = 0) -> Project {
    Project(
        id: id, path: "/home/demo/code/\(name)", name: name, lastOpened: shellNow - opened,
        pinned: pinned)
}

func session(
    _ id: SessionID, _ title: String, status: SessionStatus = .idle, detail: String? = nil,
    model: String = "local/granite-4.2-3b", turns: Int = 1, ago: Int = 120
) -> SessionRow {
    var row = SessionRow(
        id: id, title: title, model: model, turns: turns, updated: shellNow - ago, status: status)
    row.detail = detail
    return row
}

/// A FakeHost with projects and sessions that the calls change, as the real host would. Its
/// handlers hold it, so it lives as long as the FakeHost a model talks to.
final class ScriptedHost: @unchecked Sendable {
    let fake = FakeHost()
    private let lock = NSLock()
    private var projects: [Project]
    private var lists: [ProjectID: [SessionRow]]
    private var archived: [ProjectID: [SessionRow]]
    private var opened = 0

    init(
        projects: [Project], sessions: [ProjectID: [SessionRow]] = [:],
        archived: [ProjectID: [SessionRow]] = [:], hello: Hello = .shellTest()
    ) {
        self.projects = projects
        self.lists = sessions
        self.archived = archived
        fake.reply(RPC.Hello.self, with: hello)
        fake.on(RPC.ProjectsList.self) { _ in
            ProjectList(projects: self.lock.withLock { self.projects })
        }
        fake.on(RPC.SessionsList.self) { q in
            self.lock.withLock {
                SessionList(
                    sessions: (q.archived == true ? self.archived : self.lists)[q.project] ?? [])
            }
        }
        fake.on(RPC.SessionOpen.self) { request in
            switch request {
            case .new(let project, _, _):
                let n = self.lock.withLock {
                    self.opened += 1
                    return self.opened
                }
                return SessionOpened(
                    id: SessionID("new-\(n)"), project: project, model: "local/granite-4.2-3b")
            case .resume(let project, let id):
                return SessionOpened(id: id, project: project, model: "local/granite-4.2-3b")
            }
        }
        fake.on(RPC.SessionAttach.self) { p in
            SessionState(
                id: p.id, title: nil, cwd: "/home/demo/code", totalCells: 0, cells: [],
                status: Status(model: "local/granite-4.2-3b"))
        }
        for method in [
            RPC.SessionSeen.name, RPC.SessionDetach.name, RPC.SessionClose.name,
            RPC.UIVisible.name,
        ] {
            fake.on(method) { _ in [:] }
        }
        fake.on(RPC.SessionsRename.self) { p in
            self.lock.withLock {
                if let i = self.lists[p.project]?.firstIndex(where: { $0.id == p.id }) {
                    self.lists[p.project]![i].title = p.title
                }
            }
            return Empty()
        }
        fake.on(RPC.SessionsArchive.self) { p in
            self.lock.withLock {
                if p.archived, let row = self.lists[p.project]?.first(where: { $0.id == p.id }) {
                    self.lists[p.project]!.removeAll { $0.id == p.id }
                    self.archived[p.project, default: []].insert(row, at: 0)
                } else if !p.archived,
                    let row = self.archived[p.project]?.first(where: { $0.id == p.id })
                {
                    self.archived[p.project]!.removeAll { $0.id == p.id }
                    self.lists[p.project, default: []].insert(row, at: 0)
                }
            }
            return Empty()
        }
        fake.on(RPC.ProjectsUpdate.self) { u in
            try self.lock.withLock {
                guard let i = self.projects.firstIndex(where: { $0.id == u.id }) else {
                    throw RPCError(.unknownProject, "no such project")
                }
                if let pinned = u.pinned { self.projects[i].pinned = pinned }
                return self.projects[i]
            }
        }
        fake.on(RPC.ProjectsRemove.self) { r in
            self.lock.withLock { self.projects.removeAll { $0.id == r.id } }
            return Empty()
        }
        fake.on(RPC.ProjectsAdd.self) { p in
            let name = URL(fileURLWithPath: p.path).lastPathComponent
            let added = Project(
                id: ProjectID("added-\(name)"), path: p.path, name: name, lastOpened: shellNow)
            self.lock.withLock { self.projects.append(added) }
            return added
        }
    }

    /// Change a session as the host would before the next `sessions.list`.
    func set(_ project: ProjectID, _ rows: [SessionRow]) {
        lock.withLock { lists[project] = rows }
    }

    func methods() -> [String] { fake.calls.map(\.method) }
}

@MainActor
@Suite("Sidebar: projects, sessions, search and what the user does with them")
struct SidebarModelTests {
    let api: ProjectID = "api"
    let notes: ProjectID = "notes"

    private func sidebar(_ host: ScriptedHost, defaults: MemoryDefaults = MemoryDefaults())
        async throws -> SidebarModel
    {
        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        env.defaults = defaults
        let model = SidebarModel(client: host.fake, env: env)
        try await model.refresh()
        return model
    }

    /// The list as lines: "v api (3)", "  ◇ Title | line 2 | time".
    private func lines(_ content: SidebarContent) -> [String] {
        switch content {
        case .loading: return ["loading"]
        case .noProjects: return ["no projects"]
        case .noMatch(let q): return ["no match \(q)"]
        case .items(let items):
            return items.map { item in
                switch item {
                case .project(let p):
                    let mark = p.isOpen ? "v" : ">"
                    let badge = p.needYou > 0 ? " !\(p.needYou)" : " (\(p.sessions))"
                    return
                        "\(mark) \(p.name)\(p.isOpen ? "" : badge)\(p.isMissing ? " missing" : "")"
                case .session(let s):
                    let title = s.title.isEmpty ? "New session" : s.title
                    let flags = (s.isUnread ? " unread" : "") + (s.isDisabled ? " disabled" : "")
                    return "  \(s.state.rawValue) \(title) | \(s.line2) | \(s.time)\(flags)"
                case .showMore(_, let n): return "  Show \(n) more"
                case .noSessions: return "  No sessions yet"
                case .loading(_, let i): return "  skeleton \(i)"
                }
            }
        }
    }

    @Test("projects with their sessions, second lines and times; a project without any")
    func list() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api-server", pinned: true), project(notes, "notes")],
            sessions: [
                api: [
                    session(
                        "s1", "Fix flaky parser test", status: .needsApproval,
                        detail: "edit tests/parser.rs", ago: 10),
                    session(
                        "s2", "Add retry to the fetch client", status: .running,
                        detail: "Writing", model: "anthropic/claude-opus-5-5", ago: 120),
                    session(
                        "s3", "Upgrade dependencies", status: .finished,
                        detail: "6 files changed", ago: 18 * 60),
                    session("s4", "", turns: 0, ago: 2 * 86_400),
                ]
            ])
        let model = try await sidebar(host)
        #expect(
            lines(model.content(now: shellNow)) == [
                "v api-server",
                "  needs_approval Fix flaky parser test | Needs approval · edit tests/parser.rs | now",
                "  running Add retry to the fetch client | Writing | 2m",
                "  finished Upgrade dependencies | Finished · 6 files changed | 18m unread",
                "  idle New session | 0 turns | 2d",
                "v notes",
                "  No sessions yet",
            ])
        #expect(model.needYouCount == 1)
        #expect(model.workingCount == 2)
        // With the host down every row reads Disconnected.
        let down = model.content(now: shellNow, connected: false).sessions
        #expect(down.allSatisfy { $0.state == .disconnected && $0.line2 == "Disconnected" })
    }

    @Test("before listing: skeleton rows, then the projects; no projects says so")
    func loading() async throws {
        let empty = try await sidebar(ScriptedHost(projects: []))
        #expect(empty.content(now: shellNow) == .noProjects)
        let model = SidebarModel(
            client: ScriptedHost(projects: [project(api, "api")]).fake, env: .testing())
        #expect(model.content(now: shellNow) == .loading)
    }

    @Test("five sessions show at first, then Show n more adds ten")
    func showMore() async throws {
        let rows = (1...17).map { session(SessionID("s\($0)"), "Session \($0)", ago: $0 * 60) }
        let model = try await sidebar(
            ScriptedHost(projects: [project(api, "api")], sessions: [api: rows]))
        var shown = lines(model.content(now: shellNow))
        #expect(shown.count == 1 + 5 + 1)
        #expect(shown.last == "  Show 10 more")
        model.showMore(api)
        shown = lines(model.content(now: shellNow))
        #expect(shown.count == 1 + 15 + 1)
        #expect(shown.last == "  Show 2 more")
        model.showMore(api)
        #expect(lines(model.content(now: shellNow)).count == 1 + 17)
        // The selection is always shown.
        let fresh = try await sidebar(
            ScriptedHost(projects: [project(api, "api")], sessions: [api: rows]))
        let selected = fresh.content(now: shellNow, selection: "s9").sessions.map(\.id)
        #expect(selected.count == 9 && selected.last == "s9")
    }

    @Test("search filters rows by title; projects without a match are hidden, others open")
    func search() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api-server"), project(notes, "notes")],
            sessions: [
                api: [session("s1", "Fix flaky parser test"), session("s2", "Add retry")],
                notes: [session("n1", "Draft the changelog")],
            ])
        let model = try await sidebar(host)
        model.setOpen(api, false)
        model.search = "fpt"
        #expect(
            lines(model.content(now: shellNow)) == [
                "v api-server", "  idle Fix flaky parser test | 1 turn | 2m",
            ])
        // The matched letters, for the row to draw in `text_strong`: F, p and t.
        guard case .items(let items) = model.content(now: shellNow),
            case .session(let row)? = items.last
        else {
            Issue.record("no row")
            return
        }
        let title: [Character] = Array("Fix flaky parser test")
        #expect(row.matched.map { String(title[$0]) } == ["F", "p", "t"])
        model.search = "DRAFT"
        #expect(lines(model.content(now: shellNow)).first == "v notes")
        model.search = "xyz"
        #expect(model.content(now: shellNow) == .noMatch("xyz"))
        model.search = "  "
        #expect(lines(model.content(now: shellNow)).first == "> api-server (2)")
        #expect(SidebarModel.matches("ns", ""))
    }

    @Test("a closed project shows its count, or how many need the user; closing is kept")
    func collapsed() async throws {
        let defaults = MemoryDefaults()
        let host = ScriptedHost(
            projects: [project(api, "api")],
            sessions: [api: [session("s1", "One", status: .asked), session("s2", "Two")]])
        let model = try await sidebar(host, defaults: defaults)
        model.setOpen(api, false)
        #expect(lines(model.content(now: shellNow)) == ["> api !1"])
        let again = try await sidebar(host, defaults: defaults)
        #expect(again.collapsed == [api])
        again.setOpen(api, true)
        #expect(lines(again.content(now: shellNow)).count == 3)
    }

    @Test("rows keep their places when states change and move when the user writes")
    func order() {
        let old = [session("a", "A"), session("b", "B"), session("c", "C")]
        // The host lists by last write: b wrote last, but only c got a message.
        var c = session("c", "C", turns: 2)
        c.updated = shellNow
        let new = [session("b", "B", status: .running), c, session("a", "A"), session("d", "D")]
        #expect(SidebarModel.merged(old: old, new: new).map(\.id) == ["c", "d", "a", "b"])
        #expect(SidebarModel.merged(old: [], new: new).map(\.id) == ["b", "c", "a", "d"])
    }

    @Test("status and title events change the row; early statuses wait for it")
    func events() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api")], sessions: [api: [session("s1", "One")]])
        let model = try await sidebar(host)
        model.apply(.app(.status(id: "s1", status: .running, detail: "Thinking")))
        model.apply(.app(.titled(id: "s1", title: "Renamed")))
        let row = try #require(model.row("s1"))
        #expect(row.status == .running && row.detail == "Thinking" && row.title == "Renamed")
        // A session the host does not list yet: its status arrives first, then it opens.
        model.apply(.app(.status(id: "s9", status: .starting, detail: "Opening")))
        model.apply(.app(.sessionOpened(id: "s9", project: api, model: "local/granite-4.2-3b")))
        #expect(model.row("s9")?.status == .starting)
        #expect(model.project(of: "s9") == api)
        #expect(model.content(now: shellNow).sessions.map(\.id) == ["s9", "s1"])
        // Once listed, it is the host's row.
        host.set(api, [session("s9", "Saved now", ago: 0), session("s1", "One")])
        try await model.refreshSessions(api)
        #expect(model.unlisted[api] == nil)
        #expect(model.content(now: shellNow).sessions.map(\.title) == ["Saved now", "One"])
        model.apply(.app(.sessionClosed(id: "s9")))
        #expect(model.row("s9") != nil)
    }

    @Test("a new session shows a Starting row until it opens")
    func placeholder() async throws {
        let model = try await sidebar(
            ScriptedHost(projects: [project(api, "api")], sessions: [api: [session("s1", "One")]]))
        let p = model.addPlaceholder(project: api, model: "local/granite-4.2-3b", now: shellNow)
        let first = try #require(model.content(now: shellNow).sessions.first)
        #expect(first.isPlaceholder && first.state == .starting)
        #expect(first.line2 == "Starting" && first.time == "now")
        #expect(model.project(of: p.id) == api && model.isPlaceholder(p.id))
        model.removePlaceholder(p.id)
        #expect(model.content(now: shellNow).sessions.map(\.id) == ["s1"])
    }

    @Test("most recent first: one flat list; archived sessions on request")
    func groupingAndArchived() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api"), project(notes, "notes")],
            sessions: [
                api: [session("a1", "A1", ago: 300), session("a2", "A2", ago: 900)],
                notes: [session("n1", "N1", ago: 60)],
            ],
            archived: [api: [session("old", "Old", ago: 9000)]])
        let model = try await sidebar(host)
        model.setGrouping(.recent)
        #expect(
            model.content(now: shellNow).items.map(\.id) == [
                "session:n1", "session:a1", "session:a2",
            ])
        model.setGrouping(.byProject)
        try await model.setShowArchived(true)
        let ids = model.content(now: shellNow).sessions.map(\.id)
        #expect(ids == ["a1", "a2", "old", "n1"])
        #expect(model.content(now: shellNow).sessions.first { $0.id == "old" }?.isArchived == true)
        try await model.setShowArchived(false)
        #expect(!model.content(now: shellNow).sessions.contains { $0.id == "old" })
    }

    @Test("a missing folder marks its project and disables its sessions")
    func missingFolder() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api"), project(notes, "notes")],
            sessions: [api: [session("s1", "One")], notes: [session("n1", "N")]])
        var env = AppEnvironment.testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow)))
        env.defaults = MemoryDefaults()
        let model = SidebarModel(client: host.fake, env: env)
        model.folderExists = { !$0.hasSuffix("/notes") }
        try await model.refresh()
        let shown = lines(model.content(now: shellNow))
        #expect(shown.contains("v notes missing"))
        #expect(shown.contains { $0.hasPrefix("  idle N |") && $0.hasSuffix("disabled") })
        #expect(!shown.contains { $0.hasPrefix("  idle One") && $0.hasSuffix("disabled") })
    }

    @Test("rename, archive and pin go through the host")
    func hostActions() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api")],
            sessions: [api: [session("s1", "One"), session("s2", "Two")]])
        let model = try await sidebar(host)
        try await model.rename("s1", to: "Uno")
        #expect(model.row("s1")?.title == "Uno")
        try await model.archive("s2")
        #expect(model.row("s2") == nil)
        try await model.setPinned(api, true)
        #expect(model.projects.first?.pinned == true)
        let calls = host.fake.calls
        #expect(calls.contains { $0.method == "sessions.rename" && $0.params["title"] == "Uno" })
        #expect(
            calls.contains {
                $0.method == "sessions.archive" && $0.params["id"] == "s2"
                    && $0.params["archived"] == true
            })
        #expect(calls.contains { $0.method == "projects.update" && $0.params["pinned"] == true })
    }

    @Test("scratch folders' sessions are listed under one No project heading, last")
    func noProject() async throws {
        var scratch1 = project("scratch-1", "scratch-a1b2", opened: 9)
        scratch1.scratch = true
        var scratch2 = project("scratch-2", "scratch-c3d4")
        scratch2.scratch = true
        let host = ScriptedHost(
            projects: [scratch1, project(api, "api-server"), scratch2],
            sessions: [
                api: [session("s1", "Fix flaky parser test", ago: 10)],
                "scratch-1": [session("s2", "Plan the trip", ago: 20)],
                "scratch-2": [session("s3", "Summarise the paper", ago: 30)],
            ])
        let model = try await sidebar(host)
        let items = lines(model.content(now: shellNow))
        #expect(items.filter { !$0.hasPrefix("  ") } == ["v api-server", "v No project"])
        #expect(items.count == 5)
        #expect(items[3].contains("Plan the trip") && items[4].contains("Summarise the paper"))
        let rows = model.content(now: shellNow).sessions
        #expect(rows.map(\.projectName) == ["api-server", "No project", "No project"])
        #expect(rows.map(\.project) == [api, "scratch-1", "scratch-2"])
        // It folds and searches like a project.
        model.setOpen(SidebarModel.noProject, false)
        #expect(lines(model.content(now: shellNow)).last == "> No project (2)")
        model.search = "trip"
        #expect(
            lines(model.content(now: shellNow)).filter { !$0.hasPrefix("  ") } == ["v No project"])
    }

    @Test("a running session's row carries its live sub-agents; none once it stops")
    func agentsMarker() async throws {
        let host = ScriptedHost(
            projects: [project(api, "api")], sessions: [api: [session("s1", "One")]])
        let model = try await sidebar(host)
        model.apply(
            .app(.status(id: "s1", status: .running, detail: "3 sub-agents working", agents: 4)))
        var item = try #require(model.content(now: shellNow).sessions.first)
        #expect(item.agents == 4 && item.line2 == "3 sub-agents working")
        #expect(item.agentsValue == "4 sub-agents working")
        model.apply(.app(.status(id: "s1", status: .running, detail: "Waiting for the model")))
        item = try #require(model.content(now: shellNow).sessions.first)
        #expect(item.agents == 0 && item.agentsValue == nil)
        model.apply(.app(.status(id: "s1", status: .needsApproval, detail: "bash ls", agents: 2)))
        #expect(model.content(now: shellNow).sessions.first?.agents == 2)
        model.apply(.app(.status(id: "s1", status: .idle, agents: 2)))
        #expect(model.content(now: shellNow).sessions.first?.agents == 0)
        model.apply(.app(.status(id: "s1", status: .running, agents: 1)))
        model.apply(.app(.sessionClosed(id: "s1")))
        #expect(model.agents["s1"] == nil)
        #expect(RowText.agents(1) == "1 sub-agent working" && RowText.agents(0) == nil)
    }
}
