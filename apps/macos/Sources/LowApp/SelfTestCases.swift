import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI
import SwiftUI

// The self-test's cases after the first idle window (ui-spec 10.5, 1.4): two idle seconds
// in the terminal view, and "Jump to latest" from the top of a long transcript.

extension SelfTest {
    /// The terminal view of the session on screen: open it, let it settle, count the host's
    /// event batches in two idle seconds, then go back to the rich view.
    func terminalIdle(_ session: SessionModel) async -> (count: Int, kinds: [String]) {
        model.setView(.terminal, for: session.id)
        try? await Task.sleep(for: .milliseconds(500))
        await session.terminal.idle()
        var kinds: [String] = []
        let start = Date()
        model.eventTap = { events in
            let at = Int(Date().timeIntervalSince(start) * 1000)
            kinds += events.map { "\(Self.kind($0))@\(at)ms" }
        }
        let batches = model.batchesApplied
        try? await Task.sleep(for: .seconds(2))
        let idle = model.batchesApplied - batches
        model.eventTap = nil
        model.setView(.rich, for: session.id)
        return (idle, kinds)
    }

    /// An event's kind, for the report: `term`, `session`, `app.status`, ...
    static func kind(_ event: HostEvent) -> String {
        switch event {
        case .app(.status(_, let status, _)): "app.status(\(status.rawValue))"
        case .app(let e): "app." + "\(e)".prefix { $0 != "(" }
        case .session: "session"
        case .term(let f): f.full ? "term.full" : "term(\(f.lines.count) rows)"
        case .job: "job"
        case .termExit: "term.exit"
        case .external: "external"
        case .attachProgress: "attach.progress"
        case .disconnected: "disconnected"
        case .reconnected: "reconnected"
        }
    }

    /// What the jump case found: how far from the end the view is, and whether the pill
    /// is still there.
    struct JumpResult {
        var distance: Double
        var pill: Bool
        var ok: Bool { distance <= 1 && !pill }
    }

    /// 400 rows whose heights differ a lot, scrolled to the top in a window of their own,
    /// then the pill: the view must land at the true end (at most 1 point from it), with
    /// no pill, within three seconds. The same case as `TranscriptViewTests.jump`.
    func jumpFromTop() async -> JumpResult {
        let session = SessionModel(id: "self-test-jump", client: FakeHost(), env: model.env)
        let cells = (0..<400).map { (i: Int) -> Cell in
            guard i % 3 == 0 else {
                return Cell(index: i, version: 1, kind: .notice, level: .info, text: "notice \(i)")
            }
            let lines = (0...(i * 7 % 30)).map { "line \($0) of \(i)" }
            return Cell(
                index: i, version: 1, kind: .user, text: lines.joined(separator: "\n"),
                item: ItemID(i))
        }
        session.reset(
            SessionState(
                id: session.id, cwd: "/", totalCells: cells.count, cells: cells,
                status: Status(model: "self-test")))
        let transcript = session.transcript
        let probe = TranscriptProbe()
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 800, height: 600), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let host = NSHostingView(
            rootView: TranscriptView(model: transcript).environment(\.transcriptProbe, probe))
        window.contentView = host
        defer { window.close() }

        await pump(20, host)
        // A long way up, past rows the stack has never laid out.
        for _ in 0..<12 {
            await wheel(4000, times: 10, host)
            if (Self.scrollView(in: host)?.contentView.bounds.origin.y ?? 0) <= 1 { break }
        }
        transcript.jumpToLatest()
        let end = Date().addingTimeInterval(3)
        while Date() < end {
            await pump(1, host)
            if Self.distanceFromEnd(host) <= 1 && probe.live.contains(399) { break }
        }
        await pump(10, host)
        return JumpResult(distance: Self.distanceFromEnd(host), pill: transcript.pill != nil)
    }

    /// Let SwiftUI update and lay out, `turns` times 10 ms.
    private func pump(_ turns: Int, _ host: NSView) async {
        for _ in 0..<turns {
            try? await Task.sleep(for: .milliseconds(10))
            host.layoutSubtreeIfNeeded()
        }
    }

    /// The wheel turned towards the top.
    private func wheel(_ dy: Int32, times: Int, _ host: NSView) async {
        guard let scroll = Self.scrollView(in: host) else { return }
        for _ in 0..<times {
            let event = CGEvent(
                scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: dy,
                wheel2: 0, wheel3: 0)
            if let event, let ns = NSEvent(cgEvent: event) { scroll.scrollWheel(with: ns) }
        }
        await pump(3, host)
    }

    /// The transcript's scroll view: the outermost one.
    private static func scrollView(in view: NSView) -> NSScrollView? {
        if let s = view as? NSScrollView, s.documentView != nil { return s }
        for sub in view.subviews {
            if let s = scrollView(in: sub) { return s }
        }
        return nil
    }

    /// How far the content's end is below the visible part.
    private static func distanceFromEnd(_ host: NSView) -> Double {
        guard let scroll = scrollView(in: host), let doc = scroll.documentView else {
            return .infinity
        }
        let clip = scroll.contentView.bounds
        return Double(doc.frame.height - clip.height - clip.origin.y)
    }
}

// Attached files (plan-attachments 10): a tray of three files and a sent message's gallery
// held still (`attach`), and a drag of files that enters the chat area and leaves
// (`attach_drop`). Stubs until MAC-DOCK and MAC-CHAT draw them: the workspace stands in,
// held still the same way.
extension SelfTest {
    func attachCase(_ session: SessionModel) async -> SelfTestCase {
        await workspaceCase(session)
    }

    func attachDropCase(_ session: SessionModel) async -> SelfTestCase {
        await workspaceCase(session)
    }
}
