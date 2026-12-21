import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The Usage page's parity outline (ui-spec 6.13, 12.4): on 7 days by model, drawn from the
/// `by_model` data of `usage-summary.json`, with the sidebar of the model manager's mockup
/// (`screens/models.jsonl`), the Mac lines are `tests/fixtures/ui/outline-usage.txt`'s.
@MainActor
@Suite("The Usage page's outline")
struct UsageOutlineTests {
    static var ui: URL { OutlineTests.ui }

    /// The outline file's Mac lines.
    static func expected() throws -> [String] {
        let text = try String(
            contentsOf: ui.appendingPathComponent("outline-usage.txt"), encoding: .utf8)
        var out: [String] = []
        for raw in text.split(separator: "\n") {
            let trimmed = raw.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty || trimmed.hasPrefix("#") || raw.hasPrefix("[egui] ") { continue }
            out.append(raw.hasPrefix("[mac] ") ? String(raw.dropFirst(6)) : String(raw))
        }
        return out
    }

    /// The app on the model manager's sidebar, then on the Usage page.
    static func app() async throws -> AppModel {
        let fixture = try Fixture(contentsOf: ui.appendingPathComponent("screens/models.jsonl"))
        let host = FakeHost()
        FixturePlayer.install(fixture, on: host)
        let url = ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: url))
        let summary = try #require(all["by_model"]).decode(UsageSummary.self)
        host.reply(RPC.UsageSummary.self, with: summary)
        var env = AppEnvironment.testing()
        env.defaults = MemoryDefaults()
        let app = AppModel(client: host, env: env)
        await app.start()
        await host.settle()
        try? await app.models.load()
        app.openUsage("week")
        await app.usage.settled()
        await host.settle()
        return app
    }

    static func lines(_ app: AppModel) -> [ParityOutline.Line] {
        ParityOutline.sidebar(app, keymap: Keymap())
            + UsageOutline.lines(app.usage, sidebar: app.window.sidebarOpen)
    }

    @Test("the page's outline is the fixture's Mac lines")
    func outline() async throws {
        // Under construction (`outline-paused.txt`): compared only with LOW_OUTLINE_ALL=1.
        guard !OutlineTests.paused("usage") else { return }
        let app = try await Self.app()
        #expect(app.route == .usage)
        let have = Self.lines(app)
        if ProcessInfo.processInfo.environment["LOW_OUTLINE"] == "print" {
            print("== usage\n" + have.map(\.description).joined(separator: "\n"))
        }
        #expect(have.map(\.description) == (try Self.expected()))
        #expect(have.allSatisfy { ParityOutline.roles.contains($0.role) && !$0.name.isEmpty })
    }

    @Test("stacked, the chart has a legend; on Year, the calendar; the drill-down, a waterfall")
    func moreLines() async throws {
        let app = try await Self.app()
        let url = Self.ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: url))
        let host = try #require(app.client as? FakeHost)
        host.reply(
            RPC.UsageSummary.self,
            with: try #require(all["by_model_stacked"]).decode(UsageSummary.self))
        app.usage.setStack(.model)
        await app.usage.settled()
        var lines = UsageOutline.lines(app.usage, sidebar: nil).map(\.description)
        // On Cost one model has a cost: no legend, and the foot says what it left out
        // (bug 15).
        #expect(!lines.contains("list Legend"))
        #expect(app.usage.legendFoot?.hasPrefix("3 models have no cost here") == true)
        app.usage.setMetric(.tokens)
        lines = UsageOutline.lines(app.usage, sidebar: nil).map(\.description)
        let legend = try #require(lines.firstIndex(of: "list Legend"))
        #expect(lines[legend + 1] == "  toggle claude-opus-5-5")
        #expect(lines[legend - 1].hasPrefix("image Tokens per day"))
        app.usage.setRange(.year)
        await app.usage.settled()
        lines = UsageOutline.lines(app.usage, sidebar: nil).map(\.description)
        #expect(lines.contains("image When you work"))
        host.reply(RPC.UsageRecords.self, with: try #require(all["records"]).decode(UsagePage.self))
        app.usage.openSession("20261129-0915-k3f9aq")
        await app.usage.settled()
        lines = UsageOutline.lines(app.usage, sidebar: nil).map(\.description)
        let copy = try #require(lines.firstIndex(of: "button Copy resume command"))
        #expect(lines[copy + 1] == "image Requests of this session")
    }

    @Test("a session clicked in the sidebar while Usage is up goes back to the chat")
    func backToChat() async throws {
        let app = try await Self.app()
        #expect(app.route == .usage)
        let id = try #require(app.sidebar.content(now: 1_795_900_000).sessions.first?.id)
        await app.select(id)
        #expect(app.route == .workspace && app.selection == id)
    }

    @Test("the drill-down, the empty page and the import banner have their own lines")
    func states() async throws {
        let host = FakeHost()
        host.reply(
            RPC.UsageSummary.self,
            with: UsageSummary(
                from: "2026-11-23", to: "2026-11-29", prices: PricesInfo(version: "x")))
        let model = UsageModel(client: host, env: .testing())
        model.open(nil, current: nil)
        await model.settled()
        #expect(
            UsageOutline.lines(model, sidebar: nil).map(\.description).suffix(2) == [
                "  radio All", "text No usage yet",
            ])

        let url = Self.ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: url))
        let page = try #require(all["records"]).decode(UsagePage.self)
        host.reply(RPC.UsageRecords.self, with: page)
        model.open("session", current: "20261129-0915-k3f9aq")
        await model.settled()
        let drill = UsageOutline.lines(model, sidebar: nil).map(\.description)
        #expect(drill.contains("button ‹ Usage"))
        #expect(drill.contains("heading Why does the parser reject 007?"))
        // The requests are a list named as egui names it (`session::REQUESTS`).
        #expect(drill.contains("list Requests"))
        #expect(drill.contains("image Requests of this session"))
        #expect(drill.contains("  row Turn 4 · claude-opus-5-5"))
        #expect(drill.contains("  row Sub-agent · claude-opus-5-5"))
        #expect(drill.last == "  button Show earlier")
    }

    /// With `LOW_USAGE_OUT` set to a folder, writes the page on by-model data and a
    /// session's drill-down there as PNG, for review against `mockups/usage.html`.
    @Test("snapshots for review")
    func snapshots() async throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_USAGE_OUT"], !out.isEmpty
        else { return }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let app = try await Self.app()
        let model = app.usage
        func write(_ name: String) throws {
            let view = VStack(spacing: 0) {
                UsageHead(model: model, sidebar: .constant(true))
                if model.session == nil {
                    UsagePage(model: model).padding(Tokens.Space.sp24)
                } else {
                    UsageDrillDown(model: model).padding(Tokens.Space.sp24)
                }
            }
            try Self.png(view, width: 928)?.write(to: folder.appendingPathComponent("\(name).png"))
        }
        try write("by-model")
        model.metric = .tokens
        try write("tokens")
        model.metric = .cache
        try write("cache")
        let url = Self.ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: url))
        let host = try #require(app.client as? FakeHost)
        host.reply(
            RPC.UsageSummary.self,
            with: try #require(all["by_model_stacked"]).decode(UsageSummary.self))
        model.metric = .cost
        model.setStack(.model)
        model.setRange(.year)
        await model.settled()
        try write("stacked-year")
        host.reply(RPC.UsageRecords.self, with: try #require(all["records"]).decode(UsagePage.self))
        model.openSession("20261129-0915-k3f9aq")
        await model.settled()
        try write("drill-down")
    }

    static func png(_ view: some View, width: CGFloat) -> Data? {
        let host = NSHostingView(
            rootView: view.frame(width: width).background(Look().color(.background))
                .look(Look(reduceMotion: true)))
        let size = host.fittingSize
        let window = TestWindow(
            contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless],
            backing: .buffered, defer: false)
        window.contentView = host
        host.frame = NSRect(origin: .zero, size: size)
        host.layoutSubtreeIfNeeded()
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
        host.cacheDisplay(in: host.bounds, to: rep)
        return rep.representation(using: .png, properties: [:])
    }
}
