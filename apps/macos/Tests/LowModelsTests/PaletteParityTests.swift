import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The palette on the palette mockup screen gives the groups and rows the egui app gives
/// (ui-spec 12.4): `tests/fixtures/ui/palette.json`, for the queries "", "com", ">th" and
/// "/co", on the screen's state replayed from `tests/fixtures/ui/screens/palette.jsonl`.
@MainActor
@Suite("Palette parity with the egui app")
struct PaletteParityTests {
    struct Expected: Decodable {
        struct Query: Decodable {
            var query: String
            var groups: [Group]
            var nothing: String?
        }
        struct Group: Decodable, Equatable {
            var group: String
            var rows: [Row]
        }
        struct Row: Decodable, Equatable, CustomStringConvertible {
            var title: String
            var subtitle: String?
            var description: String { subtitle.map { "\(title) — \($0)" } ?? title }
        }
        var queries: [Query]
    }

    static var ui: URL {
        Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui")
    }

    /// The app on the palette screen: the fixture's lists and its session on screen.
    static func app() async throws -> AppModel {
        let fixture = try Fixture(
            contentsOf: ui.appendingPathComponent("screens/palette.jsonl"))
        let host = FakeHost()
        FixturePlayer.install(fixture, on: host)
        let app = AppModel(client: host, env: .testing())
        await app.start()
        await host.settle()
        let opened = try #require(
            fixture.lines.first { $0.method == "session.attach" }?.message["params"]?["id"]?
                .stringValue)
        await app.select(SessionID(opened))
        await host.settle()
        return app
    }

    /// A row as the egui palette words it: a session's subtitle is its project and state.
    static func row(_ item: PaletteItem) -> Expected.Row {
        var subtitle = item.subtitle
        if case .session = item.target, let status = item.status, let project = subtitle {
            subtitle = "\(project) · \(Self.word(status))"
        }
        return Expected.Row(title: item.title, subtitle: subtitle)
    }

    static func word(_ status: SessionStatus) -> String {
        switch status {
        case .running, .starting: "working"
        case .needsApproval, .asked: "needs you"
        default: status.rawValue
        }
    }

    @Test("each query's groups and rows are the egui app's")
    func parity() async throws {
        let data = try Data(contentsOf: Self.ui.appendingPathComponent("palette.json"))
        let expected = try JSONDecoder().decode(Expected.self, from: data)
        let app = try await Self.app()
        let catalog = app.paletteCatalog()
        #expect(expected.queries.map(\.query) == ["", "com", ">th", "/co"])
        #expect(catalog.current != nil && catalog.sessions.count >= 5)
        for query in expected.queries {
            let groups = PaletteModel.results(for: query.query, in: catalog).map {
                Expected.Group(group: $0.title, rows: $0.items.map(Self.row))
            }
            #expect(
                groups.map(\.group) == query.groups.map(\.group), "query \"\(query.query)\"")
            if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
                print("query \"\(query.query)\":", groups.map { "\($0.group): \($0.rows)" })
            }
            for (have, want) in zip(groups, query.groups) {
                #expect(
                    have.rows.map(\.description) == want.rows.map(\.description),
                    "query \"\(query.query)\", \(want.group)")
            }
        }
    }
}
