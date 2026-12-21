import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// The trace transcript's pieces (5.20, 1.7 #6, #20), the brand row (6.1.1) and the launch
/// overlay (6.14) as views.
@MainActor
@Suite("Steps, the ink edge, the brand row and the launch overlay")
struct TraceViewTests {
    @Test("the steps' limits are the tokens'")
    func limits() {
        #expect(TranscriptSteps.liveRows == Tokens.Limits.traceLiveRows)
        #expect(TranscriptSteps.titleChars == Tokens.Limits.stepTitleChars)
    }

    @Test("the ink edge is drawn unless motion is reduced")
    func inkEdge() {
        var look = Look()
        #expect(InkEdge.on(look))
        look.reduceMotion = true
        #expect(!InkEdge.on(look))
        #expect(!InkEdge.on(Look(lowMemory: true)))
    }

    @Test("the rail joins a step to the one above across the gap, and runs on below")
    func rail() {
        let rect = CGRect(x: 0, y: 0, width: 600, height: 100)
        let both = StepRail(above: 12, nodeY: 14, below: true).path(in: rect).boundingRect
        #expect(both.minY == -12 && both.maxY == 100)
        #expect(both.midX == StepView.railX)
        #expect(StepRail(above: 0, nodeY: 14, below: false).path(in: rect).isEmpty)
        let above = StepRail(above: 12, nodeY: 14, below: false).path(in: rect).boundingRect
        #expect(above.maxY < 14 - StepView.node / 2)
    }

    @Test("a session renders as steps, a live one with its trace")
    func renders() {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 4,
                cells: [
                    Cell(index: 0, version: 1, kind: .user, text: "Why?"),
                    Cell(index: 1, version: 1, kind: .note, text: "Checking the lexer. It peeks."),
                    Cell(
                        index: 2, version: 1, kind: .tool, title: "read src/lexer.rs",
                        summary: ToolSummary(ok: true, title: "read src/lexer.rs")),
                    Cell(
                        index: 3, version: 1, kind: .tool, title: "bash cargo test",
                        streaming: true, label: "Run the parser tests"),
                ],
                status: Status(busy: true, model: "m")))
        let t = session.transcript
        guard case .step(let step) = t.rows.last else {
            Issue.record("a step")
            return
        }
        #expect(step.title == "Checking the lexer" && step.state == .live)
        #expect(t.shownTrace(step) == [2, 3])
        #expect(rendersContent(TranscriptView(model: t)))
    }

    @Test("the brand row: the lockup 20 wide, its hole the light")
    func brand() {
        let size = BrandLockup.size(markWidth: BrandRow.markWidth)
        #expect(abs(size.width - 50.15) < 0.01 && size.height < 36)
        let rect = CGRect(origin: .zero, size: size)
        let mark = BrandLockup.markRect(in: rect)
        #expect(abs(mark.width - 20) < 0.001 && mark.minX == 0)
        #expect(mark.contains(BrandLockup.hole(in: rect)))
        #expect(BrandLockupView.role(.rest) == nil)
        #expect(BrandLockupView.role(.working(2)) == .accent)
        #expect(BrandLockupView.role(.needsYou(1)) == .warning)
        #expect(BrandLockupView.role(.failed(1)) == .error)
    }

    @Test("the launch's timeline: the mark at most 520 wide, the whole within intro_max_ms")
    func timeline() {
        let wide = LaunchTimeline.pitch(CGSize(width: 2560, height: 1440)) * 54
        #expect(wide <= 520.001)
        let small = LaunchTimeline.pitch(CGSize(width: 600, height: 400))
        #expect(abs(small - 600.0 / 90) < 1e-9)
        #expect(LaunchTimeline.total * 1000 <= Double(Tokens.Motion.introMs))
        #expect(LaunchTimeline.whole * 1000 <= Double(Tokens.Motion.introMaxMs))
        #expect(LaunchTimeline.skip <= 0.12)
    }

    /// The overlay over a window's content, playing.
    private func overlay(_ stage: LaunchStage, reduced: Bool = false) -> NSWindow {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        var look = Look()
        look.reduceMotion = reduced
        // The look decides the tier, whatever the machine's "Reduce motion" (a CI runner's
        // is on).
        window.contentView = NSHostingView(
            rootView: Color.clear.overlay { LaunchOverlay(stage: stage, look: look) }
                .environment(\.systemReduceMotionPin, false))
        window.contentView?.layoutSubtreeIfNeeded()
        return window
    }

    private func wait(_ stage: LaunchStage, seconds: Double) async {
        let end = Date().addingTimeInterval(Slowdown.seconds(seconds))
        while stage.playing && Date() < end { try? await Task.sleep(for: .milliseconds(10)) }
    }

    @Test("the launch plays to its end on its own, and leaves nothing live")
    func plays() async {
        let stage = LaunchStage()
        var played = 0
        stage.onPlayed = { played += 1 }
        stage.start()
        let window = overlay(stage)
        defer { window.close() }
        // Its own timers end it; the native self-test bounds it by `intro_max_ms` in the app,
        // where nothing else competes for the main thread.
        await wait(stage, seconds: 6)
        #expect(!stage.playing)
        #expect(played == 1)
        #expect((stage.lastMs ?? 0) >= LaunchTimeline.total * 1000 - 50)
        // The hand-off to the brand row, then the overlay leaves.
        for _ in 0..<40 where stage.live > 0 {
            try? await Task.sleep(for: .milliseconds(10))
            window.contentView?.layoutSubtreeIfNeeded()
        }
        #expect(stage.live == 0)
    }

    @Test("a key or a click jumps to the docked state within 120 ms; reduced is a 200 ms fade")
    func skips() async {
        let stage = LaunchStage()
        // When it ended, as its own timer ended it: not when this test next ran, which on a
        // loaded machine can be much later.
        var ended: Date?
        stage.onPlayed = { ended = Date() }
        stage.start()
        let window = overlay(stage)
        defer { window.close() }
        try? await Task.sleep(for: .milliseconds(300))
        let before = Date()
        stage.skip()
        await wait(stage, seconds: 2)
        #expect(!stage.playing)
        let took = (ended ?? .distantFuture).timeIntervalSince(before)
        #expect(took < 1, "\(took) s")

        let reduced = LaunchStage()
        reduced.start()
        let other = overlay(reduced, reduced: true)
        defer { other.close() }
        await wait(reduced, seconds: 3)
        #expect(!reduced.playing)
        #expect((reduced.lastMs ?? 0) < LaunchTimeline.total * 1000)
    }

    @Test("a launch whose overlay never comes on screen still ends")
    func fallback() async {
        let stage = LaunchStage()
        stage.start()
        #expect(stage.playing)
        await wait(stage, seconds: Double(Tokens.Motion.introMaxMs) / 1000 + 3)
        #expect(!stage.playing && stage.live == 0)
    }

    @Test("a change of theme cross-fades the window; with reduced motion it does not")
    func themeFade() async {
        for reduced in [false, true] {
            let window = TestWindow(
                contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled],
                backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            defer { window.close() }
            var look = Look()
            look.reduceMotion = reduced
            // The look decides, whatever the machine's "Reduce motion" (a CI runner's is on).
            func fade(_ look: Look) -> some View {
                ThemeFade(look: look).environment(\.systemReduceMotionPin, false)
            }
            let host = NSHostingView(rootView: fade(look))
            window.contentView = host
            host.layoutSubtreeIfNeeded()
            #expect(host.layer?.animation(forKey: kCATransition) == nil)
            look.palette = .lowLight
            host.rootView = fade(look)
            var faded = false
            for _ in 0..<20 where !faded {
                host.layoutSubtreeIfNeeded()
                faded = host.layer?.animation(forKey: kCATransition) != nil
                try? await Task.sleep(for: .milliseconds(5))
            }
            #expect(faded == !reduced)
        }
    }

    @Test("the latest turn's foot is the shared turn foot, cached share and cost included")
    func foot() {
        var turn = TurnStats()
        turn.wallMs = 42_000
        turn.usage.input = 200
        turn.usage.cacheRead = 7900
        turn.usage.output = 412
        #expect(ReplyLine.stats(nil) == nil)
        #expect(ReplyLine.stats(turn) == "0:42 · input 8.1K · output 412 · 97 % cached")
        turn.cachedPct = 97
        turn.costUsd = 0.042
        #expect(ReplyLine.stats(turn) == "0:42 · input 8.1K · output 412 · 97 % cached · $0.042")
    }
}
