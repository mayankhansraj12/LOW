import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// With `LOW_MODELS_OUT` set to a folder, writes each view of the model manager, a running
/// and a stopped model card with the plan's parts, and the sidebar foot there as PNG, drawn
/// by AppKit, for review against `docs/design/mockups/models.html`. Without it, nothing runs.
@MainActor
@Suite("The model manager, snapshots for review")
struct ModelsSnapshotTests {
    @Test("snapshots for review")
    func snapshots() async throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_MODELS_OUT"], !out.isEmpty
        else { return }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        func write(_ view: some View, _ name: String, width: CGFloat = 928) throws {
            try png(view, width: width)?.write(to: folder.appendingPathComponent("\(name).png"))
        }
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("jobs_pull"), on: host)
        let env = AppEnvironment.testing()
        env.info.update(
            try await host.hello(client: ClientInfo(name: "LOW.app", version: "0.1.0")))
        let models = ModelsModel(client: host, env: env)
        host.start { events in
            for event in events { models.apply(event) }
        }
        try await models.load()
        for tab in ModelsModel.Tab.allCases {
            models.tab = tab
            try write(page(models), "before-\(tab)")
        }

        // A download under way: the fixture's first progress events.
        for event in try Fixture.named("jobs_pull").events().prefix(3) {
            models.jobs.apply(event)
        }
        for tab in [ModelsModel.Tab.library, .discover] {
            models.tab = tab
            try write(page(models), "during-\(tab)")
        }
        try write(foot(models.jobs), "foot-during", width: Tokens.Layout.sidebarDefault)

        // Downloaded: installed, and its server runs.
        await models.download("granite-4.2-3b")
        await host.settle()
        await models.jobs.settle()
        for tab in ModelsModel.Tab.allCases {
            models.tab = tab
            try write(page(models), "after-\(tab)")
        }
        try write(foot(models.jobs), "foot-after", width: Tokens.Layout.sidebarDefault)

        // The cards of the mockup's frame A, with the plan's parts the overview does not
        // carry yet (ui-spec 11.4, D8).
        let running = ModelsModel.Card(
            id: "bonsai-2.5-27b", model: "local/bonsai-2.5-27b", state: .running,
            isDefault: true, fit: .fits, file: "Ternary-Bonsai-2.5-27B-Q2_0.gguf", path: nil,
            facts: "7.7 GB on disk · port 51234 · 64K context", server: nil, actions: [.details],
            memory: ModelsModel.MemoryParts(
                weightsMib: 5530, kvCacheMib: 2150, computeMib: 410, budgetMib: 10_854))
        let stopped = ModelsModel.Card(
            id: "granite-4.2-3b", model: "local/granite-4.2-3b", state: .stopped,
            isDefault: false, fit: .fits, file: "granite-4.2-3b-Q4_K_M.gguf", path: nil,
            facts: "1.9 GB on disk · 64K context", server: nil, actions: [.makeDefault],
            memory: ModelsModel.MemoryParts(
                weightsMib: 1843, kvCacheMib: 1024, computeMib: 307, budgetMib: 10_854))
        try write(
            VStack(spacing: Tokens.Space.sp16) {
                ModelCard(card: running, isBusy: false) { _ in }
                ModelCard(card: stopped, isBusy: false) { _ in }
            }
            .padding(Tokens.Space.sp24),
            "cards")
    }

    /// The page as the mockup's 928-wide frames show it: the head, then the column.
    private func page(_ models: ModelsModel) -> some View {
        VStack(spacing: 0) {
            ModelsHead(model: models, sidebar: .constant(true))
            ModelsColumn(model: models, onStartSession: { _ in }).padding(Tokens.Space.sp24)
        }
    }

    private func foot(_ jobs: JobsModel) -> some View {
        SidebarFooter(model: jobs).background(Look().color(.sidebar))
    }

    /// The view at `width` and its own height.
    private func png(_ view: some View, width: CGFloat) -> Data? {
        let host = NSHostingView(
            rootView: view.frame(width: width).background(Look().color(.background)).look(Look()))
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
