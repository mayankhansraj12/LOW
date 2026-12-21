import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The panes in a real window (4.4, 4.5): the sidebar and the inspector take the widths the
/// window model gives them and keep what a drag makes them; a narrow window shows only what
/// the model says fits; the inspector stays through a switch to another session.
@MainActor
@Suite("Pane widths")
struct PaneWidthTests {
    private static let hello = Hello(
        version: "0.1.0", hasConfig: true, defaultModel: "local/granite-4.2-3b",
        totalRamMb: 16384,
        paths: HostPaths(
            config: "/home/demo/.config/low", data: "/home/demo/.local/share/low",
            state: "/home/demo/.local/state/low", cache: "/home/demo/.cache/low"),
        theme: .lowDark)

    /// An app on a FakeHost with one project of two sessions, each with a reply.
    private func app() async -> AppModel {
        let fake = FakeHost()
        fake.reply(RPC.Hello.self, with: Self.hello)
        let project = Project(id: "p", path: "/home/demo/code/api", name: "api", lastOpened: 0)
        fake.reply(RPC.ProjectsList.self, with: ProjectList(projects: [project]))
        fake.on(RPC.SessionsList.self) { _ in
            SessionList(
                sessions: ["a", "b"].map {
                    SessionRow(
                        id: SessionID($0), title: $0, model: "local/granite-4.2-3b", turns: 1,
                        updated: 0, status: .idle)
                })
        }
        fake.on(RPC.SessionOpen.self) { request in
            guard case .resume(let project, let id) = request else {
                return SessionOpened(id: "x", project: "p", model: "local/granite-4.2-3b")
            }
            return SessionOpened(id: id, project: project, model: "local/granite-4.2-3b")
        }
        fake.on(RPC.SessionAttach.self) { p in
            SessionState(
                id: p.id, cwd: "/home/demo/code/api", totalCells: 2,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "Hi", item: 1),
                    Cell(index: 1, version: 1, kind: .assistant, text: "Hello"),
                ],
                status: Status(model: "local/granite-4.2-3b"))
        }
        for method in [RPC.SessionSeen.name, RPC.SessionDetach.name, RPC.UIVisible.name] {
            fake.on(method) { _ in [:] }
        }
        var env = AppEnvironment.testing()
        env.defaults = MemoryDefaults()
        let app = AppModel(client: fake, env: env)
        await app.start()
        return app
    }

    private func window(_ app: AppModel, width: CGFloat) -> NSWindow {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: 800),
            styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: RootView(model: app))
        return window
    }

    private func spin(_ window: NSWindow, until done: () -> Bool = { false }) {
        for _ in 0..<60 where !done() {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            window.contentView?.layoutSubtreeIfNeeded()
        }
    }

    /// The split view controllers in the window.
    private func controllers(_ window: NSWindow) -> [NSSplitViewController] {
        func find(_ view: NSView) -> [NSSplitViewController] {
            var out: [NSSplitViewController] = []
            if let split = view as? NSSplitView,
                let controller = split.delegate as? NSSplitViewController
            {
                out.append(controller)
            }
            for sub in view.subviews { out += find(sub) }
            return out
        }
        return window.contentView.map(find) ?? []
    }

    /// The split view items in the window.
    private func items(_ window: NSWindow) -> [NSSplitViewItem] {
        controllers(window).flatMap(\.splitViewItems)
    }

    private func inspectorItem(_ window: NSWindow) -> NSSplitViewItem? {
        items(window).first { $0.behavior == .inspector }
    }

    @Test("the inspector ranges 300 to 640, keeps a dragged width and stays through a switch")
    func inspector() async throws {
        let app = await app()
        app.window.setSidebar(true)
        await app.select("a")
        app.window.setInspector(true)
        let window = window(app, width: 1400)
        defer { window.close() }
        app.windowResized(to: 1400)
        spin(window) { inspectorItem(window).map { !$0.isCollapsed } ?? false }
        let item = try #require(inspectorItem(window))
        #expect(!item.isCollapsed)
        #expect(abs(item.minimumThickness - Tokens.Layout.inspectorMin) < 0.5)
        #expect(abs(item.maximumThickness - Tokens.Layout.inspectorMax) < 0.5)
        let sidebar = try #require(items(window).first { $0.behavior == .sidebar })
        #expect(abs(sidebar.minimumThickness - CGFloat(PaneRule.sidebarMin)) < 0.5)
        #expect(abs(sidebar.maximumThickness - CGFloat(PaneRule.sidebarMax)) < 0.5)

        // A drag of its divider 200 to the left widens it, and the window keeps the width.
        let before = app.window.inspectorWidth
        let controller = try #require(
            controllers(window).first { $0.splitViewItems.contains(item) })
        let split = controller.splitView
        let index = try #require(controller.splitViewItems.firstIndex(of: item)) - 1
        let left = item.viewController.view.convert(item.viewController.view.bounds, to: split)
        split.setPosition(left.minX - 200, ofDividerAt: index)
        spin(window) { app.window.inspectorWidth > before + 100 }
        #expect(
            app.window.inspectorWidth > before + 100, "\(before) → \(app.window.inspectorWidth)")

        // Another session: the inspector is still there, open.
        await app.select("b")
        spin(window)
        let after = try #require(inspectorItem(window))
        #expect(!after.isCollapsed)
    }

    @Test("a narrow window shows only the sidebar when the model says the inspector waits")
    func narrow() async throws {
        let app = await app()
        await app.select("a")
        app.window.setSidebar(true)
        app.window.setInspector(true)
        // The window opens at 800 and measures itself: only the sidebar fits.
        let window = window(app, width: 800)
        defer { window.close() }
        spin(window) { app.window.width < 900 }
        spin(window)
        #expect(app.window.sidebarOpen && !app.window.inspectorOpen)
        #expect(inspectorItem(window).map(\.isCollapsed) ?? true)
    }
}
