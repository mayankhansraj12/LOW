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
            app.openModels(on: .installed)
            try? await app.models.load()
        case "settings-providers":
            app.settings.open(.providers)
            await app.settings.load()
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

    static func expected(_ name: String) throws -> [ParityOutline.Line] {
        let text = try String(
            contentsOf: ui.appendingPathComponent("outline-\(name).txt"), encoding: .utf8)
        return try ParityOutline.parse(text)
    }

    @Test("each screen's outline is the fixture's Mac lines", arguments: ParityOutline.screens)
    func screen(_ name: String) async throws {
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
    /// REVIEW-MAC enables it with its redone Review tab and `ParityOutline.review`.
    @Test(
        "the Review tab of the workspace screen is outline-review.txt's tab panel",
        .disabled("REVIEW-MAC: the redone Review tab (plan-design-pass 1.17)"))
    func review() async throws {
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
        for name in ParityOutline.screens + ["plan", "review"] { _ = try Self.expected(name) }
    }
}
