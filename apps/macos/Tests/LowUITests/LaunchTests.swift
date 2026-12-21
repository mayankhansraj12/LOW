import AppKit
import Foundation
import LowClient
import LowModels
import SwiftUI
import Testing

@testable import LowUI

/// The launch animation (ui-spec 6.14): its dots fly as `low_view::motion::intro` says
/// (`tests/fixtures/ui/intro-vectors.json`), and the overlay's timeline ends.
@Suite("The launch animation")
struct LaunchTests {
    static func vectors() throws -> [String: Any] {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/intro-vectors.json")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require(json as? [String: Any])
    }

    static func float(_ v: Any?) -> Float { (v as? NSNumber)?.floatValue ?? .nan }

    static func point(_ v: Any?) -> SIMD2<Float> {
        let a = v as? [Any] ?? []
        return SIMD2(float(a.first), float(a.last))
    }

    @Test("the dots of intro-vectors.json fly where low_view says, within 0.001")
    func vectors() throws {
        let v = try Self.vectors()
        #expect(v["map"] as? String == "1x")
        let centre = Self.point(v["centre"])
        let corners = try #require(v["corners"] as? [Any]).map(Self.point)
        let seed = try #require((v["seed"] as? NSNumber)?.uint64Value)
        #expect(seed == LaunchFlight.seed)
        let targets = LaunchFlight.targets(Brand.dots1x, centre: centre)
        #expect(targets.count == (v["count"] as? Int))
        let flight = LaunchFlight(
            targets: targets, centre: centre, corners: corners, assemble: Self.float(v["assemble"]),
            seed: seed)
        let dots = try #require(v["dots"] as? [[String: Any]])
        #expect(dots.count == 8)
        func near(_ a: SIMD2<Float>, _ b: SIMD2<Float>) -> Bool {
            abs(a.x - b.x) < 0.001 && abs(a.y - b.y) < 0.001
        }
        for dot in dots {
            let i = try #require(dot["dot"] as? Int)
            #expect(flight.dots[i].rank == dot["rank"] as? Int, "dot \(i)")
            #expect(near(flight.dots[i].start, Self.point(dot["start"])), "dot \(i)")
            #expect(near(flight.dots[i].target, Self.point(dot["target"])), "dot \(i)")
            for at in try #require(dot["at"] as? [[String: Any]]) {
                let t = Self.float(at["t"])
                let want = SIMD2(Self.float(at["x"]), Self.float(at["y"]))
                let have = flight.position(i, at: t)
                #expect(near(have, want), "dot \(i) at \(t): \(have) for \(want)")
                #expect(abs(flight.tau(i, t) - Self.float(at["tau"])) < 0.001)
            }
        }
        #expect(flight.done(Self.float(v["assemble"])))
    }

    @Test("the apps' map: 910 dots, all landed by the end of the assemble phase")
    func apps() {
        let flight = LaunchTimeline.flight(field: CGSize(width: 1440, height: 932))
        #expect(flight.dots.count == 910)
        let t = Float(LaunchTimeline.assemble)
        for i in flight.dots.indices {
            #expect(flight.delay(i) + flight.travelTime <= t + 1e-4)
            #expect(flight.position(i, at: t) == flight.dots[i].target)
        }
    }
}

/// The launch's dock (6.14): it lands exactly on the brand row's lockup, wherever the row
/// is laid out in the window, and hands over to it with no jump.
@MainActor
@Suite("The launch's dock")
struct LaunchDockTests {
    @Test("the dock's spring starts at rest and ends exactly at 1, with no jump")
    func progress() {
        let d = LaunchTimeline.dock
        #expect(LaunchDock.progress(0, duration: d) == 0)
        #expect(LaunchDock.progress(d, duration: d) == 1)
        #expect(LaunchDock.progress(d + 1, duration: d) == 1)
        // `gentle` itself is not quite settled when the dock ends: that is what is taken up.
        #expect(abs(LaunchDock.spring(d) - 1) > 1e-4)
        var last = 0.0
        var steepest = 0.0
        for n in 1...240 {
            let k = LaunchDock.progress(Double(n) / 240 * d, duration: d)
            steepest = max(steepest, abs(k - last))
            #expect(k <= 1.01, "it overshoots a little at most")
            last = k
        }
        // At 240 a dock, no step is more than a few hundredths: no jump, at the end either.
        #expect(steepest < 0.03, "\(steepest)")
        let end = 1 - LaunchDock.progress(d * 239 / 240, duration: d)
        #expect(abs(end) < 0.002, "the last step: \(end)")
    }

    @Test("the dock's last place is the target exactly, the scale in proportion")
    func place() {
        let from = (centre: CGPoint(x: 735, y: 420), scale: CGFloat(1))
        let to = (centre: CGPoint(x: 37.075, y: 70), scale: CGFloat(50.15 / 1304))
        let end = LaunchDock.place(from: from, to: to, k: 1)
        #expect(abs(end.centre.x - to.centre.x) < 1e-9 && abs(end.centre.y - to.centre.y) < 1e-9)
        #expect(abs(end.scale - to.scale) < 1e-12)
        let mid = LaunchDock.place(from: from, to: to, k: 0.5)
        #expect(abs(mid.scale - sqrt(to.scale)) < 1e-9, "it shrinks evenly")
    }

    /// The real brand row in the sidebar, in a window whose content runs under its title
    /// bar (a safe area at the top, as the app's toolbar makes), and the overlay over it as
    /// the app puts it.
    private func window(stage: LaunchStage, sidebar: Bool = true) -> (NSWindow, NSView) {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1000, height: 640),
            styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let app = AppModel(client: FakeHost(), env: .testing())
        let look = Look()
        let root = HStack(spacing: 0) {
            if sidebar {
                SidebarView(model: app).frame(width: 260)
            }
            Color.clear
        }
        .lowRoot(look)
        .environment(stage)
        .overlay { LaunchOverlay(stage: stage, look: look) }
        // The full tier, whatever the machine's "Reduce motion" (a CI runner's is on).
        .environment(\.systemReduceMotionPin, false)
        let host = NSHostingView(rootView: root)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        return (window, host)
    }

    private func until(_ seconds: Double, _ done: () -> Bool) async {
        let end = Date().addingTimeInterval(Slowdown.seconds(seconds))
        while !done() && Date() < end { try? await Task.sleep(for: .milliseconds(10)) }
    }

    /// Whether the test's sidebar is shown.
    @Observable @MainActor final class Shown {
        var sidebar = true
        var inspector = false
    }

    /// The sidebar while `shown.sidebar`, beside an empty pane.
    struct Closable: View {
        let shown: Shown
        let app: AppModel

        var body: some View {
            HStack(spacing: 0) {
                if shown.sidebar { SidebarView(model: app).frame(width: 260) }
                Color.clear
            }
        }
    }

    @Test("a sidebar that closes is no longer the dock's target")
    func closedSidebar() async throws {
        let stage = LaunchStage()
        let shown = Shown()
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1000, height: 640),
            styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let app = AppModel(client: FakeHost(), env: .testing())
        let root = Closable(shown: shown, app: app).lowRoot(Look()).environment(stage)
        let host = NSHostingView(rootView: root)
        window.contentView = host
        window.orderFront(nil)
        host.layoutSubtreeIfNeeded()
        await until(2) { stage.dockFrame != nil }
        #expect(stage.dockFrame != nil)
        shown.sidebar = false
        await until(2) {
            host.layoutSubtreeIfNeeded()
            return stage.dockFrame == nil
        }
        #expect(stage.dockFrame == nil)
    }

    @Test("the lockup lands on the brand row's, within half a point, under a title bar")
    func lands() async throws {
        let stage = LaunchStage()
        stage.start()
        let (window, host) = window(stage: stage)
        defer { window.close() }
        await until(2) { stage.view?.layer?.sublayers?.isEmpty == false && stage.dockFrame != nil }
        #expect(stage.dockFrame != nil, "the brand row was laid out")
        let view = try #require(stage.view)
        // Where the brand row is, by AppKit's own measure: below the safe area at the top,
        // `sp12` in, centred in its 36 high row.
        let size = BrandLockup.size(markWidth: BrandRow.markWidth)
        let top = host.safeAreaInsets.top
        #expect(top > 20, "the content runs under the title bar: \(top)")
        let row = CGRect(
            x: Tokens.Space.sp12, y: top + (36 - size.height) / 2, width: size.width,
            height: size.height)
        stage.skip()
        let landed = try #require(view.landed)
        let inHost = host.convert(landed, from: view)
        func near(_ a: CGRect, _ b: CGRect) -> Bool {
            abs(a.minX - b.minX) <= 0.5 && abs(a.minY - b.minY) <= 0.5
                && abs(a.width - b.width) <= 0.5 && abs(a.height - b.height) <= 0.5
        }
        #expect(near(inHost, row), "landed \(inHost), the row's \(row)")
        let mark = BrandLockup.markRect(in: inHost)
        #expect(near(mark, BrandLockup.markRect(in: row)), "the mark \(mark)")
        // Once it has landed the row shows its own lockup; what is on screen is the target.
        await until(2) { !stage.playing }
        #expect(!stage.playing && stage.lastMs != nil)
        #expect(near(host.convert(view.lockupOnScreen, from: view), row))
        await until(2) { stage.live == 0 }
        #expect(stage.live == 0 && !stage.shown)
    }

    @Test("with the sidebar closed it fades where it is, and ends")
    func noRow() async throws {
        let stage = LaunchStage()
        stage.start()
        let (window, _) = window(stage: stage, sidebar: false)
        defer { window.close() }
        await until(2) { stage.view?.layer?.sublayers?.isEmpty == false }
        let view = try #require(stage.view)
        #expect(view.dockRect() == nil)
        stage.skip()
        #expect(view.landed == nil)
        await until(2) { stage.live == 0 }
        #expect(!stage.playing && stage.live == 0)
    }

    /// The window's panes as the workspace has them: the sidebar (260) when shown, the
    /// chat pane below the title bar with a banner on top, and in it the session's screen
    /// beside an inspector (300) when shown.
    struct Panes: View {
        let shown: Shown
        let app: AppModel

        var body: some View {
            HStack(spacing: 0) {
                if shown.sidebar { SidebarView(model: app).frame(width: 260) }
                VStack(spacing: 0) {
                    Color.clear.frame(height: 30)
                    HStack(spacing: 0) {
                        Color.clear.launchPane(.content)
                        if shown.inspector { Color.clear.frame(width: 300) }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .launchPane(.column)
            }
        }
    }

    @Test("the mark stands in the middle of the chat pane: sidebar open, closed, inspector")
    func centredOnPane() async throws {
        let shown = Shown()
        let stage = LaunchStage()
        stage.start()
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1000, height: 640),
            styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let app = AppModel(client: FakeHost(), env: .testing())
        let look = Look()
        let root = Panes(shown: shown, app: app)
            .lowRoot(look)
            .environment(stage)
            .overlay { LaunchOverlay(stage: stage, look: look) }
            .environment(\.systemReduceMotionPin, false)
        let host = NSHostingView(rootView: root)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        await until(2) { stage.view?.layer?.sublayers?.isEmpty == false && stage.paneFrame != nil }
        let view = try #require(stage.view)
        let top = host.safeAreaInsets.top

        /// The mark's centre in the host, against the pane's: x from `left` to `right`,
        /// y from the safe area's top to the window's bottom.
        func expectCentred(left: CGFloat, right: CGFloat, _ what: String) async {
            let want = CGPoint(x: (left + right) / 2, y: (top + 640) / 2)
            await until(2) {
                host.layoutSubtreeIfNeeded()
                let at = host.convert(view.markCentre, from: view)
                return abs(at.x - want.x) <= 0.5 && abs(at.y - want.y) <= 0.5
            }
            let at = host.convert(view.markCentre, from: view)
            #expect(
                abs(at.x - want.x) <= 0.5 && abs(at.y - want.y) <= 0.5,
                "\(what): the mark at \(at), the pane's middle \(want)")
            // Not the window's middle, where it stood before.
            if left > 0 || right < 1000 { #expect(abs(at.x - 500) > 10, "\(what)") }
        }

        await expectCentred(left: 260, right: 1000, "sidebar open")
        shown.inspector = true
        await expectCentred(left: 260, right: 700, "sidebar and inspector open")
        shown.sidebar = false
        await expectCentred(left: 0, right: 700, "inspector open, sidebar closed")
        shown.inspector = false
        await expectCentred(left: 0, right: 1000, "sidebar closed")
        // The dots fly in the pane, about the same middle.
        let dots = try #require(view.layer?.sublayers?.first { ($0.sublayers?.count ?? 0) > 100 })
        #expect(abs(dots.position.x - view.markCentre.x) <= 0.5)
        stage.skip()
        await until(2) { stage.live == 0 }
        #expect(stage.live == 0)
    }

    @Test("the still frames' timing functions are Core Animation's, ends exact")
    func stillEases() {
        for ease in [StillEase.in, StillEase.out, StillEase.inOut] {
            #expect(abs(ease(0)) < 1e-9 && abs(ease(1) - 1) < 1e-9)
            #expect(ease(0.25) < ease(0.5) && ease(0.5) < ease(0.75))
        }
        #expect(StillEase.out(0.5) > 0.5 && StillEase.in(0.5) < 0.5)
        #expect(abs(StillEase.inOut(0.5) - 0.5) < 1e-6)
        let track: [(Double, Double)] = [(0, 0), (1, 0), (2, 1), (3, 1)]
        #expect(LaunchStillView.keyframes(-1, track) == 0)
        #expect(LaunchStillView.keyframes(1.5, track) == 0.5)
        #expect(LaunchStillView.keyframes(9, track) == 1)
    }

    @MainActor @Test("the still frames hide the brand row's lockup until the landing only")
    func stillPoses() {
        let stage = LaunchStage()
        let clock = LaunchStillClock(stage: stage)
        clock.time = 0
        #expect(stage.playing && !stage.shown)
        clock.time = LaunchTimeline.total
        #expect(!stage.playing)
        clock.time = 0.5
        clock.time = nil
        #expect(!stage.playing && stage.live == 0)
    }
}
