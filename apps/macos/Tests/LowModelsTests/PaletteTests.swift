import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The sessions of the palette mockup's sidebar, and two more in dotfiles: one that asked a
/// question and one that is the mockup's "com" result. The first is on screen, waiting for
/// an approval.
enum PaletteFixture {
    static let api = Project(
        id: "a1", path: "/Users/demo/code/api-server", name: "api-server", lastOpened: 3)
    static let notes = Project(
        id: "n1", path: "/Users/demo/code/notes-site", name: "notes-site", lastOpened: 2)
    static let dotfiles = Project(
        id: "d1", path: "/Users/demo/dotfiles", name: "dotfiles", lastOpened: 1)

    static let sessions: [PaletteSession] = [
        PaletteSession(
            id: "s1", title: "Fix flaky parser test", project: "a1", projectName: "api-server",
            status: .needsApproval, updated: 1000),
        PaletteSession(
            id: "s2", title: "Add retry to the fetch client", project: "a1",
            projectName: "api-server", status: .running, updated: 990),
        PaletteSession(
            id: "s3", title: "Upgrade dependencies", project: "a1", projectName: "api-server",
            status: .finished, updated: 900),
        PaletteSession(
            id: "s4", title: "Document the config options", project: "a1",
            projectName: "api-server", status: .running, updated: 950),
        PaletteSession(
            id: "s5", title: "Draft the 0.4 changelog", project: "n1", projectName: "notes-site",
            status: .failed, updated: 800),
        PaletteSession(
            id: "s6", title: "Check for dead links", project: "n1", projectName: "notes-site",
            updated: 700),
        PaletteSession(
            id: "s7", title: "Speed up zsh completion", project: "d1", projectName: "dotfiles",
            status: .finished, updated: 600),
        PaletteSession(
            id: "s8", title: "Tidy the git aliases", project: "d1", projectName: "dotfiles",
            status: .asked, updated: 500),
        PaletteSession(
            id: "s9", title: "Sync the vim config", project: "d1", projectName: "dotfiles",
            updated: 400),
        PaletteSession(
            id: "s10", title: "Move to a new terminal", project: "d1", projectName: "dotfiles",
            updated: 300),
    ]

    /// The slash commands `hello` lists in the fixture.
    @MainActor static func commands() async throws -> [CommandInfo] {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("hello"), on: host)
        return try await host.hello(client: ClientInfo(name: "test", version: "0")).commands
    }

    @MainActor static func catalog(current: SessionID? = "s1") async throws -> PaletteCatalog {
        PaletteCatalog(
            sessions: sessions, projects: [api, notes, dotfiles], current: current,
            recent: ["s1", "s4", "s7", "s2", "s5"], commands: try await commands())
    }
}

@MainActor
@Suite("The command palette's results")
struct PaletteResultsTests {
    private func outline(_ groups: [PaletteGroup]) -> [String: [String]] {
        Dictionary(uniqueKeysWithValues: groups.map { ($0.title, $0.items.map(\.title)) })
    }

    @Test("an empty query: Recent, then Suggested")
    func emptyQuery() async throws {
        let groups = PaletteModel.results(for: "", in: try await PaletteFixture.catalog())
        #expect(groups.map(\.title) == ["Recent", "Suggested"])
        // The five used before the one on screen: four by use, then the newest write.
        #expect(
            groups[0].items.map(\.title) == [
                "Document the config options", "Speed up zsh completion",
                "Add retry to the fetch client", "Draft the 0.4 changelog", "Upgrade dependencies",
            ])
        // The session that needs the user first (not the one on screen), then 6.6's list.
        #expect(
            groups[1].items.map(\.title) == [
                "Tidy the git aliases", "New session", "Rich or terminal view",
                "Open the Review tab", "Model manager", "Settings",
            ])
        #expect(groups[0].items.first?.subtitle == "api-server")
        #expect(groups[0].items.first?.status == .running)
        #expect(groups[1].items[1].shortcut == "session.new")
        #expect(groups.flatMap(\.items).allSatisfy { $0.matched.isEmpty })
    }

    @Test("an empty query with no session on screen leaves out what needs one")
    func emptyQueryWithoutSession() async throws {
        let groups = PaletteModel.results(
            for: "  ", in: try await PaletteFixture.catalog(current: nil))
        #expect(groups.map(\.title) == ["Recent", "Suggested"])
        #expect(groups[0].items.count == PaletteLimits.recent)
        #expect(groups[0].items.first?.title == "Fix flaky parser test")
        #expect(
            groups[1].items.map(\.title) == [
                "Fix flaky parser test", "New session", "Model manager", "Settings",
            ])
    }

    @Test("'com': sessions, actions, commands and settings, ranked, in 6.6's order")
    func com() async throws {
        let groups = PaletteModel.results(for: "com", in: try await PaletteFixture.catalog())
        #expect(groups.map(\.title) == ["Sessions", "Actions", "Commands", "Settings"])
        #expect(
            outline(groups) == [
                "Sessions": ["Speed up zsh completion"],
                "Actions": [
                    "Compact the conversation", "Go to the composer", "Toggle compact density",
                    "Copy the resume command", "Rich or terminal view",
                ],
                "Commands": ["/compact"],
                "Settings": [
                    "Compact automatically", "Compact at, local models", "Compact at, cloud models",
                ],
            ])
        let session = groups[0].items[0]
        #expect(session.matched == [13, 14, 15])
        #expect(session.subtitle == "dotfiles")
        #expect(session.status == .finished)
        let compact = groups[1].items[0]
        #expect(compact.matched == [0, 1, 2])
        #expect(compact.command == "/compact")
        #expect(compact.shortcut == nil)
        #expect(groups[1].items[2].matched == [7, 8, 9])
        #expect(groups[1].items[3].matched == [16, 17, 18])
        let command = groups[2].items[0]
        #expect(command.matched == [1, 2, 3])
        #expect(command.subtitle == "summarise the conversation to free context")
        #expect(groups[3].items[0].subtitle == "Settings · Context")
        // The settings group is cut to its limit: two more rows match.
        let all = PaletteCatalog(settings: PaletteSetting.all).settings
        #expect(Fuzzy.rank("com", all, by: \.label).count > PaletteLimits.settings)
    }

    @Test("'>th': actions only, ranked and cut to eight")
    func actionsOnly() async throws {
        let catalog = try await PaletteFixture.catalog()
        let groups = PaletteModel.results(for: ">th", in: catalog)
        #expect(groups.map(\.title) == ["Actions"])
        #expect(
            groups[0].items.map(\.title) == [
                "Switch theme", "Stop the turn", "Fork this session", "Go to the composer",
                "Rename the session", "Restart the engine", "Open the Review tab",
                "Copy the last reply",
            ])
        #expect(groups[0].items[0].matched == [7, 8])
        // More match than the limit shows.
        #expect(Fuzzy.rank("th", catalog.actions.filter(catalog.allows), by: \.title).count > 8)
        // A space after `>` changes nothing.
        #expect(PaletteModel.results(for: "> th", in: catalog) == groups)
    }

    @Test("'/co': commands only, the slash part of the name")
    func commandsOnly() async throws {
        let catalog = try await PaletteFixture.catalog()
        let groups = PaletteModel.results(for: "/co", in: catalog)
        #expect(groups.map(\.title) == ["Commands"])
        #expect(groups[0].items.map(\.title) == ["/context", "/compact"])
        #expect(groups[0].items.map(\.target) == [.command("/context"), .command("/compact")])
        #expect(groups[0].items[0].matched == [0, 1, 2])
        // A space after `/` changes nothing.
        #expect(PaletteModel.results(for: "/ co", in: catalog) == groups)
    }

    @Test("'/' alone lists five commands, and never the '# <note>' form")
    func slashAlone() async throws {
        let catalog = try await PaletteFixture.catalog()
        let groups = PaletteModel.results(for: "/", in: catalog)
        #expect(groups.map(\.title) == ["Commands"])
        #expect(groups[0].items.map(\.title) == ["/help", "/mode", "/plan", "/model", "/effort"])
        #expect(
            PaletteModel.results(for: "note", in: catalog).flatMap(\.items).allSatisfy {
                $0.target != .command("# <note>")
            })
    }

    @Test("limits: five sessions, eight actions, five commands, three projects and settings")
    func limits() async throws {
        let many = (1...12).map {
            PaletteSession(
                id: SessionID("m\($0)"), title: "Session \($0)", project: "p", projectName: "p")
        }
        let projects = (1...6).map {
            Project(id: ProjectID("p\($0)"), path: "/p/\($0)", name: "site \($0)", lastOpened: 0)
        }
        let catalog = PaletteCatalog(
            sessions: many, projects: projects, current: "m1",
            commands: (1...9).map { CommandInfo(name: "/s\($0)", about: "") })
        let groups = PaletteModel.results(for: "s", in: catalog)
        let counts = Dictionary(uniqueKeysWithValues: groups.map { ($0.title, $0.items.count) })
        #expect(counts["Sessions"] == PaletteLimits.sessions)
        #expect(counts["Actions"] == PaletteLimits.actions)
        #expect(counts["Commands"] == PaletteLimits.commands)
        #expect(counts["Projects"] == PaletteLimits.projects)
        #expect(counts["Settings"] == PaletteLimits.settings)
        #expect(groups.map(\.title) == ["Sessions", "Actions", "Commands", "Projects", "Settings"])
        #expect(
            groups.flatMap(\.items).map(\.id).count == Set(groups.flatMap(\.items).map(\.id)).count)
    }

    @Test("no result: one row saying so")
    func nothing() async throws {
        let catalog = try await PaletteFixture.catalog()
        #expect(PaletteModel.results(for: "xyzzy", in: catalog).isEmpty)
        #expect(PaletteModel.nothingMatches("xyzzy") == "Nothing matches 'xyzzy'")
        #expect(PaletteModel.nothingMatches(">qq") == "Nothing matches 'qq'")
        #expect(PaletteModel.nothingMatches("/qq") == "Nothing matches '/qq'")
    }

    @Test("actions that cannot run now are left out")
    func availability() async throws {
        var catalog = try await PaletteFixture.catalog()
        let titles = { (q: String) in
            PaletteModel.results(for: q, in: catalog).flatMap(\.items).map(\.title)
        }
        #expect(titles(">allow once") == ["Allow once"])
        #expect(titles(">stop the turn") == ["Stop the turn"])
        catalog.current = "s6"  // idle
        #expect(titles(">allow once").isEmpty)
        #expect(titles(">stop the turn").isEmpty)
        #expect(titles(">go to the composer") == ["Go to the composer"])
        catalog.current = nil
        #expect(titles(">go to the composer").isEmpty)
        #expect(titles(">next session that needs you") == ["Next session that needs you"])
        catalog.sessions = catalog.sessions.map {
            var s = $0
            s.status = .idle
            return s
        }
        #expect(titles(">next session that needs you").isEmpty)
        // A step without choices leaves its action out: no models were given.
        #expect(titles(">change model").isEmpty)
        catalog.options[.model] = [PaletteOption("local/granite-4.2-3b", "granite-4.2-3b")]
        catalog.current = "s6"
        #expect(titles(">change model") == ["Change model"])
    }

    @Test("every action has a distinct name and an icon of 3.9")
    func actionCatalog() {
        let ids = PaletteAction.all.map(\.id)
        #expect(Set(ids).count == ids.count)
        // 7.1 gives these no default chord, so they show none (`composer.files`:
        // plan-attachments 7.14).
        let unbound: Set<String> = ["session.fork", "queued.send_now", "composer.files"]
        #expect(
            PaletteAction.keyboardMap.allSatisfy { $0.hasShortcut || unbound.contains($0.id) })
        #expect(!PaletteAction.more.contains { $0.hasShortcut })
        #expect(PaletteAction.settingsSections.count == PaletteSetting.sections.count)
        #expect(PaletteSetting.all.first == PaletteSetting("General", "Default view"))
        #expect(PaletteSetting.all.last == PaletteSetting("Advanced", "Setup"))
    }
}

@MainActor
@Suite("The command palette's keys and steps")
struct PaletteModelTests {
    private func palette() async throws -> PaletteModel {
        let model = PaletteModel(client: FakeHost(), env: .testing())
        var catalog = try await PaletteFixture.catalog()
        catalog.options[.model] = [
            PaletteOption("local/granite-4.2-3b", "granite-4.2-3b", isCurrent: true),
            PaletteOption("anthropic/claude-sonnet-5", "claude-sonnet-5"),
        ]
        catalog.options[.theme] = ["low-dark", "low-light", "high-contrast", "mono"].map {
            PaletteOption($0, $0, isCurrent: $0 == "low-dark")
        }
        model.catalog = catalog
        return model
    }

    @Test("typing puts the first row under the arrow keys; Up and Down go round")
    func moving() async throws {
        let model = try await palette()
        model.query = "com"
        #expect(model.current?.title == "Speed up zsh completion")
        model.moveDown()
        #expect(model.current?.title == "Compact the conversation")
        model.moveUp()
        model.moveUp()
        #expect(model.current?.title == "Compact at, cloud models")
        model.moveDown()
        #expect(model.current?.title == "Speed up zsh completion")
        model.pageDown(4)
        #expect(model.current?.title == "Copy the resume command")
        model.pageDown(100)
        #expect(model.current?.title == "Compact at, cloud models")
        model.pageUp(100)
        #expect(model.current?.title == "Speed up zsh completion")
        model.query = "/co"
        #expect(model.current?.title == "/context")
        model.query = "xyzzy"
        #expect(model.current == nil)
        #expect(model.nothingMatches == "Nothing matches 'xyzzy'")
        model.moveDown()
        #expect(model.current == nil)
    }

    @Test("a new catalog starts on the first row; one the user moved to survives a refresh")
    func refreshKeepsMovedRow() async throws {
        let model = PaletteModel(client: FakeHost(), env: .testing())
        #expect(model.current?.title == "New session")
        model.catalog = try await PaletteFixture.catalog()
        #expect(model.current?.title == "Document the config options")
        model.apply(.app(.status(id: "s4", status: .finished)))
        #expect(model.current?.title == "Document the config options")
        model.moveDown()
        model.moveDown()
        #expect(model.current?.title == "Add retry to the fetch client")
        model.apply(.app(.status(id: "s7", status: .running)))
        #expect(model.current?.title == "Add retry to the fetch client")
        // The theme step starts on the theme in effect, and stays there when the host's
        // longer list arrives.
        model.catalog.options[.theme] = PaletteOption.themes(
            PaletteOption.builtinThemes, current: "low-light")
        model.query = "switch theme"
        model.choose()
        #expect(model.current?.title == "low-light")
        model.catalog.options[.theme] = PaletteOption.themes(
            PaletteOption.builtinThemes + ["sunset"], current: "low-light")
        #expect(model.current?.title == "low-light")
        #expect(model.items.count == 5)
    }

    @Test("Enter closes the palette, then hands over the row")
    func choosing() async throws {
        let model = try await palette()
        var events: [String] = []
        model.onClose = { events.append("close") }
        model.onChoose = { events.append("\($0)") }
        model.query = "speed"
        model.choose()
        #expect(events == ["close", "\(PaletteItem.Target.session("s7"))"])
    }

    @Test("an action with a step goes on to its choices; Backspace goes back")
    func steps() async throws {
        let model = try await palette()
        var chosen: [PaletteItem.Target] = []
        var closed = 0
        model.onChoose = { chosen.append($0) }
        model.onClose = { closed += 1 }
        model.query = "change mo"
        #expect(model.current?.title == "Change model")
        model.choose()
        #expect(closed == 0)
        #expect(model.step == .model)
        #expect(model.query.isEmpty)
        #expect(model.groups.map(\.title) == ["Model"])
        // It starts on the model in effect.
        #expect(model.current?.title == "granite-4.2-3b")
        #expect(model.current?.isCurrent == true)
        model.query = "son"
        #expect(model.items.map(\.title) == ["claude-sonnet-5"])
        #expect(!model.back(), "Backspace with text deletes a character")
        model.query = ""
        #expect(model.back())
        #expect(model.step == nil)
        #expect(model.query == "change mo")
        #expect(!model.back())
        model.choose()
        model.query = "sonnet"
        model.choose()
        #expect(closed == 1)
        #expect(chosen == [.option(.model, "anthropic/claude-sonnet-5")])
    }

    @Test("moving through themes previews each; closing puts the theme back")
    func themePreview() async throws {
        let model = try await palette()
        var previews: [String?] = []
        model.onPreview = { previews.append($0) }
        model.query = "switch theme"
        model.choose()
        #expect(model.step == .theme)
        model.moveDown()
        model.moveDown()
        #expect(previews == ["low-dark", "low-light", "high-contrast"])
        model.close()
        #expect(previews.last == .some(nil))
        // Choosing keeps the theme: no preview is undone.
        previews = []
        model.back()
        model.choose()
        model.moveDown()
        model.choose()
        #expect(previews == ["low-dark", "low-light"])
    }

    @Test("status and title events reach the open palette's rows")
    func events() async throws {
        let model = try await palette()
        model.query = "zsh"
        model.apply(.app(.status(id: "s7", status: .running)))
        model.apply(.app(.titled(id: "s7", title: "Speed up zsh startup")))
        #expect(model.current?.title == "Speed up zsh startup")
        #expect(model.current?.status == .running)
    }
}

@MainActor
@Suite("The session switcher")
struct SwitcherTests {
    private func sessions(_ ids: [String]) -> [PaletteSession] {
        ids.map { PaletteSession(id: SessionID($0), title: $0, project: "p", projectName: "p") }
    }

    @Test("orders by recent use: the one on screen first, then the most recent")
    func order() async throws {
        let catalog = try await PaletteFixture.catalog()
        let switcher = SwitcherModel(catalog)
        #expect(
            switcher.rows.map(\.id) == ["s1", "s4", "s7", "s2", "s5", "s3", "s6", "s8", "s9"])
        #expect(switcher.highlighted?.id == "s4")
        #expect(!switcher.isShown)
        // Using another session moves it to the front.
        let defaults = MemoryDefaults()
        for id in catalog.recent.reversed() { SessionHistory.use(id, in: defaults) }
        SessionHistory.use("s9", in: defaults)
        var later = catalog
        later.recent = SessionHistory.load(defaults)
        later.current = "s9"
        #expect(SwitcherModel(later).rows.map(\.id).prefix(4) == ["s9", "s1", "s4", "s7"])
    }

    @Test("Tab moves down, Shift+Tab up, round the ends; releasing opens the row")
    func keys() {
        let switcher = SwitcherModel(sessions: sessions(["a", "b", "c"]), current: "a")
        #expect(switcher.release(current: "a") == "b")
        switcher.next()
        #expect(switcher.release(current: "a") == "c")
        switcher.next()
        #expect(switcher.release(current: "a") == nil, "back on the session on screen")
        switcher.previous()
        #expect(switcher.highlighted?.id == "c")
        switcher.reveal()
        #expect(switcher.isShown)
        let backwards = SwitcherModel(
            sessions: sessions(["a", "b", "c"]), current: "a", backwards: true)
        #expect(backwards.highlighted?.id == "c")
    }

    @Test("nine at most; with nothing on screen it starts on the most recent")
    func edges() {
        let many = SwitcherModel(sessions: sessions((1...12).map { "s\($0)" }), current: "s5")
        #expect(many.rows.count == PaletteLimits.switcher)
        #expect(many.rows.first?.id == "s5")
        let none = SwitcherModel(sessions: sessions(["a", "b"]), current: nil)
        #expect(none.release(current: nil) == "a")
        let alone = SwitcherModel(sessions: sessions(["a"]), current: "a")
        #expect(alone.release(current: "a") == nil)
        let empty = SwitcherModel(sessions: [], current: nil)
        empty.next()
        #expect(empty.release(current: nil) == nil)
    }

    @Test("the history keeps fifty, the most recent first, and forgets on request")
    func history() {
        let defaults = MemoryDefaults()
        for i in 0..<60 { SessionHistory.use(SessionID("s\(i)"), in: defaults) }
        SessionHistory.use("s10", in: defaults)
        let ids = SessionHistory.load(defaults)
        #expect(ids.count == SessionHistory.kept)
        #expect(ids.prefix(2) == ["s10", "s59"])
        SessionHistory.forget("s59", in: defaults)
        #expect(SessionHistory.load(defaults).prefix(2) == ["s10", "s58"])
    }
}

@Suite("The palette's efforts")
struct PaletteEffortTests {
    @Test("Set effort offers Default and the levels the session's model takes")
    func efforts() {
        let titles = { (control: ReasoningControl?) in
            PaletteOption.efforts(for: control).map(\.title)
        }
        #expect(titles(nil).count == 7)
        #expect(
            titles(ReasoningControl(adjustable: true, levels: [.off, .medium, .xhigh]))
                == ["Default", "Off", "Medium", "Extra high"])
        #expect(titles(ReasoningControl(adjustable: false)) == ["Default"])
    }
}
