import AppKit
import Foundation
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

@MainActor
@Suite("Status glyphs, the spinner, progress and memory-fit bars")
struct ComponentsStatusTests {
    @Test("the nine states have the glyph, colour and word of 5.9")
    func states() {
        let table: [(StatusKind, Glyph?, ColorRole, String)] = [
            (.idle, nil, .textDisabled, "Idle"),
            (.starting, .halfRing, .accent, "Starting"),
            (.running, .ringDot, .accent, "Working"),
            (.needsApproval, .diamondFilled, .warning, "Needs approval"),
            (.asked, .diamondDot, .warning, "Asked a question"),
            (.failed, .cross, .error, "Failed"),
            (.finished, .dot, .accent, "Finished"),
            (.queued, .clock, .textMuted, "Queued"),
            (.disconnected, .dash, .textDisabled, "Disconnected"),
        ]
        #expect(table.map(\.0) == StatusKind.allCases)
        for (kind, glyph, role, word) in table {
            #expect(kind.glyph == glyph, "\(kind)")
            #expect(kind.word == word)
            if glyph != nil { #expect(kind.role == role, "\(kind)") }
        }
        // The second line of a session row (5.13): muted, except "Needs approval".
        for kind in StatusKind.allCases {
            #expect(kind.lineRole == (kind == .needsApproval ? .warning : .textMuted), "\(kind)")
        }
    }

    @Test("a session's state comes from its status, or the host being down")
    func fromStatus() {
        for status in SessionStatus.allCases where status != .unknown {
            #expect(StatusKind(status).rawValue == status.rawValue)
            #expect(StatusKind(status, connected: false) == .disconnected)
        }
        #expect(StatusKind(.unknown) == .idle)
    }

    @Test("tool results and to-dos are marked as 5.9 and 5.24 say")
    func toolsAndTodos() {
        #expect(ToolState.done.glyph == .check && ToolState.done.role == .successQuiet)
        #expect(ToolState.failed.glyph == .cross && ToolState.failed.role == .errorQuiet)
        #expect(ToolState.waiting.glyph == .diamondFilled && ToolState.waiting.role == .warning)
        #expect(ToolState.denied.glyph == .dash && ToolState.denied.role == .textMuted)
        #expect(ToolState.stopped.glyph == .dash && ToolState.stopped.role == .textMuted)
        #expect(ToolState.running.glyph == .spinner && ToolState.running.role == .accent)
        #expect(
            TodoStatus.pending.glyph == .todoPending && TodoStatus.pending.glyphRole == .textMuted)
        #expect(
            TodoStatus.inProgress.glyph == .todoProgress
                && TodoStatus.inProgress.glyphRole == .accent)
        #expect(TodoStatus.done.glyph == .check && TodoStatus.done.glyphRole == .success)
    }

    @Test("the spinner steps 45 degrees 8 times a second, 4 while reading or in low memory")
    func spinner() {
        #expect(Spinner.interval(look: Look(), reading: false) == 0.125)
        #expect(Spinner.interval(look: Look(), reading: true) == 0.25)
        #expect(Spinner.interval(look: Look(lowMemory: true), reading: false) == 0.25)
        let start = Date(timeIntervalSinceReferenceDate: 1000)
        #expect(Spinner.angle(at: start, interval: 0.125) == 0)
        #expect(Spinner.angle(at: start + 0.124, interval: 0.125) == 0)
        #expect(Spinner.angle(at: start + 0.125, interval: 0.125) == 45)
        #expect(Spinner.angle(at: start + 0.875, interval: 0.125) == 315)
        #expect(Spinner.angle(at: start + 1, interval: 0.125) == 0)
        #expect(Spinner.angle(at: start + 0.25, interval: 0.25) == 45)
        #expect(Spinner.descriptor == A11yDescriptor(.progressIndicator, "Working"))
    }

    /// The views under `view` of a type, depth first.
    private func find<T: NSView>(_ type: T.Type, in view: NSView) -> [T] {
        var out: [T] = []
        if let v = view as? T { out.append(v) }
        for sub in view.subviews { out += find(type, in: sub) }
        return out
    }

    private func host(_ view: some View, look: Look = Look()) -> (NSWindow, NSView) {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 40), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let hosting = NSHostingView(rootView: view.environment(\.look, look))
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        hosting.layoutSubtreeIfNeeded()
        return (window, hosting)
    }

    @Test("the working indicator glides by a layer animation, only while in a window (1.7 #11)")
    func workingIndicator() throws {
        let (window, hosting) = host(Spinner(.statusLine, isAnimating: true))
        defer { window.close() }
        let mark = try #require(find(WorkingMarkView.self, in: hosting).first)
        #expect(mark.bounds.width == 16)
        // Laid out to whole pixels: each edge may move half a pixel, a point at 1x (a CI
        // runner's display) and half a point at 2x.
        let pixel = 1 / (window.backingScaleFactor > 0 ? window.backingScaleFactor : 1)
        #expect(
            abs(mark.bounds.height - 16 * Brand.aspect) <= pixel,
            "\(mark.bounds.height) at \(window.backingScaleFactor)x")
        #expect(mark.isGliding)
        let glide = try #require(
            mark.lightLayer.animation(forKey: WorkingMarkView.key) as? CAKeyframeAnimation)
        #expect(glide.duration == 1.6)
        #expect(glide.repeatCount == .infinity)
        #expect(glide.keyTimes == [0, 0.5, 1])
        let points = (glide.values ?? []).compactMap { ($0 as? NSValue)?.pointValue }
        // Left end, the hole, the left end; along the lower bar's middle.
        #expect(points.count == 3)
        #expect(abs(points[1].x - Brand.hole.x * 16) < 0.01)
        #expect(abs(points[0].x - (1 - Brand.hole.x) * 16) < 0.01)
        #expect(points[0] == points[2])
        #expect(points.allSatisfy { abs($0.y - Brand.hole.y * 16) < 0.01 })
        // Both layers start together, so the hole and the light stay one.
        let bars = try #require(mark.barsLayer.animation(forKey: WorkingMarkView.key))
        #expect(bars.beginTime == glide.beginTime)

        // Out of the window: no animation is left.
        mark.removeFromSuperview()
        #expect(!mark.isGliding)
    }

    @Test("the working mark reads clearly: text-coloured bars, a larger light with a glow")
    func workingMarkStrength() throws {
        #expect(WorkingIndicator.barsRole == .text)
        for name in ["low-dark", "low-light"] {
            let palette = try #require(Palette.builtin[name])
            let glow = WorkingIndicator.glow(palette)
            #expect(glow.color == palette.layer(.glow).color)
            #expect(glow.alpha == min(1, palette.layer(.glow).alpha * 2), "\(name)")
            #expect(palette.rgb(WorkingIndicator.barsRole) != palette.rgb(.textMuted), "\(name)")
        }
        // The light is larger than the brand's hole, and its hole stays inside the lower bar.
        let w: CGFloat = 16
        let light = WorkingMarkView.lightRadius(width: w)
        #expect(light > Brand.holeRadius * w * 1.3)
        #expect(light * WorkingMarkView.holeScale < Brand.lower.height * w / 2)

        let (window, hosting) = host(
            Spinner(.statusLine, isAnimating: true), look: Look(palette: .lowLight))
        defer { window.close() }
        let mark = try #require(find(WorkingMarkView.self, in: hosting).first)
        #expect(mark.lightLayer.shadowOpacity >= 0.8)
        #expect(mark.lightLayer.shadowRadius > 1.5)
        #expect(mark.lightLayer.shadowPath != nil)
        #expect(mark.barsLayer.fillColor == Palette.lowLight.rgb(.text).cgColor)
    }

    @Test("the working mark glides after a first layout at zero width and after a re-attach")
    func workingMarkRestarts() throws {
        let window = TestWindow(
            contentRect: NSRect(x: 0, y: 0, width: 100, height: 40), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let container = try #require(window.contentView)
        let mark = WorkingMarkView(frame: .zero)
        container.addSubview(mark)
        mark.layoutSubtreeIfNeeded()
        #expect(!mark.isGliding)
        mark.setFrameSize(NSSize(width: 16, height: 16 * Brand.aspect))
        mark.layoutSubtreeIfNeeded()
        #expect(mark.isGliding)
        mark.removeFromSuperview()
        #expect(!mark.isGliding)
        container.addSubview(mark)
        #expect(mark.isGliding)
    }

    @Test("what runs turns in accent; reduced motion stills it; low memory slows it")
    func turningSpinners() throws {
        #expect(TurningSpinner.turns(Look()))
        #expect(!TurningSpinner.turns(Look(reduceMotion: true)))
        #expect(TurningSpinner.turns(Look(lowMemory: true)))
        #expect(TurningSpinner.stride(Look()) == 1)
        #expect(TurningSpinner.stride(Look(lowMemory: true)) == 2)
        var reduced = Look()
        reduced.motionSetting = .reduced
        #expect(!TurningSpinner.turns(reduced))
        var balanced = Look()
        balanced.motionSetting = .balanced
        #expect(TurningSpinner.turns(balanced))
        // A running sub-agent and a running step turn; waiting and ended ones do not.
        let turning: [AgentGlyph] = [.running, .spinner]
        for glyph in [AgentGlyph.queued, .running, .waiting, .done, .failed, .stopped, .spinner] {
            #expect(glyph.turns == turning.contains(glyph), "\(glyph)")
        }

        // A running tool's row steps on the shared clock while it is on screen.
        let (window, _) = host(StatusGlyph(tool: .running))
        defer { window.close() }
        #expect(SpinnerClock.shared.isTicking)
        let step = SpinnerClock.shared.step
        RunLoop.main.run(until: Date().addingTimeInterval(SpinnerClock.interval * 3))
        #expect(SpinnerClock.shared.step != step)
        #expect(SpinnerClock.interval == 0.125)
    }

    @Test("the spinner clock runs while a spinner is on screen and stops after the last")
    func spinnerClock() {
        let clock = SpinnerClock()
        #expect(!clock.isTicking)
        clock.join()
        clock.join()
        #expect(clock.isTicking && clock.users == 2)
        clock.leave()
        #expect(clock.isTicking)
        clock.leave()
        #expect(!clock.isTicking)
        clock.leave()
        #expect(clock.users == 0)
        #expect(clock.angle.truncatingRemainder(dividingBy: 45) == 0)
        #expect(clock.angle(stride: 2).truncatingRemainder(dividingBy: 45) == 0)
    }

    @Test("the light's phase runs from the hole mirrored at the left end to the hole")
    func workingPhase() {
        #expect(abs(WorkingIndicator.lightX(phase: 1) - Double(Brand.hole.x)) < 1e-9)
        #expect(abs(WorkingIndicator.lightX(phase: 0) - (1 - Double(Brand.hole.x))) < 1e-9)
        #expect(WorkingIndicator.steppedInterval == 0.25)
    }

    @Test("other spinners are not the indicator; in the reduced tier it is the stepped glyph")
    func stillSpinners() {
        #expect(Spinner(.statusLine, isAnimating: true).isWorkingIndicator)
        #expect(!Spinner(.row, isAnimating: true).isWorkingIndicator)
        #expect(!Spinner(.statusLine).isWorkingIndicator)
        let (window, hosting) = host(
            Spinner(.statusLine, isAnimating: true), look: Look(reduceMotion: true))
        defer { window.close() }
        #expect(find(WorkingMarkView.self, in: hosting).isEmpty)
        let (w2, h2) = host(Spinner(.row, isAnimating: true))
        defer { w2.close() }
        #expect(find(WorkingMarkView.self, in: h2).isEmpty)
    }

    @Test("a skeleton shimmers by a layer animation on the beat, and not in the reduced tier")
    func shimmer() throws {
        let (window, hosting) = host(Skeleton(delayed: false).frame(width: 180))
        defer { window.close() }
        let shimmer = try #require(find(ShimmerView.self, in: hosting).first)
        #expect(shimmer.isSweeping)
        let sweep = try #require(shimmer.band.animation(forKey: ShimmerView.key))
        #expect(sweep.duration == 1.4)
        let beats = sweep.beginTime / 1.4
        #expect(abs(beats - beats.rounded()) < 1e-6)
        shimmer.removeFromSuperview()
        #expect(!shimmer.isSweeping)

        let (w2, h2) = host(Skeleton(delayed: false), look: Look(reduceMotion: true))
        defer { w2.close() }
        #expect(find(ShimmerView.self, in: h2).isEmpty)
    }

    @Test("progress bars fill whole points, in the colour of their state")
    func progress() throws {
        #expect(ProgressBar.filledWidth(0.5, of: 160) == 80)
        #expect(ProgressBar.filledWidth(0.333, of: 100) == 33)
        #expect(ProgressBar.filledWidth(0.336, of: 100) == 34)
        #expect(ProgressBar.filledWidth(1.4, of: 100) == 100)
        #expect(ProgressBar.filledWidth(-1, of: 100) == 0)
        #expect(ProgressState.running.fill == .accent)
        #expect(ProgressState.paused.fill == .textMuted)
        #expect(ProgressState.failed.fill == .error)
        let size = try #require(
            renderedSize(ProgressBar("x", value: 0.5).frame(width: 100), Look()))
        #expect(size.height == 4)
        let thin = try #require(
            renderedSize(ProgressBar("x", value: 0.5, thin: true).frame(width: 100), Look()))
        #expect(thin.height == 2)
    }

    @Test("memory is written as the shared formatter writes it")
    func memory() {
        #expect(FitBar.memory(10_854) == "10.6 GB")
        #expect(FitBar.memory(16_384) == "16.0 GB")
        #expect(FitBar.memory(512) == "512 MB")
        #expect(FitBar.memory(410) == "410 MB")
        #expect(FitBar.memory(8090, of: 10_854) == "7.9 of 10.6 GB")
        #expect(FitBar.memory(412, of: 3482) == "412 MB of 3.4 GB")
    }

    @Test("fit-bar parts are round(part / budget * width) wide; over budget, they fill it")
    func fitBar() throws {
        let plan = MemoryPlan(weightsMb: 5530, kvCacheMb: 2150, computeMb: 410, budgetMb: 10_854)
        #expect(plan.totalMb == 8090 && plan.freeMb == 2764 && !plan.isOverBudget)
        let widths = FitBar.segmentWidths(plan, width: 420)
        #expect(widths == [214, 83, 16])
        for (w, part) in zip(widths, [5530.0, 2150, 410]) {
            #expect(w == CGFloat((part / 10_854 * 420).rounded()))
        }
        #expect(FitBar.total(plan) == "7.9 of 10.6 GB")
        #expect(FitBar.planText(plan, context: "64K") == "would use 7.9 of 10.6 GB at 64K context")
        let over = MemoryPlan(weightsMb: 8900, kvCacheMb: 2000, computeMb: 570, budgetMb: 10_854)
        #expect(over.isOverBudget)
        #expect(FitBar.segmentWidths(over, width: 100).reduce(0, +) >= 99)
        // 5.10's example says "0.6 GB more"; 7.9 writes amounts below 1 GB in whole MB.
        #expect(
            FitBar.total(over)
                == "needs 11.2 GB, 616 MB more than this computer has for models")
        #expect(FitBar.parts(plan).map(\.role) == [.accent, .text, .text])
        #expect(FitBar.parts(plan).map(\.opacity) == [1, 0.65, 0.5])
        #expect(FitBar.parts(plan, isLive: false).map(\.role) == [.text, .text, .text])
        let empty = MemoryPlan(weightsMb: 0, kvCacheMb: 0, computeMb: 0, budgetMb: 0)
        #expect(FitBar.segmentWidths(empty, width: 100) == [0, 0, 0])
        let full = try #require(renderedSize(FitBar(plan).frame(width: 420), Look()))
        #expect(full.height > 8)
        let thin = try #require(renderedSize(FitBar(plan, form: .plan).frame(width: 420), Look()))
        #expect(thin.height == 4)
    }
}
