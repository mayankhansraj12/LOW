import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// 2026-11-27 12:00 UTC.
private let now = 1_795_780_800

private let hello = Hello(
    version: "0.1.0", hasConfig: true, defaultModel: "local/granite-4.2-3b", totalRamMb: 16384,
    paths: HostPaths(
        config: "/home/demo/.config/low", data: "/home/demo/.local/share/low",
        state: "/home/demo/.local/state/low", cache: "/home/demo/.cache/low"),
    theme: .lowDark)

/// A FakeHost that lists these projects and sessions and answers opening and attaching.
private func host(_ projects: [Project], _ sessions: [ProjectID: [SessionRow]]) -> FakeHost {
    let fake = FakeHost()
    fake.reply(RPC.Hello.self, with: hello)
    fake.reply(RPC.ProjectsList.self, with: ProjectList(projects: projects))
    fake.on(RPC.SessionsList.self) { q in SessionList(sessions: sessions[q.project] ?? []) }
    fake.on(RPC.SessionOpen.self) { request in
        switch request {
        case .new(let project, _, _):
            SessionOpened(id: "new-1", project: project, model: "local/granite-4.2-3b")
        case .resume(let project, let id):
            SessionOpened(id: id, project: project, model: "local/granite-4.2-3b")
        }
    }
    fake.on(RPC.SessionAttach.self) { p in
        SessionState(
            id: p.id, title: nil, cwd: "/home/demo/code", totalCells: 0, cells: [],
            status: Status(model: "local/granite-4.2-3b"))
    }
    for method in [RPC.SessionSeen.name, RPC.SessionDetach.name, RPC.UIVisible.name] {
        fake.on(method) { _ in [:] }
    }
    return fake
}

private func project(_ id: ProjectID, _ name: String) -> Project {
    Project(id: id, path: "/home/demo/code/\(name)", name: name, lastOpened: now)
}

private func row(
    _ id: SessionID, _ title: String, _ status: SessionStatus, detail: String? = nil,
    ago: Int = 120
) -> SessionRow {
    var row = SessionRow(
        id: id, title: title, model: "local/granite-4.2-3b", turns: 3, updated: now - ago,
        status: status)
    row.detail = detail
    return row
}

@MainActor
private func app(_ client: any LowClient, now date: Date) async -> AppModel {
    var env = AppEnvironment.testing(now: date)
    env.defaults = MemoryDefaults()
    let app = AppModel(client: client, env: env)
    await app.start()
    return app
}

/// The sidebar's top, list role and foot, around the rows between.
private func sidebar(
    _ rows: [String], newSession: String = "button | New session", light: String = "status | LOW"
) -> [String] {
    [
        light, newSession, "text field | Search sessions",
        "button with menu | Filter sessions | Grouped by project", "list | Sessions",
    ]
        + rows + [localModel, "button | Local models", "button | Usage", "button | Settings"]
}

/// The foot's local model row, for the hello's local default model: stopped, as nothing
/// started it (the foot asks for no overview).
private let localModel =
    "button | Local model granite-4.2-3b | Stopped, starts when a session needs it"

private let noSession = ["toggle button | Sidebar | pressed", "text | LOW"]

/// The brand row while two sessions wait for the user (the light's words, 6.1.1).
private let needYou = "status | LOW | 2 sessions need you"

@MainActor
@Suite("Shell: the workspace's outline, states, menus and the palette's routes")
struct ShellViewTests {
    private let keymap = Keymap()

    @Test("no projects: the sidebar says so, the chat area asks for a folder")
    func noProjects() async throws {
        let app = await app(host([], [:]), now: Date(timeIntervalSince1970: TimeInterval(now)))
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap)
                == sidebar(["text | No projects yet", "button | Add a project"]) + noSession + [
                    "group | Open a project folder | LOW works inside a folder: it reads, edits "
                        + "and runs code there. You can also drop a folder on this window.",
                    "button | Add a project…",
                ])
    }

    @Test("one idle session: its row; chosen, the header and the session screen")
    func oneIdleSession() async throws {
        let api: ProjectID = "api"
        let fake = host(
            [project(api, "api-server")],
            [
                api: [row("s1", "Fix flaky parser test", .idle, ago: 3600)]
            ])
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        let projectRow = "row | api-server, project | expanded"
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap)
                == sidebar([projectRow, "row | Fix flaky parser test | Idle, api-server, 1h"])
                + noSession + ["group | Start a session in api-server", "button | New session"])
        await app.select("s1")
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap)
                == sidebar([
                    projectRow, "row | Fix flaky parser test | Idle, api-server, 1h | selected",
                ]) + [
                    "toggle button | Sidebar | pressed", "button with menu | api-server",
                    "heading | Fix flaky parser test", "radio group | View | Rich",
                    "radio | Rich | checked", "radio | Terminal", "toggle button | Inspector",
                    "button with menu | More actions", "session screen",
                ])
    }

    @Test("sessions in every state the host sends, and then with the engine down")
    func everyState() async throws {
        let api: ProjectID = "api"
        let notes: ProjectID = "notes"
        let fake = host(
            [project(api, "api-server"), project(notes, "notes-site")],
            [
                api: [
                    row(
                        "s1", "Fix flaky parser test", .needsApproval,
                        detail: "edit tests/parser.rs"),
                    row("s2", "Pick a runner", .asked, ago: 300),
                    row("s3", "Add retry", .running, detail: "Running cargo test", ago: 600),
                    row("s4", "Load the big model", .starting, ago: 1200),
                ],
                notes: [
                    row(
                        "n1", "Upgrade dependencies", .finished, detail: "6 files changed",
                        ago: 7200),
                    row("n2", "Draft the changelog", .failed, detail: "model ran out of memory"),
                    row("n3", "Tidy the readme", .idle, ago: 86400 * 3),
                ],
            ])
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        let pick = ["group | Start a session in api-server"]
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap)
                == sidebar(
                    [
                        "row | api-server, project | 2 need you | expanded",
                        "row | Fix flaky parser test | Needs approval, edit tests/parser.rs, "
                            + "api-server, 2m",
                        "row | Pick a runner | Asked a question, api-server, 5m",
                        "row | Add retry | Working, Running cargo test, api-server, 10m",
                        "row | Load the big model | Starting, api-server, 20m",
                        "row | notes-site, project | expanded",
                        "row | Upgrade dependencies | Finished, 6 files changed, notes-site, 2h",
                        "row | Draft the changelog | Failed, model ran out of memory, notes-site, 2m",
                        "row | Tidy the readme | Idle, notes-site, 3d",
                    ], light: needYou) + noSession + pick + ["button | New session"])
        // The engine down: the error banner, every row Disconnected, nothing to start.
        app.apply([.disconnected(reason: "gone", stderrTail: [])])
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap)
                == ["alert | LOW's engine stopped. Restarting (attempt 1 of 3)."]
                + sidebar(
                    [
                        "row | api-server, project | expanded",
                        "row | Fix flaky parser test | Disconnected, api-server, 2m",
                        "row | Pick a runner | Disconnected, api-server, 5m",
                        "row | Add retry | Disconnected, api-server, 10m",
                        "row | Load the big model | Disconnected, api-server, 20m",
                        "row | notes-site, project | expanded",
                        "row | Upgrade dependencies | Disconnected, notes-site, 2h",
                        "row | Draft the changelog | Disconnected, notes-site, 2m",
                        "row | Tidy the readme | Disconnected, notes-site, 3d",
                    ], newSession: "button | New session | disabled", light: needYou)
                + noSession + pick + ["button | New session | disabled"])
    }

    @Test("search filters the rows; no match says so")
    func search() async throws {
        let api: ProjectID = "api"
        let fake = host(
            [project(api, "api-server")],
            [
                api: [row("s1", "Fix flaky parser test", .idle), row("s2", "Add retry", .idle)]
            ])
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        app.sidebar.search = "fpt"
        let lines = WorkspaceOutline.lines(app, keymap: keymap)
        #expect(lines.contains { $0.hasPrefix("row | Fix flaky parser test") })
        #expect(!lines.contains { $0.hasPrefix("row | Add retry") })
        app.sidebar.search = "xyz"
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap).contains("text | No sessions match 'xyz'"))
    }

    @Test("the nine states: glyph, colour and word of 5.9")
    func nineStates() {
        let table: [(RowState, Glyph?, ColorRole, String)] = [
            (.idle, nil, .textMuted, "Idle"),
            (.starting, .halfRing, .accent, "Starting"),
            (.running, .ringDot, .accent, "Working"),
            (.needsApproval, .diamondFilled, .warning, "Needs approval"),
            (.asked, .diamondDot, .warning, "Asked a question"),
            (.failed, .cross, .error, "Failed"),
            (.finished, .dot, .accent, "Finished"),
            (.queued, .clock, .textMuted, "Queued"),
            (.disconnected, .dash, .textDisabled, "Disconnected"),
        ]
        #expect(table.count == RowState.allCases.count)
        for (state, glyph, role, word) in table {
            let kind = StatusKind(state)
            #expect(kind.glyph == glyph, "\(state)")
            if glyph != nil { #expect(kind.role == role, "\(state)") }
            #expect(kind.word == word && state.word == word, "\(state)")
        }
    }

    @Test("the menu bar holds every global key of 7.1, with the chord it is bound to")
    func menuBar() {
        let items = AppMenu.items
        for action in AppMenu.globalActions {
            #expect(items.contains { $0.action == action }, "\(action.rawValue)")
        }
        #expect(AppMenu.globalActions.count == 23)
        // session.goto_n is Session 1 to Session 9.
        for n in 1...9 {
            // A missing item fails the comparison below.
            let item = AppMenu.item(.session(n))
            #expect(item?.shortcut(keymap) == KeyChord(.character(Character("\(n)")), .command))
        }
        // Items carry the user's binding, not the default.
        let rebound = Keymap([KeyBinding(action: "view.sidebar", chord: "ctrl+shift+s")])
        #expect(
            AppMenu.item(.sidebar)?.shortcut(rebound)
                == KeyChord(.character("s"), [.control, .shift]))
        // No two items answer to the same chord.
        let chords = items.compactMap { $0.shortcut(keymap) }
        #expect(Set(chords).count == chords.count)
    }

    @Test("the sidebar and inspector keys toggle, through the menu's commands")
    func paneKeys() async throws {
        let api: ProjectID = "api"
        let fake = host([project(api, "api-server")], [api: [row("s1", "One", .idle)]])
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        app.windowResized(to: 1280)
        await app.select("s1")
        #expect(app.window.sidebarOpen && !app.window.inspectorOpen)
        AppMenu.perform(.sidebar, on: app)
        #expect(!app.window.sidebarOpen && AppMenu.isOn(.sidebar, app) == false)
        AppMenu.perform(.sidebar, on: app)
        AppMenu.perform(.inspector, on: app)
        #expect(app.window.inspectorOpen && AppMenu.isOn(.inspector, app))
        AppMenu.perform(.inspector, on: app)
        #expect(!app.window.inspectorOpen)
    }

    @Test("the model manager: ⇧⌘M from the menu, the inspector's link on Running, Esc back")
    func modelManager() async throws {
        let api: ProjectID = "api"
        let fake = host([project(api, "api-server")], [api: [row("s1", "One", .idle)]])
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        await app.select("s1")
        #expect(
            AppMenu.item(.models)?.shortcut(keymap)
                == KeyChord(.character("m"), [.shift, .command]))
        AppMenu.perform(.models, on: app)
        #expect(app.route == .models)
        let lines = WorkspaceOutline.lines(app, keymap: keymap)
        #expect(lines.contains("heading | Local models"))
        #expect(lines.contains("button | Local models | selected"))
        app.back()
        #expect(app.route == .workspace)
        let session = try #require(app.sessions.model(for: "s1"))
        session.inspector.onOpenModels?()
        #expect(app.route == .models && app.models.tab == .library)
    }

    @Test("Session › Model…, Effort…, Compact… and Rewind Last Turn… reach the session")
    func sessionMenu() async throws {
        let fake = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: fake)
        let app = await app(fake, now: Date(timeIntervalSince1970: 1_795_852_800))
        await app.select("20261127-0915-k3f9aq")
        let session = try #require(app.sessions.model(for: "20261127-0915-k3f9aq"))
        for command in [AppCommand.chooseModel, .chooseEffort, .compact, .rewindLastTurn] {
            #expect(AppMenu.isEnabled(command, app))
            AppMenu.perform(command, on: app)
        }
        // Each runs in a task of its own; the rewind asks for its preview in another.
        for _ in 0..<50 where session.inspector.rewind == nil {
            try await Task.sleep(for: .milliseconds(2))
        }
        await session.settle()
        #expect(session.composer.modelPickerRequest == 1)
        #expect(session.composer.effortPickerRequest == 1)
        #expect(session.inspector.contextPrompt == .compact)
        #expect(session.inspector.rewind?.message == "What does this project do?")
    }

    @Test("the window's inspector tab and the inspector's own follow each other on screen")
    func inspectorTabsFollow() async throws {
        let fake = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: fake)
        let app = await app(fake, now: Date(timeIntervalSince1970: 1_795_852_800))
        let id: SessionID = "20261127-0915-k3f9aq"
        await app.select(id)
        let session = try #require(app.sessions.model(for: id))
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
            styleMask: [.titled, .resizable], backing: .buffered, defer: true)
        window.contentView = NSHostingView(rootView: RootView(model: app))
        func spin(until done: () -> Bool) {
            for _ in 0..<100 where !done() {
                RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            }
        }
        app.toggleChanges()
        spin { session.inspector.tab == .changes }
        app.setInspectorTab(.plan)
        spin { session.inspector.tab == .plan }
        #expect(session.inspector.tab == .plan)
        session.inspector.show(.context)
        spin { app.window.tab(for: id) == .context }
        #expect(app.window.tab(for: id) == .context)
        // ⇧⌘D from another tab shows Changes rather than closing the inspector.
        app.toggleChanges()
        spin { session.inspector.tab == .changes }
        #expect(app.window.inspectorOpen && session.inspector.tab == .changes)
        window.contentView = nil
    }

    @Test("Session › Effort… is off for a model without a reasoning control")
    func effortMenu() async throws {
        let api: ProjectID = "api"
        let fake = host([project(api, "api-server")], [api: [row("s1", "One", .idle)]])
        fake.on(RPC.SessionAttach.self) { p in
            SessionState(
                id: p.id, cwd: "/home/demo/code", totalCells: 0, cells: [],
                status: Status(
                    model: "local/granite-4.2-3b",
                    reasoningControl: ReasoningControl(adjustable: false)))
        }
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        await app.select("s1")
        #expect(AppMenu.isEnabled(.chooseModel, app))
        #expect(!AppMenu.isEnabled(.chooseEffort, app))
    }

    @Test("the palette's choices go to the shell's actions; the rest are listed")
    func paletteRoutes() {
        #expect(PaletteRoute.of(.action("view.sidebar")) == .command(.sidebar))
        #expect(PaletteRoute.of(.action("inspector.changes")) == .command(.changes))
        #expect(PaletteRoute.of(.action("app.models")) == .command(.models))
        #expect(PaletteRoute.of(.action("app.quit")) == .command(.quit))
        #expect(PaletteRoute.of(.action("session.compact")) == .slash("/compact"))
        #expect(PaletteRoute.of(.action("reasoning.toggle")) == .session(.toggleReasoning))
        #expect(PaletteRoute.of(.action("tool.toggle_last")) == .session(.toggleLastTool))
        #expect(PaletteRoute.of(.action("transcript.latest")) == .session(.latest))
        #expect(PaletteRoute.of(.action("reply.copy")) == .session(.copyReply))
        #expect(PaletteRoute.of(.action("approval.allow_once")) == .session(.allowOnce))
        #expect(PaletteRoute.of(.action("approval.allow_always")) == .session(.allowAlways))
        #expect(PaletteRoute.of(.action("approval.deny")) == .session(.deny))
        #expect(PaletteRoute.of(.project("api")) == .newSession("api"))
        #expect(PaletteRoute.of(.option(.project, "api")) == .newSession("api"))
        #expect(PaletteRoute.of(.option(.textSize, "110")) == .textSize(1.1))
        #expect(
            PaletteRoute.of(.option(.model, "anthropic/claude-opus-5-5"))
                == .model(ModelRef(provider: "anthropic", model: "claude-opus-5-5")))
        #expect(PaletteRoute.of(.action("settings.context")) == .settings(.context, row: nil))
        #expect(
            PaletteRoute.of(.setting(PaletteSetting("Appearance", "Text size")))
                == .settings(.appearance, row: "app.text_scale"))
        // What the host or another package does, the shell leaves alone.
        #expect(PaletteRoute.of(.session("s1")) == .none)
        // An action with a step never arrives: its choice does.
        // Fork is Session › Fork (F5-08). The composer's two are the session's (F5-05,
        // F5-07); until it routes them they are listed and do nothing.
        #expect(PaletteRoute.of(.action("session.fork")) == .command(.fork))
        let pending: Set<String> = ["composer.attach", "composer.files", "queued.send_now"]
        let unserved = PaletteAction.all.filter { $0.step == nil }.map(\.id).filter {
            PaletteRoute.of(.action($0)) == .none && !pending.contains($0)
        }
        #expect(unserved.isEmpty)
        #expect(PaletteRoute.of(.action("transcript.prev_user")) == .session(.previousUserMessage))
        // Every single setting opens Settings on its section.
        for setting in PaletteSetting.all {
            guard case .settings = PaletteRoute.of(.setting(setting)) else {
                Issue.record("\(setting.id)")
                continue
            }
        }
    }

    @Test("the shell renders and lays out at 1280, 1000, 700 and 600")
    func renders() async throws {
        let fake = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: fake)
        let app = await app(fake, now: Date(timeIntervalSince1970: 1_795_852_800))
        let empty = ImageRenderer(content: RootView(model: app).frame(width: 1000, height: 700))
        #expect(empty.nsImage != nil)
        await app.select("20261127-0915-k3f9aq")
        for width in [1280.0, 1000, 700, 600] {
            let window = TestWindow(
                contentRect: NSRect(x: 0, y: 0, width: width, height: 760),
                styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered,
                defer: true)
            let view = NSHostingView(rootView: RootView(model: app))
            window.contentView = view
            view.layoutSubtreeIfNeeded()
            #expect(view.frame.width >= min(width, PaneRule.windowMinWidth))
            app.windowResized(to: width)
        }
        let picture = ImageRenderer(content: RootView(model: app).frame(width: 1280, height: 800))
        #expect(picture.nsImage != nil)
    }

    @Test("the band's controls sit at the chat column's trailing edge, inspector open or not")
    func controlsAreAtTheChatColumnsTrailingEdge() async throws {
        for inspector in [false, true] {
            let app = await PaneWindow.app()
            app.window.setSidebar(true)
            app.window.setInspector(inspector)
            let window = ToolbarWindow.make(RootView(model: app), width: 1280)
            defer { window.close() }
            let root = try #require(window.contentView)
            PaneWindow.spin(window, for: 1.5) {
                ToolbarWindow.items(window).count >= 2
                    && (!inspector || PaneGrips.widths(in: root).inspector != nil)
            }
            PaneWindow.spin(window, for: 0.3)
            let items = ToolbarWindow.items(window)
            let lead = try #require(items.first)
            let trail = try #require(items.last)
            // The chat column ends at the inspector's divider, or at the window's edge.
            let edge =
                PaneGrips.dividers(in: root).first { $0.side == .inspector }.map {
                    $0.view.convert($0.frame, to: nil).minX
                } ?? root.bounds.width
            #expect(inspector == (edge < root.bounds.width - 1))
            #expect(trail.maxX <= edge, "inspector \(inspector): \(trail) past \(edge)")
            #expect(trail.maxX >= edge - 20, "inspector \(inspector): \(trail) short of \(edge)")
            // Not right after the crumb.
            #expect(trail.minX > lead.maxX + 40, "inspector \(inspector): \(lead) \(trail)")
        }
    }

    @Test("one sidebar toggle, the band's, on every route; pages draw no head of their own")
    func oneSidebarToggleOnEveryRoute() async throws {
        let app = await PaneWindow.app()
        app.window.setSidebar(true)
        let count = SidebarToggleCount()
        let window = ToolbarWindow.make(
            RootView(model: app).environment(\.sidebarToggles, count), width: 1280)
        defer { window.close() }
        func check(_ route: String) {
            PaneWindow.spin(window, for: 0.5)
            #expect(count.onScreen == 1, "\(route): \(count.onScreen) toggles")
            let toggles = WorkspaceOutline.lines(app, keymap: keymap).filter {
                $0.hasPrefix("toggle button | \(A11y.sidebar)")
            }
            #expect(toggles.count == 1, "\(route): \(toggles)")
        }
        check("a session")
        app.openUsage()
        check("Usage")
        app.openModels()
        check("Models")
        app.back()
        await app.select(nil)
        check("no session")
        // The sidebar closed: the toggle stays, unpressed.
        app.window.setSidebar(false)
        check("sidebar closed")
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap).contains("toggle button | \(A11y.sidebar)"))
    }

    @Test("the inspector toggle in review mode leaves review mode and keeps the window's choice")
    func inspectorToggleLeavesReviewMode() async throws {
        let app = await PaneWindow.app()
        app.windowResized(to: 1400)
        app.window.setInspector(true)
        let session = try #require(app.sessions.model(for: "a"))
        session.inspector.setReviewMode(true)
        #expect(!HeaderControls.inspectorShown(app) && !AppMenu.isOn(.inspector, app))
        AppMenu.perform(.inspector, on: app)
        #expect(!session.inspector.reviewMode)
        #expect(app.window.inspectorOpen && HeaderControls.inspectorShown(app))
        // Out of review mode it closes and opens the inspector as before.
        AppMenu.perform(.inspector, on: app)
        #expect(!app.window.inspectorOpen)
    }

    @Test("the Review chip says the number of files and keeps the counts for its tooltip")
    func reviewChip() {
        let totals = ChangesChip.Totals(files: 4, added: 50, removed: 8)
        #expect(ChangesChip.label(totals) == "Review 4")
        #expect(ChangesChip.counts(totals) == "4 files, 50 added, 8 removed")
        #expect(ChangesChip.descriptor(totals).description.hasPrefix("button | Review"))
        #expect(
            ChangesChip.counts(.init(files: 1, added: 2, removed: 0))
                == "1 file, 2 added, 0 removed")
    }
    @Test("Fork: in a session row's menu and the Session menu, it asks the host and shows the copy")
    func fork() async throws {
        let api: ProjectID = "api"
        let fake = host(
            [project(api, "api-server")], [api: [row("s1", "Fix flaky parser test", .idle)]])
        fake.on(RPC.SessionsFork.self) { p in
            row(SessionID("\(p.id.rawValue)-fork"), "Fix flaky parser test", .idle)
        }
        let app = await app(fake, now: Date(timeIntervalSince1970: TimeInterval(now)))
        let item = try #require(app.sidebar.content(now: now).sessions.first)
        let titles = SessionRowView.menu(for: item, model: app).compactMap { entry -> String? in
            if case .item(let i) = entry { return i.title }
            return nil
        }
        #expect(titles == ["Open", "Rename", "Fork", "Copy resume command", "Archive"])
        #expect(AppMenu.item(.fork)?.title == "Fork")
        #expect(!AppMenu.isEnabled(.fork, app))
        await app.select("s1")
        #expect(AppMenu.isEnabled(.fork, app))
        AppMenu.perform(.fork, on: app)
        for _ in 0..<200 where app.selection != "s1-fork" {
            try await Task.sleep(for: .milliseconds(5))
        }
        #expect(fake.params(of: "sessions.fork").first?["id"] == "s1")
        #expect(app.selection == "s1-fork")
    }

    @Test("the last five sessions' screens stay in the tree; low-memory mode keeps one")
    func keptScreens() async throws {
        let api: ProjectID = "api"
        let rows = (1...6).map { row(SessionID("s\($0)"), "Session \($0)", .idle) }
        let app = await app(host([project(api, "api-server")], [api: rows]), now: Date())
        for n in 1...6 { await app.select(SessionID("s\(n)")) }
        #expect(KeptScreens.kept(app.sessions, shown: "s6") == ["s2", "s3", "s4", "s5", "s6"])
        // Going back to a kept one keeps the five.
        await app.select("s2")
        #expect(KeptScreens.kept(app.sessions, shown: "s2") == ["s3", "s4", "s5", "s6", "s2"])
        // Only the shown one is read by assistive technology: the outline has one screen.
        #expect(
            WorkspaceOutline.lines(app, keymap: keymap).filter { $0 == "session screen" }.count == 1
        )
        app.sessions.keep = 1
        await app.select("s1")
        #expect(KeptScreens.kept(app.sessions, shown: "s1") == ["s1"])
        let view = KeptScreens(sessions: app.sessions, shown: "s1").frame(width: 800, height: 600)
        let renderer = ImageRenderer(content: view.look(Look()))
        #expect(renderer.cgImage != nil)
    }
}

/// A window as the app's scene makes it: the unified toolbar without the title, the
/// SwiftUI toolbar bridged into it, full-size content.
@MainActor
enum ToolbarWindow {
    static func make(_ view: some View, width: CGFloat, height: CGFloat = 800) -> NSWindow {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(rootView: view)
        host.sceneBridgingOptions = [.toolbars]
        window.toolbar = NSToolbar(identifier: "shell-tests")
        window.toolbarStyle = .unified
        window.titleVisibility = .hidden
        window.contentView = host
        window.setContentSize(NSSize(width: width, height: height))
        window.orderFront(nil)
        return window
    }

    /// The frames of the toolbar's items on screen with content (not a spacer), left to
    /// right, in window points.
    static func items(_ window: NSWindow) -> [CGRect] {
        (window.toolbar?.items ?? []).compactMap { item -> CGRect? in
            guard let view = item.view, view.window === window else { return nil }
            let frame = view.convert(view.bounds, to: nil)
            return frame.height >= 20 && frame.width >= 20 ? frame : nil
        }
        .sorted { $0.minX < $1.minX }
    }

}
