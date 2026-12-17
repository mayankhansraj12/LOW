import AppKit
import LowModels
import QuartzCore
import SwiftUI

/// The launch animation (ui-spec 6.14, plan-frontier 2.5): the mark's 910 dots spiral in
/// from the chat pane's corners (the 2x map; `LaunchFlight`, the algorithm
/// `intro-vectors.json` pins) to its middle, beside the sidebar and the inspector rather
/// than in the window's, lock into the solid mark while the hole gives one ring pulse in `accent`, then mark and
/// wordmark dock into the sidebar's brand row on `gentle` while the interface fades in
/// beneath. The dock lands exactly on the brand row's lockup, as laid out in the window;
/// the row then shows its own beneath, and the overlay's copy fades out over it.
///
/// Every frame is Core Animation's: the overlay builds its layers and their animations
/// once, from the shared function sampled per dot, and the render server plays them at the
/// display's rate, so the app itself does no work per frame. A few one-shot timers remain:
/// the dock (whose target is measured then), the landing and the end; at the end the
/// overlay leaves the view tree with its layers, and nothing is left live. A key or a
/// click jumps to the docked state within 120 ms (and goes on to the app); a resize ends
/// it. The reduced tier is a 200 ms fade of the still mark; low-memory mode and
/// `--self-test` (but its `launch` case) leave it out (`LaunchIntro`).
public struct LaunchOverlay: View {
    let stage: LaunchStage
    let look: Look
    @SystemReduceMotion private var systemReduceMotion

    public init(stage: LaunchStage, look: Look) {
        self.stage = stage
        self.look = look
    }

    public var body: some View {
        if stage.shown {
            LaunchLayers(
                stage: stage, colors: LaunchColors(look),
                reduced: look.reducesMotion || systemReduceMotion
            )
            .ignoresSafeArea()
            .allowsHitTesting(false)
            .accessibilityHidden(true)
            .onChange(of: look.lowMemory) { _, low in
                // Low-memory mode, learnt from `hello`: nothing plays.
                if low { stage.skip() }
            }
        }
    }
}

/// Whether the launch plays, and what the self-test and the brand row need to know of it.
@MainActor @Observable public final class LaunchStage {
    /// The launch plays: the brand row hides its own lockup, which the overlay draws until
    /// it has landed on it.
    public private(set) var playing = false
    /// The overlay is in the view tree: while it plays, and for the hand-off after it.
    public private(set) var shown = false
    /// How long the last launch ran, from its first frame to its end, in milliseconds.
    @ObservationIgnored public private(set) var lastMs: Double?
    /// Told once a launch has played (or was skipped): the "once" record.
    @ObservationIgnored public var onPlayed: (@MainActor () -> Void)?
    /// The brand row's lockup in SwiftUI's global space: the window's content view's.
    @ObservationIgnored var dockFrame: CGRect?
    /// The detail column (below the toolbar, beside the sidebar) and the part of it the
    /// session's screen takes (beside the inspector), in SwiftUI's global space; see
    /// `paneFrame`.
    @ObservationIgnored var columnFrame: CGRect? {
        didSet { if columnFrame != oldValue { view?.recentre() } }
    }
    @ObservationIgnored var contentFrame: CGRect? {
        didSet { if contentFrame != oldValue { view?.recentre() } }
    }
    @ObservationIgnored weak var view: LaunchLayerView?
    @ObservationIgnored private var began: CFTimeInterval?
    @ObservationIgnored private var waiters: [CheckedContinuation<Void, Never>] = []
    /// Ends it even if its overlay never comes on screen (a hidden or minimised window),
    /// so the brand row always shows again.
    @ObservationIgnored private var fallback: Timer?

    public init() {}

    /// Play it (the app's first frame, or the self-test's `launch` case).
    public func start() {
        guard !playing else { return }
        lastMs = nil
        began = nil
        playing = true
        shown = true
        let limit = Double(Tokens.Motion.introMaxMs) / 1000 + LaunchStage.grace
        fallback = Timer.once(after: limit) { [weak self] in self?.skip() }
    }

    /// The chat pane, where the mark stands in the middle: the detail column's height and,
    /// while a session is on screen, its screen's width, so neither the sidebar nor the
    /// inspector moves the mark off the pane's centre. Nil until the column is laid out.
    var paneFrame: CGRect? {
        guard let column = columnFrame, column.width > 0, column.height > 0 else { return nil }
        guard let content = contentFrame, content.width > 0,
            content.minX >= column.minX - 0.5, content.maxX <= column.maxX + 0.5
        else { return column }
        return CGRect(x: content.minX, y: column.minY, width: content.width, height: column.height)
    }

    /// How long past `intro_max_ms` the fallback waits.
    static let grace = 1.0

    /// A key, a click, a resize, or low-memory mode: to the docked state at once.
    public func skip() {
        if let view {
            view.skip()
        } else {
            end()
            hide()
        }
    }

    /// Wait until it has ended.
    public func ended() async {
        guard playing else { return }
        await withCheckedContinuation { waiters.append($0) }
    }

    /// What it left running: its overlay still on screen, or still in the tree. 0 once
    /// ended.
    public var live: Int {
        (shown ? 1 : 0) + (view?.window != nil ? 1 : 0)
    }

    /// `LaunchStill`'s frames: the brand row hides its lockup as while the launch plays,
    /// with no overlay, no timer and no "once" record.
    func pose(playing: Bool) {
        self.playing = playing
    }

    func firstFrame() {
        if began == nil { began = CACurrentMediaTime() }
    }

    /// The lockup is in the brand row's place (or has faded): the row shows its own.
    func end() {
        guard playing else { return }
        if let began { lastMs = (CACurrentMediaTime() - began) * 1000 }
        playing = false
        onPlayed?()
        let waiting = waiters
        waiters.removeAll()
        for waiter in waiting { waiter.resume() }
    }

    /// The overlay's copy has faded out over the brand row's: the overlay leaves the tree.
    func hide() {
        end()
        fallback?.invalidate()
        fallback = nil
        shown = false
    }
}

/// The launch's phases (6.14), in seconds from its first frame.
enum LaunchTimeline {
    /// The dots spiral in.
    static let assemble = 1.10
    /// The radii grow until the gaps close; the matrix cross-fades to the vector mark.
    static let lockEnd = 1.35
    /// The cross-fade from the dots to the solid mark.
    static let crossfade = 0.20
    /// The dock on `gentle` (`LaunchDock`): it lands on the brand row this long after
    /// the lock.
    static let dock = 0.55
    /// Once it has landed, the brand row draws its own lockup beneath the overlay's, which
    /// fades out over it: after `handoffDelay` (a frame or two, for the row to draw), over
    /// `handoff`.
    static let handoffDelay = 0.03
    static let handoff = 0.12
    /// The interface fades in beneath while it docks.
    static let reveal = 0.30
    /// A key or a click: to the docked state in this long (at most 120 ms).
    static let skip = 0.10
    /// The reduced tier: a fade of the still mark.
    static var reduced: Double { Double(Tokens.LowMemory.launchFadeMs) / 1000 }
    /// From the first frame to the landing.
    static var total: Double { lockEnd + dock }
    /// From the first frame until the overlay leaves.
    static var whole: Double { total + handoffDelay + handoff }
    /// The mark is at most this wide.
    static let maxMarkWidth: CGFloat = 520
    /// Dot positions sampled per flight; the render server interpolates between them.
    static let samples = 40

    /// The dot pitch in a field: `min(w / 90, h / 40)`, the mark at most 520 wide.
    static func pitch(_ field: CGSize) -> CGFloat {
        let cols = CGFloat(Brand.dots2x.first?.count ?? 54)
        return max(1, min(field.width / 90, field.height / 40, maxMarkWidth / cols))
    }

    /// The flights of the 2x map's dots in a field, in dot space (one unit is `pitch`).
    static func flight(field: CGSize) -> LaunchFlight {
        let p = pitch(field)
        let w = Float(field.width / p)
        let h = Float(field.height / p)
        let centre = SIMD2(w / 2, h / 2)
        return LaunchFlight(
            targets: LaunchFlight.targets(Brand.dots2x, centre: centre), centre: centre,
            corners: [SIMD2(0, 0), SIMD2(w, 0), SIMD2(w, h), SIMD2(0, h)],
            assemble: Float(assemble))
    }
}

/// The dock's path: on `gentle` from rest, by the shared spring maths, landing exactly.
enum LaunchDock {
    /// How far the dock has gone `t` seconds in, 0 to 1 at `duration`. `gentle` has not
    /// quite settled by then (about 0.6 % over); that rest is taken up evenly along the
    /// way, so the dock ends on its target with no jump.
    static func progress(_ t: Double, duration: Double) -> Double {
        guard duration > 0 else { return 1 }
        let u = min(max(t / duration, 0), 1)
        let rest = 1 - spring(duration)
        return spring(u * duration) + rest * u * u * (3 - 2 * u)
    }

    /// The shared spring from 0 towards 1 after `t` seconds, never snapped.
    static func spring(_ t: Double) -> Double {
        var s = SpringState(at: 0)
        var left = t
        while left > 0 {
            let h = min(left, 1.0 / 120)
            _ = s.step(.gentle, to: 1, dt: h, distance: 0, speed: 0)
            left -= h
        }
        return s.x
    }

    /// The lockup's centre and scale `k` of the way from one to the other: the centre in a
    /// straight line, the scale in proportion, so it shrinks evenly.
    static func place(
        from: (centre: CGPoint, scale: CGFloat), to: (centre: CGPoint, scale: CGFloat), k: Double
    ) -> (centre: CGPoint, scale: CGFloat) {
        let k = CGFloat(k)
        let centre = CGPoint(
            x: from.centre.x + (to.centre.x - from.centre.x) * k,
            y: from.centre.y + (to.centre.y - from.centre.y) * k)
        let scale = exp(log(from.scale) + (log(to.scale) - log(from.scale)) * k)
        return (centre, scale)
    }
}

/// The colours the launch draws with, from the look in effect.
struct LaunchColors {
    var background: CGColor
    var dotFrom: CGColor
    var dotTo: CGColor
    var mark: CGColor
    var accent: CGColor

    init(_ look: Look) {
        let p = look.palette
        background = p.rgb(.background).cgColor
        dotFrom = p.rgb(.textDisabled).cgColor
        dotTo = p.rgb(.textStrong).cgColor
        mark = p.rgb(.textStrong).cgColor
        accent = p.rgb(.accent).cgColor
    }
}

/// The parts of the window the launch's mark is centred on (`LaunchStage.paneFrame`).
enum LaunchPanePart {
    /// The detail column: the chat area, below the toolbar.
    case column
    /// The session's screen in it, beside the inspector.
    case content
}

extension View {
    /// Tells the launch where this part of the chat pane is, while it is on screen.
    func launchPane(_ part: LaunchPanePart) -> some View {
        modifier(LaunchPaneReporter(part: part))
    }
}

private struct LaunchPaneReporter: ViewModifier {
    let part: LaunchPanePart
    @Environment(LaunchStage.self) private var launch: LaunchStage?

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) {
                $0.frame(in: .global)
            } action: {
                set($0)
            }
            .onDisappear { set(nil) }
    }

    private func set(_ frame: CGRect?) {
        switch part {
        case .column: launch?.columnFrame = frame
        case .content: launch?.contentFrame = frame
        }
    }
}

/// The mark and the wordmark side by side, as the brand row and the launch draw them: in
/// the mark's unit, from the mark's left edge to the w's right, from the l's top to the
/// wordmark's foot.
enum BrandLockup {
    static let box = CGRect(
        x: 0, y: Brand.wordmarkBox.minY, width: Brand.wordmarkBox.maxX,
        height: Brand.wordmarkBox.height)

    /// The lockup's size for a mark `markWidth` wide.
    static func size(markWidth: CGFloat) -> CGSize {
        CGSize(width: box.width * markWidth, height: box.height * markWidth)
    }

    /// The scale and the origin of the mark's unit in `rect`, the lockup's frame.
    static func unit(in rect: CGRect) -> (scale: CGFloat, origin: CGPoint) {
        let s = rect.width / box.width
        return (s, CGPoint(x: rect.minX - box.minX * s, y: rect.minY - box.minY * s))
    }

    static func mark(in rect: CGRect) -> Path {
        let (s, origin) = unit(in: rect)
        var p = Path()
        for (bar, radius) in [(Brand.upper, Brand.upperRadius), (Brand.lower, Brand.lowerRadius)] {
            p.addRoundedRect(
                in: Brand.place(bar, origin, s),
                cornerSize: CGSize(width: radius * s, height: radius * s))
        }
        p.addEllipse(in: hole(in: rect))
        return p
    }

    static func wordmark(in rect: CGRect) -> Path {
        let (s, origin) = unit(in: rect)
        var p = Path()
        p.addRect(Brand.place(Brand.wordmarkL, origin, s))
        p.addEllipse(in: Brand.place(Brand.wordmarkOOuter, origin, s))
        p.addEllipse(in: Brand.place(Brand.wordmarkOInner, origin, s))
        p.addLines(Brand.wordmarkW.map { CGPoint(x: origin.x + $0.x * s, y: origin.y + $0.y * s) })
        p.closeSubpath()
        return p
    }

    /// The hole through the lower bar: the status light.
    static func hole(in rect: CGRect) -> CGRect {
        let (s, origin) = unit(in: rect)
        let r = Brand.holeRadius
        return Brand.place(
            CGRect(x: Brand.hole.x - r, y: Brand.hole.y - r, width: 2 * r, height: 2 * r), origin, s
        )
    }

    /// The mark's own rect inside the lockup's.
    static func markRect(in rect: CGRect) -> CGRect {
        let (s, origin) = unit(in: rect)
        return CGRect(x: origin.x, y: origin.y, width: s, height: Brand.aspect * s)
    }
}

/// The mark and the wordmark, filled even-odd.
struct BrandLockupShape: Shape {
    func path(in rect: CGRect) -> Path {
        var p = BrandLockup.mark(in: rect)
        p.addPath(BrandLockup.wordmark(in: rect))
        return p
    }
}

/// The overlay's layer-backed view.
struct LaunchLayers: NSViewRepresentable {
    let stage: LaunchStage
    let colors: LaunchColors
    let reduced: Bool

    func makeNSView(context: Context) -> LaunchLayerView {
        let view = LaunchLayerView(stage: stage, colors: colors, reduced: reduced)
        stage.view = view
        return view
    }

    func updateNSView(_ view: LaunchLayerView, context: Context) {}

    static func dismantleNSView(_ view: LaunchLayerView, coordinator: ()) {
        view.tearDown()
    }
}

/// Builds the launch's layers on its first layout and hands them to the render server.
final class LaunchLayerView: NSView {
    private let stage: LaunchStage
    private let colors: LaunchColors
    private let reduced: Bool
    private let background = CALayer()
    private let dots = CALayer()
    private let lockup = CALayer()
    /// The wordmark: it types in beside the mark as the lockup docks, as the terminal's does.
    private let word = CAShapeLayer()
    private var built: CGSize?
    private var t0: CFTimeInterval = 0
    private var timers: [Timer] = []
    private var monitor: Any?
    private var finished = false
    /// The dock has begun: a skip only hurries it.
    private var docking = false
    /// Where the mark stands in the middle, and its width there.
    private var lockupFrame = CGRect.zero
    /// The mark's centre in the lockup, from the lockup's corner.
    private var markOffset = CGPoint.zero
    /// Where the lockup landed, in this view's coordinates: the brand row's lockup.
    private(set) var landed: CGRect?
    /// Where the lockup is on screen now, in this view's coordinates.
    var lockupOnScreen: CGRect { (lockup.presentation() ?? lockup).frame }

    init(stage: LaunchStage, colors: LaunchColors, reduced: Bool) {
        self.stage = stage
        self.colors = colors
        self.reduced = reduced
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        setAccessibilityElement(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    /// Clicks go on to the app beneath; the monitor sees them first.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func layout() {
        super.layout()
        guard bounds.width > 0, bounds.height > 0 else { return }
        if let built {
            if built != bounds.size { skip() }
            return
        }
        built = bounds.size
        build()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { tearDown() }
    }

    // MARK: Building

    private func build() {
        guard let root = layer else { return }
        let scale = window?.backingScaleFactor ?? 2
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        background.frame = bounds
        background.backgroundColor = colors.background
        root.addSublayer(background)
        // The field covers the window; the dots and the mark are the chat pane's.
        let field = paneRect() ?? bounds
        dots.frame = field
        root.addSublayer(dots)
        let p = LaunchTimeline.pitch(field.size)
        let markWidth = p * CGFloat(Brand.dots2x.first?.count ?? 54)
        let size = BrandLockup.size(markWidth: markWidth)
        // The mark (not the lockup) stands in the middle.
        markOffset = LaunchLayerView.markOffset(markWidth: markWidth)
        lockupFrame = CGRect(
            x: field.midX - markOffset.x, y: field.midY - markOffset.y, width: size.width,
            height: size.height)
        lockup.frame = lockupFrame
        root.addSublayer(lockup)
        t0 = root.convertTime(CACurrentMediaTime(), from: nil)
        stage.firstFrame()
        if reduced {
            buildReduced(scale: scale)
        } else {
            buildFull(pitch: p, scale: scale)
        }
        CATransaction.commit()
        monitor = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown]
        ) { [weak self] event in
            MainActor.assumeIsolated { self?.skip() }
            return event
        }
    }

    /// The mark and the wordmark as shape layers in the lockup. With `fadeInAt`, the mark
    /// fades in then and the wordmark waits for the dock.
    private func addMark(scale: CGFloat, fadeInAt: Double?) {
        let local = CGRect(origin: .zero, size: lockupFrame.size)
        let mark = CAShapeLayer()
        for (shape, path) in [
            (mark, BrandLockup.mark(in: local)), (word, BrandLockup.wordmark(in: local)),
        ] {
            shape.frame = local
            shape.contentsScale = scale
            shape.path = path.cgPath
            shape.fillRule = .evenOdd
            shape.fillColor = colors.mark
            lockup.addSublayer(shape)
        }
        guard let at = fadeInAt else { return }
        word.opacity = 0
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0
        fade.toValue = 1
        fade.beginTime = t0 + at
        fade.duration = LaunchTimeline.crossfade
        fade.fillMode = .backwards
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        mark.add(fade, forKey: "in")
    }

    private func buildReduced(scale: CGFloat) {
        addMark(scale: scale, fadeInAt: nil)
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        fade.beginTime = t0
        fade.duration = LaunchTimeline.reduced
        layer?.opacity = 0
        layer?.add(fade, forKey: "out")
        after(LaunchTimeline.reduced) { [weak self] in self?.finish() }
    }

    private func buildFull(pitch p: CGFloat, scale: CGFloat) {
        let flight = LaunchTimeline.flight(field: dots.bounds.size)
        let lockEnd = LaunchTimeline.lockEnd
        let assemble = LaunchTimeline.assemble
        let travel = Double(flight.travelTime)
        let radius = 0.36 * p
        // The radius at which the dots touch along the diagonal: the gaps close.
        let closed = (0.5 * sqrt(2)) * p / radius
        let fadeAt = lockEnd - LaunchTimeline.crossfade
        for i in flight.dots.indices {
            let delay = Double(flight.delay(i))
            let dot = CALayer()
            dot.bounds = CGRect(x: 0, y: 0, width: 2 * radius, height: 2 * radius)
            dot.cornerRadius = radius
            dot.backgroundColor = colors.dotTo
            let target = flight.dots[i].target
            dot.position = CGPoint(x: CGFloat(target.x) * p, y: CGFloat(target.y) * p)
            // Its model state is the end: faded into the solid mark.
            dot.opacity = 0
            let k = LaunchTimeline.samples
            var times: [NSNumber] = [0]
            var values: [NSValue] = []
            let start = flight.position(i, tau: 0)
            values.append(NSValue(point: CGPoint(x: CGFloat(start.x) * p, y: CGFloat(start.y) * p)))
            for s in 0...k {
                let tau = Float(s) / Float(k)
                let at = flight.position(i, tau: tau)
                times.append(NSNumber(value: (delay + Double(tau) * travel) / lockEnd))
                values.append(NSValue(point: CGPoint(x: CGFloat(at.x) * p, y: CGFloat(at.y) * p)))
            }
            times.append(1)
            values.append(values[values.count - 1])
            let move = CAKeyframeAnimation(keyPath: "position")
            move.values = values
            move.keyTimes = times
            move.calculationMode = .linear

            let landed = (delay + travel) / lockEnd
            let leaves = delay / lockEnd
            let opacity = CAKeyframeAnimation(keyPath: "opacity")
            opacity.values = [0, 0, 1, 1, 0]
            opacity.keyTimes = [0, leaves, (delay + 0.4 * travel) / lockEnd, fadeAt / lockEnd, 1]
                .map { NSNumber(value: $0) }

            let grow = CAKeyframeAnimation(keyPath: "transform.scale")
            grow.values = [0.4, 0.4, 1, 1, closed, closed]
            grow.keyTimes = [
                0, leaves, landed, assemble / lockEnd, (assemble + 0.15) / lockEnd, 1,
            ].map { NSNumber(value: $0) }
            grow.timingFunctions = [
                .init(name: .linear), .init(name: .easeOut), .init(name: .linear),
                .init(name: .easeInEaseOut), .init(name: .linear),
            ]

            let ink = CAKeyframeAnimation(keyPath: "backgroundColor")
            ink.values = [colors.dotFrom, colors.dotFrom, colors.dotTo, colors.dotTo]
            ink.keyTimes = [0, leaves, landed, 1].map { NSNumber(value: $0) }

            let group = CAAnimationGroup()
            group.animations = [move, opacity, grow, ink]
            group.duration = lockEnd
            group.beginTime = t0
            group.fillMode = .backwards
            dot.add(group, forKey: "flight")
            dots.addSublayer(dot)
        }
        addMark(scale: scale, fadeInAt: fadeAt)
        addPulse(scale: scale, at: assemble + 0.02)
        after(lockEnd) { [weak self] in self?.dock(over: LaunchTimeline.dock) }
    }

    /// The hole's one ring pulse in `accent`.
    private func addPulse(scale: CGFloat, at: Double) {
        let hole = BrandLockup.hole(in: CGRect(origin: .zero, size: lockupFrame.size))
        let ring = CAShapeLayer()
        ring.contentsScale = scale
        ring.bounds = CGRect(origin: .zero, size: hole.size)
        ring.position = CGPoint(x: hole.midX, y: hole.midY)
        ring.path = CGPath(ellipseIn: ring.bounds, transform: nil)
        ring.fillColor = nil
        ring.strokeColor = colors.accent
        ring.lineWidth = max(1, hole.width * 0.16)
        ring.opacity = 0
        let grow = CABasicAnimation(keyPath: "transform.scale")
        grow.fromValue = 1
        grow.toValue = 2.6
        let fade = CAKeyframeAnimation(keyPath: "opacity")
        fade.values = [0, 1, 0]
        fade.keyTimes = [0, 0.2, 1]
        let pulse = CAAnimationGroup()
        pulse.animations = [grow, fade]
        pulse.beginTime = t0 + at
        pulse.duration = Double(Tokens.Motion.pulseMs) / 1000 + 0.1
        pulse.timingFunction = CAMediaTimingFunction(name: .easeOut)
        ring.add(pulse, forKey: "pulse")
        lockup.addSublayer(ring)
    }

    // MARK: Docking and the end

    /// Mark and wordmark move and scale onto the brand row's lockup on `gentle`, and the
    /// interface fades in beneath; with no brand row on screen (the sidebar is closed), the
    /// lockup fades where it is. Then the hand-off: the row shows its own lockup, under the
    /// overlay's, which fades out.
    private func dock(over duration: Double) {
        guard !finished else { return }
        docking = true
        let now = layer?.convertTime(CACurrentMediaTime(), from: nil) ?? CACurrentMediaTime()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        dots.removeAllAnimations()
        dots.removeFromSuperlayer()
        // "low" types in beside the mark as it moves (the mark alone fills the middle).
        let type = CABasicAnimation(keyPath: "opacity")
        type.fromValue = word.presentation()?.opacity ?? 0
        type.toValue = 1
        type.beginTime = now
        type.duration = min(duration, LaunchTimeline.reveal)
        type.timingFunction = CAMediaTimingFunction(name: .easeIn)
        word.removeAllAnimations()
        word.opacity = 1
        word.add(type, forKey: "type")
        let from = lockup.presentation() ?? lockup
        let fromCentre = from.position
        let fromScale = (from.value(forKeyPath: "transform.scale") as? NSNumber)?.doubleValue ?? 1
        lockup.removeAllAnimations()
        if let target = dockRect() {
            let to = (
                centre: CGPoint(x: target.midX, y: target.midY),
                scale: target.width / lockupFrame.width
            )
            let k = LaunchTimeline.samples
            var centres: [NSValue] = []
            var scales: [NSNumber] = []
            var times: [NSNumber] = []
            for s in 0...k {
                let u = Double(s) / Double(k)
                let p = LaunchDock.place(
                    from: (fromCentre, CGFloat(fromScale)), to: to,
                    k: LaunchDock.progress(u * duration, duration: duration))
                centres.append(NSValue(point: p.centre))
                scales.append(NSNumber(value: Double(p.scale)))
                times.append(NSNumber(value: u))
            }
            let move = CAKeyframeAnimation(keyPath: "position")
            move.values = centres
            let scale = CAKeyframeAnimation(keyPath: "transform.scale")
            scale.values = scales
            for a in [move, scale] {
                a.keyTimes = times
                a.calculationMode = .linear
                a.duration = duration
                a.beginTime = now
                a.fillMode = .backwards
            }
            // The model is the end: exactly the brand row's lockup.
            lockup.position = to.centre
            lockup.setValue(to.scale, forKeyPath: "transform.scale")
            lockup.add(move, forKey: "dock")
            lockup.add(scale, forKey: "scale")
            landed = lockup.frame
        } else {
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = lockup.presentation()?.opacity ?? 1
            fade.toValue = 0
            fade.beginTime = now
            fade.duration = min(duration, LaunchTimeline.reveal)
            lockup.opacity = 0
            lockup.add(fade, forKey: "out")
            landed = nil
        }
        let reveal = CABasicAnimation(keyPath: "opacity")
        reveal.fromValue = background.presentation()?.opacity ?? 1
        reveal.toValue = 0
        reveal.beginTime = now
        reveal.duration = min(duration, LaunchTimeline.reveal)
        reveal.timingFunction = CAMediaTimingFunction(name: .easeOut)
        background.opacity = 0
        background.add(reveal, forKey: "reveal")
        CATransaction.commit()
        // From now, not from the first frame: a late timer only shifts the landing.
        timers.append(Timer.once(after: duration) { [weak self] in self?.land() })
    }

    /// The lockup is on the brand row's: the row draws its own beneath it, and the
    /// overlay's copy fades out over it, then the overlay leaves.
    private func land() {
        guard !finished else { return }
        stage.end()
        guard landed != nil else {
            finish()
            return
        }
        let now = layer?.convertTime(CACurrentMediaTime(), from: nil) ?? CACurrentMediaTime()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 1
        fade.toValue = 0
        fade.beginTime = now + LaunchTimeline.handoffDelay
        fade.duration = LaunchTimeline.handoff
        fade.fillMode = .backwards
        lockup.opacity = 0
        lockup.add(fade, forKey: "handoff")
        CATransaction.commit()
        let left = LaunchTimeline.handoffDelay + LaunchTimeline.handoff
        timers.append(Timer.once(after: left) { [weak self] in self?.finish() })
    }

    /// The mark's centre in a lockup whose mark is `markWidth` wide, from its corner.
    static func markOffset(markWidth: CGFloat) -> CGPoint {
        CGPoint(x: markWidth / 2, y: (-BrandLockup.box.minY + Brand.aspect / 2) * markWidth)
    }

    /// The mark's centre in this view's coordinates, where it stands before the dock.
    var markCentre: CGPoint {
        CGPoint(x: lockupFrame.minX + markOffset.x, y: lockupFrame.minY + markOffset.y)
    }

    /// The chat pane in this view's coordinates (`LaunchStage.paneFrame`), the part of it
    /// inside the overlay; nil before the pane is laid out.
    func paneRect() -> CGRect? {
        guard let pane = stage.paneFrame, let host = window?.contentView else { return nil }
        let rect = convert(pane, from: host).intersection(bounds)
        return rect.isNull || rect.width < 1 || rect.height < 1 ? nil : rect
    }

    /// The chat pane moved or was laid out after the overlay (the sidebar or the inspector
    /// came in): the dots and the mark move to its middle, until the dock.
    func recentre() {
        guard built != nil, !docking, !finished, let field = paneRect() else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        dots.position = CGPoint(x: field.midX, y: field.midY)
        lockupFrame.origin = CGPoint(x: field.midX - markOffset.x, y: field.midY - markOffset.y)
        lockup.frame = lockupFrame
        CATransaction.commit()
    }

    /// The brand row's lockup in this view's coordinates, if it is on screen in this
    /// window. SwiftUI's global space is the window's content view's (the title bar and
    /// toolbar included), so AppKit converts it, whatever the safe areas and the sidebar's
    /// width; a rect outside the overlay (a closed sidebar) is none.
    func dockRect() -> CGRect? {
        guard let dock = stage.dockFrame, dock.width > 0, let host = window?.contentView else {
            return nil
        }
        let rect = convert(dock, from: host)
        return bounds.insetBy(dx: -0.5, dy: -0.5).contains(rect) ? rect : nil
    }

    /// A key, a click or a resize: to the docked state in `skip` (100 ms), then the end.
    func skip() {
        guard !finished, built != nil else {
            if built == nil { finish() }
            return
        }
        if reduced {
            cancelTimers()
            finish()
            return
        }
        // Already landed: the hand-off is under way and ends on its own.
        if docking && !stage.playing { return }
        cancelTimers()
        dock(over: LaunchTimeline.skip)
    }

    private func finish() {
        guard !finished else { return }
        finished = true
        cancelTimers()
        removeMonitor()
        stage.hide()
    }

    /// Runs `body` once, `seconds` after the first frame was built: a timer, not frames.
    private func after(_ seconds: Double, _ body: @escaping @MainActor () -> Void) {
        let elapsed = (layer?.convertTime(CACurrentMediaTime(), from: nil) ?? t0) - t0
        timers.append(Timer.once(after: max(0, seconds - elapsed), body))
    }

    private func cancelTimers() {
        for timer in timers { timer.invalidate() }
        timers.removeAll()
    }

    private func removeMonitor() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = nil
    }

    /// Out of the view tree: nothing may be left running.
    func tearDown() {
        cancelTimers()
        removeMonitor()
        layer?.sublayers?.forEach { $0.removeAllAnimations() }
        if !finished {
            finished = true
            stage.hide()
        }
    }
}

extension Timer {
    /// A one-shot timer on the main run loop in its common modes, so it fires while the run
    /// loop runs nested (a menu tracking, a modal session) as well as at rest.
    @MainActor static func once(after seconds: Double, _ body: @escaping @MainActor () -> Void)
        -> Timer
    {
        let timer = Timer(timeInterval: seconds, repeats: false) { _ in
            MainActor.assumeIsolated { body() }
        }
        RunLoop.main.add(timer, forMode: .common)
        return timer
    }
}
