import AppKit
import LowModels
import QuartzCore
import SwiftUI

/// The launch animation (ui-spec 6.14, plan-frontier 2.5): the mark's 910 dots spiral in
/// from the corners (the 2x map; `LaunchFlight`, the algorithm `intro-vectors.json` pins),
/// lock into the solid mark while the hole gives one ring pulse in `accent`, then mark and
/// wordmark dock into the sidebar's brand row on `gentle` while the interface fades in
/// beneath.
///
/// Every frame is Core Animation's: the overlay builds its layers and their animations
/// once, from the shared function sampled per dot, and the render server plays them at the
/// display's rate, so the app itself does no work per frame. Two one-shot timers remain,
/// the dock (whose target is measured then) and the end; at the end the overlay leaves the
/// view tree with its layers, and nothing is left live. A key or a click jumps to the
/// docked state within 120 ms (and goes on to the app); a resize ends it. The reduced tier
/// is a 200 ms fade of the still mark; low-memory mode and `--self-test` (but its `launch`
/// case) leave it out (`LaunchIntro`).
public struct LaunchOverlay: View {
    let stage: LaunchStage
    let look: Look
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    public init(stage: LaunchStage, look: Look) {
        self.stage = stage
        self.look = look
    }

    public var body: some View {
        if stage.playing {
            LaunchLayers(
                stage: stage, colors: LaunchColors(look),
                reduced: look.reducesMotion || systemReduceMotion
            )
            .ignoresSafeArea()
            .onGeometryChange(for: CGRect.self) {
                $0.frame(in: .global)
            } action: {
                stage.overlayFrame = $0
            }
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
    /// The overlay is up: the brand row hides its own mark, which the overlay docks onto.
    public private(set) var playing = false
    /// How long the last launch ran, from its first frame to its end, in milliseconds.
    @ObservationIgnored public private(set) var lastMs: Double?
    /// Told once a launch has played (or was skipped): the "once" record.
    @ObservationIgnored public var onPlayed: (@MainActor () -> Void)?
    /// The brand row's lockup, and the overlay, in the window's SwiftUI space.
    @ObservationIgnored var dockFrame: CGRect?
    @ObservationIgnored var overlayFrame: CGRect?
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
        let limit = Double(Tokens.Motion.introMaxMs) / 1000 + LaunchStage.grace
        fallback = Timer.once(after: limit) { [weak self] in self?.skip() }
    }

    /// How long past `intro_max_ms` the fallback waits.
    static let grace = 1.0

    /// A key, a click, a resize, or low-memory mode: to the docked state at once.
    public func skip() {
        if let view { view.skip() } else { end() }
    }

    /// Wait until it has ended.
    public func ended() async {
        guard playing else { return }
        await withCheckedContinuation { waiters.append($0) }
    }

    /// What it left running: its overlay still on screen, or still playing. 0 once ended.
    public var live: Int {
        (playing ? 1 : 0) + (view?.window != nil ? 1 : 0)
    }

    /// The brand row's lockup in the overlay's coordinates, if both are laid out.
    var dockTarget: CGRect? {
        guard let dock = dockFrame, let overlay = overlayFrame, dock.width > 0 else { return nil }
        return dock.offsetBy(dx: -overlay.minX, dy: -overlay.minY)
    }

    func firstFrame() {
        if began == nil { began = CACurrentMediaTime() }
    }

    func end() {
        guard playing else { return }
        fallback?.invalidate()
        fallback = nil
        if let began { lastMs = (CACurrentMediaTime() - began) * 1000 }
        playing = false
        onPlayed?()
        let waiting = waiters
        waiters.removeAll()
        for waiter in waiting { waiter.resume() }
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
    /// The dock on `gentle`: by the shared spring maths it has settled (within half a
    /// point in a hundred) after this long.
    static let dock = 0.55
    /// The interface fades in beneath while it docks.
    static let reveal = 0.30
    /// A key or a click: to the docked state in this long (at most 120 ms).
    static let skip = 0.10
    /// The reduced tier: a fade of the still mark.
    static var reduced: Double { Double(Tokens.LowMemory.launchFadeMs) / 1000 }
    /// From the first frame to the end.
    static var total: Double { lockEnd + dock }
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
    /// Where the mark stands in the middle, and its width there.
    private var lockupFrame = CGRect.zero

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
        dots.frame = bounds
        root.addSublayer(dots)
        let p = LaunchTimeline.pitch(bounds.size)
        let markWidth = p * CGFloat(Brand.dots2x.first?.count ?? 54)
        let size = BrandLockup.size(markWidth: markWidth)
        // The mark (not the lockup) stands in the middle.
        let markCentre = CGPoint(
            x: markWidth / 2, y: (-BrandLockup.box.minY + Brand.aspect / 2) * markWidth)
        lockupFrame = CGRect(
            x: bounds.midX - markCentre.x, y: bounds.midY - markCentre.y, width: size.width,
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
        let flight = LaunchTimeline.flight(field: bounds.size)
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
        after(LaunchTimeline.total) { [weak self] in self?.finish() }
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
    /// lockup fades where it is.
    private func dock(over duration: Double) {
        guard !finished else { return }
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
        let fromPosition = from.position
        let fromScale = (from.value(forKeyPath: "transform.scale") as? NSNumber)?.doubleValue ?? 1
        lockup.removeAllAnimations()
        let spring = MotionSpring.gentle
        let omega = 2 * Double.pi / spring.response
        func springy(_ path: String, from: Any, to: Any) -> CAAnimation {
            if duration <= LaunchTimeline.skip {
                let a = CABasicAnimation(keyPath: path)
                a.fromValue = from
                a.toValue = to
                a.duration = duration
                a.timingFunction = CAMediaTimingFunction(name: .easeOut)
                a.beginTime = now
                a.fillMode = .backwards
                return a
            }
            let a = CASpringAnimation(keyPath: path)
            a.mass = 1
            a.stiffness = omega * omega
            a.damping = 2 * spring.dampingFraction * omega
            a.fromValue = from
            a.toValue = to
            a.duration = duration
            a.beginTime = now
            a.fillMode = .backwards
            return a
        }
        if let target = stage.dockTarget {
            let toPosition = CGPoint(x: target.midX, y: target.midY)
            let toScale = target.width / lockupFrame.width
            lockup.position = toPosition
            lockup.setValue(toScale, forKeyPath: "transform.scale")
            lockup.add(
                springy(
                    "position", from: NSValue(point: fromPosition), to: NSValue(point: toPosition)),
                forKey: "dock")
            lockup.add(springy("transform.scale", from: fromScale, to: toScale), forKey: "scale")
        } else {
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = lockup.presentation()?.opacity ?? 1
            fade.toValue = 0
            fade.beginTime = now
            fade.duration = min(duration, LaunchTimeline.reveal)
            lockup.opacity = 0
            lockup.add(fade, forKey: "out")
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
    }

    /// A key, a click or a resize: to the docked state in `skip` (100 ms), then the end.
    func skip() {
        guard !finished, built != nil else {
            if built == nil { finish() }
            return
        }
        cancelTimers()
        if reduced {
            finish()
            return
        }
        dock(over: LaunchTimeline.skip)
        after(LaunchTimeline.skip) { [weak self] in self?.finish() }
    }

    private func finish() {
        guard !finished else { return }
        finished = true
        cancelTimers()
        removeMonitor()
        stage.end()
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
            stage.end()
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
