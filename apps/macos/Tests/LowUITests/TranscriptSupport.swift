import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

/// A session attached to a fixture's session, with the fixture's updates for it applied
/// up to `seq`.
@MainActor
struct TranscriptReplay {
    let host: FakeHost
    let session: SessionModel
    let updates: [SessionUpdate]

    /// The session as the fixture's attach reply has it, with nothing awaited: the host
    /// still answers later calls (paging, full text) from the fixture.
    init(
        _ name: String, id: SessionID, window: Int = 200, through seq: Int = .max,
        env: AppEnvironment = .testing()
    ) throws {
        let fixture = try Fixture.named(name)
        host = FakeHost()
        FixturePlayer.install(fixture, on: host)
        session = SessionModel(id: id, client: host, env: env)
        var script = FixtureScript(fixture)
        let params: JSONValue = ["id": .string(id.rawValue), "window": .number(Double(window))]
        let reply = try #require(script.next("session.attach", params: params)?.reply)
        session.reset(try #require(reply["result"]).decode(SessionState.self))
        var updates: [SessionUpdate] = []
        for case .session(let u) in try fixture.events() where u.id == id { updates.append(u) }
        self.updates = updates
        play(through: seq)
    }

    var transcript: TranscriptModel { session.transcript }

    func play(through seq: Int = .max) {
        for u in updates where u.seq > session.seq && u.seq <= seq { session.apply(u) }
    }

    static let tools: SessionID = "20261127-0931-r7c2xd"
    static let basic: SessionID = "20261127-0915-k3f9aq"
    static let paged: SessionID = "20261126-1702-p8w2mz"
}

/// A view in an offscreen window, as the app lays it out.
@MainActor
final class HostedView {
    let window: NSWindow
    let host: NSView

    /// - Parameter onScreen: order the window in, so it draws and runs animations. Only
    ///   with `LOW_UI_TESTS=1` (`OffScreen`), and not with `LOW_TEST_NO_DRAW` set: otherwise
    ///   it stays out, as a headless runner's windows never draw.
    init(_ view: some View, width: CGFloat = 800, height: CGFloat = 600, onScreen: Bool = false) {
        window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: width, height: height),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        host = NSHostingView(rootView: view)
        window.contentView = host
        if onScreen && !HostedView.noDraw { window.orderFrontRegardless() }
        host.layoutSubtreeIfNeeded()
    }

    /// Windows stay out of the screen and never draw, as on a headless runner: always
    /// without `LOW_UI_TESTS=1`, and with it when `LOW_TEST_NO_DRAW` is set.
    static let noDraw =
        !OffScreen.shown || ProcessInfo.processInfo.environment["LOW_TEST_NO_DRAW"] != nil

    /// The window is on screen and drawing.
    var isDrawing: Bool { window.occlusionState.contains(.visible) }

    /// Let SwiftUI update and lay out, `turns` times 10 ms.
    func pump(_ turns: Int = 10) {
        for _ in 0..<turns {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            host.layoutSubtreeIfNeeded()
        }
    }

    /// Pump until `condition` holds, at most `seconds`.
    func wait(_ seconds: Double = 2, until condition: () -> Bool) -> Bool {
        let end = Date().addingTimeInterval(seconds)
        while !condition() && Date() < end { pump(1) }
        return condition()
    }

    /// `pump`, letting the main queue run between turns. A test that only pumps holds the
    /// main queue for as long as it runs, so the view's own follow-ups (a `Task`, a
    /// main-queue block, the fallback that lands a glide in a window that does not draw)
    /// wait until it ends; the app's run loop runs them between turns, and so does this.
    func turn(_ turns: Int = 10) async {
        for _ in 0..<turns {
            pump(1)
            try? await Task.sleep(for: .milliseconds(1))
        }
    }

    /// `turn` until `condition` holds, at most `seconds` scaled by `Slowdown`.
    func until(_ seconds: Double = 2, _ condition: () -> Bool) async -> Bool {
        let end = Date().addingTimeInterval(Slowdown.seconds(seconds))
        while !condition() && Date() < end { await turn(1) }
        return condition()
    }

    /// The transcript's scroll view: the outermost one, found before those inside rows.
    var scrollView: NSScrollView? { Self.find(host) }

    private static func find(_ view: NSView) -> NSScrollView? {
        if let s = view as? NSScrollView, s.documentView != nil { return s }
        for sub in view.subviews {
            if let s = find(sub) { return s }
        }
        return nil
    }

    /// The user turns the wheel: positive moves towards the top.
    func wheel(_ dy: Int32, times: Int = 1) {
        guard let sv = scrollView else { return }
        for _ in 0..<times {
            let event = CGEvent(
                scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: dy,
                wheel2: 0, wheel3: 0)
            if let event, let ns = NSEvent(cgEvent: event) { sv.scrollWheel(with: ns) }
        }
        pump(3)
    }

    /// How far the content's end is below the visible part.
    var distanceFromEnd: CGFloat {
        guard let sv = scrollView, let doc = sv.documentView else { return .nan }
        let clip = sv.contentView.bounds
        return doc.frame.height - clip.height - clip.origin.y
    }

    /// Where the visible part starts in the content.
    var offset: CGFloat { scrollView?.contentView.bounds.origin.y ?? .nan }

    func close() {
        window.close()
    }
}

/// Renders a view and says whether something other than its background was drawn: more
/// than `fraction` of its pixels differ from the top-left one.
@MainActor
func rendersContent(_ view: some View, width: CGFloat = 800, fraction: Double = 0.005) -> Bool {
    let renderer = ImageRenderer(content: view.frame(width: width))
    renderer.scale = 1
    guard let image = renderer.cgImage, image.width > 0, image.height > 0 else { return false }
    let rep = NSBitmapImageRep(cgImage: image)
    guard let background = rep.colorAt(x: 0, y: 0) else { return false }
    var differing = 0
    let step = 2
    var samples = 0
    for y in stride(from: 0, to: rep.pixelsHigh, by: step) {
        for x in stride(from: 0, to: rep.pixelsWide, by: step) {
            samples += 1
            if let c = rep.colorAt(x: x, y: y), c != background { differing += 1 }
        }
    }
    return Double(differing) / Double(max(1, samples)) > fraction
}

/// An outline line cut to `width` characters, so expected outlines stay readable.
func cut(_ line: String, _ width: Int = 96) -> String {
    line.count <= width ? line : String(line.prefix(width - 1)) + "…"
}
