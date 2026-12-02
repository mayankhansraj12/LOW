import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@testable import LowUI

/// The parity outlines (ui-spec 12.4): each of the six mockup screens, replayed from
/// `tests/fixtures/ui/screens/<screen>.jsonl` and set up as the user would (the inspector
/// on Changes, the terminal view, the palette, the model manager's Installed view), gives
/// the Mac lines of `tests/fixtures/ui/outline-<screen>.txt`. With `LOW_OUTLINE=print`
/// each screen's Mac outline is printed as well.
@MainActor
@Suite("Parity outlines of the mockup screens")
struct OutlineTests {
    static var ui: URL {
        Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui")
    }

    /// The app after the screen's replay, on the screen.
    static func screen(_ name: String) async throws -> AppModel {
        let fixture = try Fixture(
            contentsOf: ui.appendingPathComponent("screens/\(name).jsonl"))
        let host = FakeHost()
        FixturePlayer.install(fixture, on: host)
        var env = AppEnvironment.testing()
        env.defaults = MemoryDefaults()
        let app = AppModel(client: host, env: env)
        await app.start()
        await host.settle()
        let attached = fixture.lines.first { $0.method == "session.attach" }?
            .message["params"]?["id"]?.stringValue
        if let attached {
            await app.select(SessionID(attached))
            await host.settle()
            app.window.setInspector(true)
            // As the inspector's view does when it comes on screen.
            let inspector = app.sessions.model(for: SessionID(attached))?.inspector
            inspector?.show(.changes)
            inspector?.appeared()
        }
        switch name {
        case "terminal":
            if let attached { app.setView(.terminal, for: SessionID(attached)) }
        case "palette":
            app.openPalette { _ in }
        case "models":
            app.openModels(on: .library)
            try? await app.models.load()
        case "settings-providers":
            app.settings.open(.providers)
            await app.settings.load()
        case "attach":
            // The inspector is closed; the tray holds what `attach.stage` and `attach.plan`
            // answer: a pasted image, ready, and a PDF that waits for a choice.
            app.window.setInspector(false)
            host.replyStage(from: fixture)
            if let attached, let session = app.sessions.model(for: SessionID(attached)) {
                session.composer.addFiles(Self.attachTray)
                await session.composer.settle()
            }
        default:
            break
        }
        await host.settle()
        // The first file's diff (`session.diff`) comes after the inspector appeared.
        if let attached, let inspector = app.sessions.model(for: SessionID(attached))?.inspector {
            for _ in 0..<200 {
                if case .loaded = inspector.diff { break }
                try await Task.sleep(for: .milliseconds(5))
            }
        }
        return app
    }

    /// The attach screen's tray, as `screens/attach.jsonl` stages it.
    static let attachTray = [
        FileSource(
            path: "/Users/demo/Library/Caches/low/paste/paste-20261127-0931.png",
            name: "Pasted image", temp: true),
        FileSource(path: "/Users/demo/Documents/manual.pdf"),
    ]

    /// The outlines under construction (`outline-paused.txt`, plan-finish FS-8): their
    /// files hold the target the apps do not draw yet, compared only with
    /// `LOW_OUTLINE_ALL=1`.
    static func paused(_ name: String) -> Bool {
        if ProcessInfo.processInfo.environment["LOW_OUTLINE_ALL"] == "1" { return false }
        let url = ui.appendingPathComponent("outline-paused.txt")
        let text = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        return text.split(separator: "\n")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .contains { !$0.isEmpty && !$0.hasPrefix("#") && $0 == name }
    }

    static func expected(_ name: String) throws -> [ParityOutline.Line] {
        let text = try String(
            contentsOf: ui.appendingPathComponent("outline-\(name).txt"), encoding: .utf8)
        return try ParityOutline.parse(text)
    }

    @Test("each screen's outline is the fixture's Mac lines", arguments: ParityOutline.screens)
    func screen(_ name: String) async throws {
        guard !Self.paused(name) else { return }
        let app = try await Self.screen(name)
        let have = ParityOutline.lines(name, model: app, now: Date(timeIntervalSince1970: 0))
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== \(name)\n" + have.map(\.description).joined(separator: "\n"))
        }
        #expect(!have.isEmpty)
        #expect(have.allSatisfy { ParityOutline.roles.contains($0.role) && !$0.name.isEmpty })
        let want = try Self.expected(name)
        // A fixture the parity work has not filled in yet holds no lines.
        guard !want.isEmpty else { return }
        // The Review tab's contents are outline-review.txt's (`review()`).
        let compared = ParityOutline.withoutSubtree(have, head: ParityOutline.reviewPanel)
        #expect(compared.map(\.description) == ParityOutline.forMac(want))
    }

    /// The workspace screen's Review tab panel is `outline-review.txt` (wave D1).
    @Test("the Review tab of the workspace screen is outline-review.txt's tab panel")
    func review() async throws {
        guard !Self.paused("review") else { return }
        let app = try await Self.screen("workspace")
        let have = ParityOutline.lines("workspace", model: app, now: Date(timeIntervalSince1970: 0))
        let panel = ParityOutline.subtree(have, head: ParityOutline.reviewPanel)
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== review\n" + panel.map(\.description).joined(separator: "\n"))
        }
        let want = try Self.expected("review")
        #expect(!want.isEmpty)
        #expect(panel.map(\.description) == ParityOutline.forMac(want))
    }

    @Test("an outline's subtree is left out or taken alone")
    func subtrees() throws {
        let lines = try ParityOutline.parse(
            "list A\n  tab-panel Review\n    button X\n      text Y\n  button Z\nbutton W\n")
        #expect(
            ParityOutline.withoutSubtree(lines, head: ParityOutline.reviewPanel).map(\.description)
                == ["list A", "  tab-panel Review", "  button Z", "button W"])
        #expect(
            ParityOutline.subtree(lines, head: ParityOutline.reviewPanel).map(\.description)
                == ["tab-panel Review", "  button X", "    text Y"])
    }

    @Test("the Plan tab of the workspace screen is outline-plan.txt's tab panel")
    func plan() async throws {
        guard !Self.paused("plan") else { return }
        let app = try await Self.screen("workspace")
        let id = try #require(app.selection)
        let inspector = try #require(app.sessions.model(for: id)?.inspector)
        inspector.show(.plan)
        let have = ParityOutline.lines("workspace", model: app, now: Date(timeIntervalSince1970: 0))
        // The tab panel and what nests in it.
        guard let at = have.firstIndex(where: { $0.role == "tab-panel" }) else {
            Issue.record("no tab panel")
            return
        }
        let panel = [have[at]] + have[(at + 1)...].prefix { $0.depth > have[at].depth }
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== plan\n" + panel.map(\.description).joined(separator: "\n"))
        }
        let want = try Self.expected("plan")
        #expect(!want.isEmpty)
        #expect(panel.map(\.description) == ParityOutline.forMac(want))
    }

    /// The agents screen as `Screen::Agents` sets it up: the inspector on Agents, the
    /// second sub-agent of turn 6 selected and open, its steps read (`session.agent`).
    static func agentsScreen() async throws -> (AppModel, AgentsModel) {
        let app = try await Self.screen("agents")
        let id = try #require(app.selection)
        let agents = try #require(app.sessions.model(for: id)?.agents)
        app.openInspector(on: .agents, for: id)
        agents.select(AgentTreeRows.agentKey("toolu_02"))
        agents.setOpen(AgentTreeRows.agentKey("toolu_02"), true)
        await agents.settle()
        return (app, agents)
    }

    @Test("the Agents tab of the agents screen is outline-agents.txt's tab panel")
    func agents() async throws {
        guard !Self.paused("agents") else { return }
        let (app, agents) = try await Self.agentsScreen()
        #expect(agents.entry("toolu_02")?.steps.count == 3)
        let have = ParityOutline.lines("agents", model: app, now: Date(timeIntervalSince1970: 0))
        let panel = ParityOutline.subtree(have, head: "tab-panel Agents")
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== agents\n" + panel.map(\.description).joined(separator: "\n"))
        }
        let want = try Self.expected("agents")
        #expect(!want.isEmpty)
        #expect(panel.map(\.description) == ParityOutline.forMac(want))
    }

    /// The second request of `outline-agents-card.txt`, as the host sends
    /// `low_view::fixtures::agents_second_request`.
    static let secondRequest = """
        {"type":"approval","id":8,"call":"toolu_03","agent":"Read the parser docs",
         "kind":"execute","title":"bash git log --oneline -- src/lexer.rs",
         "label":"Read the lexer's history","preview_kind":"command",
         "preview":[{"k":"ctx","t":"git log --oneline -- src/lexer.rs"}],
         "risk":[],"suggested_rule":"bash(git log*)"}
        """

    @Test("the agents screen's card with a request behind it is outline-agents-card.txt's")
    func agentsCard() async throws {
        guard !Self.paused("agents-card") else { return }
        let (app, _) = try await Self.agentsScreen()
        let id = try #require(app.selection)
        let approvals = try #require(app.sessions.model(for: id)?.approvals)
        let second = try JSONDecoder().decode(PendingView.self, from: Data(Self.secondRequest.utf8))
        approvals.apply(SessionUpdate(id: id, seq: 0, pending: approvals.pending + [second]))
        #expect(approvals.moreWaiting == 1)
        let want = try Self.expected("agents-card")
        let mac = ParityOutline.forMac(want)
        let have = ParityOutline.lines("agents", model: app, now: Date(timeIntervalSince1970: 0))
        let card = ParityOutline.subtree(have, head: try #require(mac.first))
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== agents-card\n" + card.map(\.description).joined(separator: "\n"))
        }
        #expect(card.map(\.description) == mac)
    }

    @Test("the outline files read, with their platform prefixes")
    func format() throws {
        let lines = try ParityOutline.parse(
            "# The sidebar\nbutton New session\nlist Sessions\n  row api-server, project\n"
                + "[mac]   row Fix flaky parser test\n[egui] splitter Resize sidebar\n")
        #expect(lines.count == 5)
        #expect(lines[2].depth == 1)
        #expect(
            ParityOutline.forMac(lines) == [
                "button New session", "list Sessions", "  row api-server, project",
                "  row Fix flaky parser test",
            ])
        for bad in ["Button New session", "button", " button New"] {
            #expect(throws: (any Error).self) { try ParityOutline.parse(bad) }
        }
        for name in ParityOutline.screens + ["plan", "review", "agents", "agents-card"] {
            _ = try Self.expected(name)
        }
    }

    @Test("the paused outlines are outline files, each named once")
    func pausedNames() throws {
        let text = try String(
            contentsOf: Self.ui.appendingPathComponent("outline-paused.txt"), encoding: .utf8)
        let names = text.split(separator: "\n").map(String.init)
            .filter { !$0.isEmpty && !$0.hasPrefix("#") }
        #expect(Set(names).count == names.count)
        for name in names { _ = try Self.expected(name) }
    }
}
