import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The pane grips (4.4, 8.3): AppKit's splitters, named here, with their pane's width as the
/// value VoiceOver reads ("260 points"); the split items' ranges and opening widths in a
/// real window; a double click that gives a pane its default width back; and the window
/// saving the width it draws.
@MainActor
@Suite("Pane grips")
struct PaneGripsTests {
    @Test("the sidebar's grip is named and says the sidebar's width")
    func sidebarGrip() throws {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 800, height: 400), styleMask: [.titled],
            backing: .buffered, defer: true)
        let split = NSSplitView(frame: NSRect(x: 0, y: 0, width: 800, height: 400))
        split.isVertical = true
        split.addArrangedSubview(NSView(frame: NSRect(x: 0, y: 0, width: 260, height: 400)))
        split.addArrangedSubview(NSView(frame: NSRect(x: 0, y: 0, width: 539, height: 400)))
        window.contentView = split
        split.adjustSubviews()
        split.setPosition(260, ofDividerAt: 0)
        PaneGrips.name(in: split)
        let grip = try #require(
            (split.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }
                .first { $0.accessibilityRole() == .splitter })
        #expect(grip.accessibilityLabel() == A11y.resizeSidebar)
        #expect(grip.accessibilityValueDescription() == "260 points")
        #expect(PaneGrips.value(width: 359.6) == "360 points")
    }

    @Test("the inspector's item ranges 300 to 640 and opens at 360")
    func inspectorItemIs300To640OpeningAt360() async throws {
        let app = await PaneWindow.app()
        let window = try await PaneWindow.open(app)
        defer { window.close() }
        let item = try #require(PaneWindow.item(window, .inspector))
        #expect(abs(item.minimumThickness - 300) < 0.5)
        #expect(abs(item.maximumThickness - 640) < 0.5)
        #expect(abs(item.viewController.view.frame.width - 360) < 1)
    }

    @Test("the sidebar's item ranges 216 to 420 and opens at 264")
    func sidebarItemIs216To420OpeningAt264() async throws {
        let app = await PaneWindow.app()
        let window = try await PaneWindow.open(app)
        defer { window.close() }
        let item = try #require(PaneWindow.item(window, .sidebar))
        #expect(abs(item.minimumThickness - 216) < 0.5)
        #expect(abs(item.maximumThickness - 420) < 0.5)
        let drawn = try #require(PaneWindow.drawn(window, .sidebar))
        #expect(abs(drawn - 264) < 1, PaneWindow.widths(window, item))
    }

    @Test("a double click on a divider gives its pane the default width back")
    func doubleClickRestoresTheDefault() async throws {
        let app = await PaneWindow.app()
        let window = try await PaneWindow.open(app)
        defer { window.close() }
        let root = try #require(window.contentView)
        let clicks = try #require(
            PaneGrips.splitViews(in: root).first.map {
                PaneGrips.DoubleClick(on: $0, look: { nil })
            })
        for (side, moved) in [(PaneGrips.Side.inspector, 560.0), (.sidebar, 380)] {
            let divider = try #require(PaneGrips.dividers(in: root).first { $0.side == side })
            PaneGrips.place(divider, width: moved)
            PaneWindow.spin(window)
            #expect(abs(divider.pane.frame.width - moved) < 1, "\(side) moved")
            // A single press is a drag, not a reset.
            let point = divider.view.convert(
                CGPoint(x: divider.frame.midX, y: divider.frame.midY), to: nil)
            #expect(!clicks.mouseDown(in: window, at: point, count: 1))
            PaneWindow.spin(window)
            #expect(abs(divider.pane.frame.width - moved) < 1, "\(side) after a press")
            // A double click 3 pt off the divider glides it back on `smooth`.
            #expect(clicks.mouseDown(in: window, at: point + CGPoint(x: 3, y: 0), count: 2))
            PaneWindow.spin(window, for: 0.6) {
                abs(divider.pane.frame.width - side.defaultWidth) < 0.5
            }
            #expect(abs(divider.pane.frame.width - side.defaultWidth) < 0.5, "\(side) reset")
        }
        // Far from any divider a double click is the content's.
        #expect(!clicks.mouseDown(in: window, at: CGPoint(x: 700, y: 400), count: 2))
        // View › Reset Pane Widths does the same for every pane at once.
        let inspector = try #require(PaneGrips.dividers(in: root).first { $0.side == .inspector })
        PaneGrips.place(inspector, width: 500)
        PaneWindow.spin(window)
        PaneGrips.resetAll(in: root, animated: false)
        PaneWindow.spin(window)
        #expect(abs(inspector.pane.frame.width - 360) < 0.5)
    }

    @Test("a drag that ends within 8 of the default width snaps to it")
    func dragSnapsToTheDefault() async throws {
        let app = await PaneWindow.app()
        let window = try await PaneWindow.open(app)
        defer { window.close() }
        let root = try #require(window.contentView)
        let divider = try #require(PaneGrips.dividers(in: root).first { $0.side == .inspector })
        PaneGrips.place(divider, width: 366)
        PaneWindow.spin(window)
        PaneGrips.snap(in: root, animated: false)
        PaneWindow.spin(window)
        #expect(abs(divider.pane.frame.width - 360) < 0.5)
        PaneGrips.place(divider, width: 380)
        PaneWindow.spin(window)
        PaneGrips.snap(in: root, animated: false)
        PaneWindow.spin(window)
        #expect(abs(divider.pane.frame.width - 380) < 1)
    }

    @Test("the width the window saves is the width it draws, and opens at the saved one")
    func savedWidthIsTheDrawnWidth() async throws {
        let app = await PaneWindow.app()
        let window = try await PaneWindow.open(app)
        let root = try #require(window.contentView)
        for (side, moved) in [(PaneGrips.Side.inspector, 517.0), (.sidebar, 333)] {
            let divider = try #require(PaneGrips.dividers(in: root).first { $0.side == side })
            PaneGrips.place(divider, width: moved)
            PaneWindow.spin(window) {
                abs(PaneWindow.saved(app, side) - divider.pane.frame.width) < 0.5
            }
            let drawn = divider.pane.frame.width
            #expect(abs(drawn - moved) < 1, "\(side) drawn \(drawn)")
            #expect(abs(PaneWindow.saved(app, side) - drawn) < 0.5, "\(side) saved")
        }
        app.window.save()
        window.close()

        // A new window on the same settings opens at the saved widths.
        let again = await PaneWindow.app(defaults: app.env.defaults)
        let reopened = try await PaneWindow.open(again)
        defer { reopened.close() }
        let inspector = try #require(PaneWindow.item(reopened, .inspector))
        let sidebar = try #require(PaneWindow.item(reopened, .sidebar))
        #expect(abs(inspector.viewController.view.frame.width - 517) < 1)
        let drawn = try #require(PaneWindow.drawn(reopened, .sidebar))
        #expect(abs(drawn - 333) < 1, PaneWindow.widths(reopened, sidebar))
    }

    @Test("AppKit's autosave of the split views stays off: the window model saves the widths")
    func noAutosave() async throws {
        let app = await PaneWindow.app()
        let window = try await PaneWindow.open(app)
        defer { window.close() }
        let root = try #require(window.contentView)
        let outer = try #require(PaneGrips.splitViews(in: root).first)
        // As the scene names it in the app.
        outer.autosaveName = "main, SidebarNavigationSplitView"
        let divider = try #require(PaneGrips.dividers(in: root).first { $0.side == .sidebar })
        PaneGrips.place(divider, width: 300)
        PaneWindow.spin(window) { outer.autosaveName == nil }
        #expect(PaneGrips.splitViews(in: root).allSatisfy { $0.autosaveName == nil })
        #expect(!PaneGrips.differs(drawn: 263.6, saved: 264))
        #expect(PaneGrips.differs(drawn: 240, saved: 264))
    }

    @Test("a window that opens at 800 shows one pane from its first frame")
    func opensNarrowWithOnePane() async throws {
        let app = await PaneWindow.app()
        // Both open, as a wide window last left them; the window model starts at 1280.
        app.window.setSidebar(true)
        app.window.setInspector(true)
        #expect(app.window.sidebarOpen && app.window.inspectorOpen)
        let window = PaneWindow.window(app, width: 800)
        defer { window.close() }
        window.contentView?.layoutSubtreeIfNeeded()
        // Attached to the window, before any frame: the real width.
        #expect(app.window.width == 800)
        #expect(app.window.sidebarOpen && !app.window.inspectorOpen)
        PaneWindow.spin(window)
        #expect(PaneWindow.item(window, .inspector).map(\.isCollapsed) ?? true)
    }
    @Test("the grip's line lights 2 pt wide after the dwell, follows the divider and goes")
    func hoverLine() throws {
        #expect(
            PaneGrips.lineRect(divider: CGRect(x: 100, y: 0, width: 1, height: 500))
                == CGRect(x: 99.5, y: 0, width: 2, height: 500))
        #expect(Tokens.Motion.gripDwellMs == 150)
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 500), styleMask: [.titled],
            backing: .buffered, defer: true)
        let split = NSSplitView(frame: NSRect(x: 0, y: 0, width: 900, height: 500))
        split.isVertical = true
        for width in [264.0, 636] {
            split.addArrangedSubview(NSView(frame: NSRect(x: 0, y: 0, width: width, height: 500)))
        }
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 900, height: 500))
        root.addSubview(split)
        window.contentView = root
        split.adjustSubviews()
        split.setPosition(264, ofDividerAt: 0)
        let divider = try #require(PaneGrips.dividers(in: root).first)
        let x = split.convert(divider.frame, to: nil).midX
        #expect(PaneGrips.grip(at: CGPoint(x: x + 2.5, y: 200), in: root)?.side == .sidebar)
        #expect(PaneGrips.grip(at: CGPoint(x: x + 4, y: 200), in: root) == nil)

        let hover = PaneGrips.HoverLine(on: window) { Look() }
        #expect(root.subviews.last === hover.overlay)
        #expect(hover.overlay.hitTest(CGPoint(x: x, y: 200)) == nil)
        hover.moved(to: CGPoint(x: x, y: 200))
        #expect(hover.side == .sidebar && !hover.isLit && hover.overlay.line == nil)
        hover.dwelt()
        let line = try #require(hover.overlay.line)
        #expect(line.width == 2 && abs(line.midX - x) <= 1)
        // A drag moves the divider: the line follows.
        split.setPosition(300, ofDividerAt: 0)
        hover.splitViewsChanged()
        #expect(
            abs((hover.overlay.line?.midX ?? 0) - split.convert(divider.frame, to: nil).midX) <= 1)
        hover.moved(to: CGPoint(x: 600, y: 200))
        #expect(hover.side == nil && hover.overlay.line == nil)
        // Leaving before the dwell passes lights nothing.
        hover.moved(to: CGPoint(x: split.convert(divider.frame, to: nil).midX, y: 200))
        hover.left()
        hover.dwelt()
        #expect(hover.overlay.line == nil)
    }
}

/// A real window on the app, as `PaneWidthTests` makes it, for the pane tests.
@MainActor
enum PaneWindow {
    static let hello = Hello(
        version: "0.1.0", hasConfig: true, defaultModel: "local/granite-4.2-3b",
        totalRamMb: 16384,
        paths: HostPaths(
            config: "/home/demo/.config/low", data: "/home/demo/.local/share/low",
            state: "/home/demo/.local/state/low", cache: "/home/demo/.cache/low"),
        theme: .lowDark)

    /// An app on a FakeHost with one project of two sessions, each with a reply.
    static func app(defaults: (any Defaults)? = nil) async -> AppModel {
        let fake = FakeHost()
        fake.reply(RPC.Hello.self, with: hello)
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
        env.defaults = defaults ?? MemoryDefaults()
        let app = AppModel(client: fake, env: env)
        await app.start()
        await app.select("a")
        return app
    }

    static func window(_ app: AppModel, width: CGFloat, height: CGFloat = 800) -> NSWindow {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: RootView(model: app))
        return window
    }

    /// A 1400 window with the sidebar and the inspector open, laid out, and the sidebar
    /// put at the window model's width. The window puts it there once its split views
    /// exist, which takes turns of the main queue as well as layout: the wait lets the
    /// main queue run between turns, as the app's run loop does.
    static func open(_ app: AppModel) async throws -> NSWindow {
        app.window.setSidebar(true)
        app.window.setInspector(true)
        let saved = CGFloat(app.window.sidebarWidth)
        let window = window(app, width: 1400)
        let end = Date().addingTimeInterval(Slowdown.seconds(2))
        while Date() < end {
            spin(window, for: 0.02)
            let inspector = item(window, .inspector)
            let open =
                inspector.map { !$0.isCollapsed && $0.viewController.view.frame.width > 1 }
                ?? false
            if open, let sidebar = drawn(window, .sidebar), abs(sidebar - saved) < 1 { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        spin(window)
        return window
    }

    /// A pane's drawn width, as the window measures and saves it (`PaneGrips.widths`).
    static func drawn(_ window: NSWindow, _ side: PaneGrips.Side) -> CGFloat? {
        guard let root = window.contentView else { return nil }
        let widths = PaneGrips.widths(in: root)
        return side == .sidebar ? widths.sidebar : widths.inspector
    }

    /// The drawn width and the split item's view's, for a failure's message. (On the CI
    /// runner's macOS 26 the sidebar item's view once measured 8 off the width asked for;
    /// the drawn pane is what the window saves and what the user sees.)
    static func widths(_ window: NSWindow, _ item: NSSplitViewItem) -> Comment {
        let side: PaneGrips.Side = item.behavior == .sidebar ? .sidebar : .inspector
        let drawn = drawn(window, side).map { "\($0)" } ?? "none"
        return "drawn \(drawn), the item's view \(item.viewController.view.frame.width)"
    }

    static func spin(
        _ window: NSWindow, for seconds: Double = 0.3, until done: () -> Bool = { false }
    ) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end, !done() {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            window.contentView?.layoutSubtreeIfNeeded()
        }
    }

    static func item(_ window: NSWindow, _ side: PaneGrips.Side) -> NSSplitViewItem? {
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
        let items = (window.contentView.map(find) ?? []).flatMap(\.splitViewItems)
        return items.first { $0.behavior == (side == .sidebar ? .sidebar : .inspector) }
    }

    static func saved(_ app: AppModel, _ side: PaneGrips.Side) -> CGFloat {
        CGFloat(side == .sidebar ? app.window.sidebarWidth : app.window.inspectorWidth)
    }
}

extension CGPoint {
    fileprivate static func + (a: CGPoint, b: CGPoint) -> CGPoint {
        CGPoint(x: a.x + b.x, y: a.y + b.y)
    }

}
