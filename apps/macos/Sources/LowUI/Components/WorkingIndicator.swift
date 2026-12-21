import AppKit
import SwiftUI

/// The working indicator (ui-spec 5.9, 3.8; plan-frontier 1.7 #11): the mark at 16 pt, its
/// bars in `text`, and its light on the lower bar, gliding from the hole mirrored at the
/// left end to the hole and back every `working_ms` (1.6 s) on `in_out`: the light in
/// `accent` set in a ring of `background` cut out of the bar, on a `glow` halo 2.4 times its
/// radius, with a trail in `accent` at 0.45 from where it was `working_trail_ms` (200 ms)
/// before. Phase 0 is the left end, phase 1 the hole (`low_view::motion::working_light`).
///
/// It is the one ambient indicator. `CAKeyframeAnimation`s on `CALayer`s run it, so the
/// render server draws every frame and the app applies no updates: SwiftUI's body is not
/// evaluated while it glides. The animations are added when the view enters a window and
/// removed when it leaves, so they exist only while a turn runs on screen. When the user
/// asked for reduced motion it is still, the light at the hole; in low-memory mode it is
/// the `spinner` glyph at 14 in `accent`, stepping 45 degrees 4 times a second.
public struct WorkingIndicator: View {
    @Environment(\.look) private var look

    public init() {}

    /// The mark's width (5.9): 16 pt.
    public static let width: CGFloat = 16

    /// What the indicator is in a look.
    enum Form: Equatable {
        /// The mark, its light gliding.
        case gliding
        /// The mark, its light at the hole: the user asked for reduced motion.
        case still
        /// The stepped spinner glyph: low-memory mode.
        case stepped
    }

    static func form(_ look: Look) -> Form {
        if look.marksStill { return .still }
        return look.lowMemory ? .stepped : .gliding
    }

    public var body: some View {
        switch WorkingIndicator.form(look) {
        case .stepped:
            SteppedSpinner(interval: WorkingIndicator.steppedInterval)
        case let form:
            WorkingMark(
                colors: WorkingMarkView.Colors(
                    bars: look.palette.rgb(WorkingIndicator.barsRole),
                    light: look.palette.rgb(.accent), ring: look.palette.rgb(.background),
                    glow: look.palette.layer(.glow)),
                moving: form == .gliding
            )
            .frame(
                width: look.scaled(WorkingIndicator.width),
                height: look.scaled(WorkingIndicator.width) * Brand.aspect)
        }
    }

    /// The bars' colour: `text`, so the mark reads at a glance in every theme.
    public static let barsRole = ColorRole.text

    /// Seconds between the stepped glyph's steps: `spinner_fps_reading` (4) a second.
    public static var steppedInterval: TimeInterval {
        1 / Double(Tokens.LowMemory.spinnerFps)
    }

    /// The light's centre along the lower bar at a phase, in the mark's unit: 0 is the
    /// left end (the hole mirrored), 1 is the hole.
    public nonisolated static func lightX(phase: Double) -> Double {
        let home = Double(Brand.hole.x)
        let left = Double(Brand.lower.minX) + (Double(Brand.lower.maxX) - home)
        return left + (home - left) * phase
    }

    /// Where the light is `t` seconds into a glide: 0 at the left end to 1 at the hole and
    /// back, `in_out` each way over `working_ms` (`low_view::motion::working_phase`).
    public nonisolated static func phase(at t: Double) -> Double {
        let period = Double(Tokens.Motion.workingMs) / 1000
        var x = t.truncatingRemainder(dividingBy: period)
        if x < 0 { x += period }
        let p = x / period * 2
        return inOut(p <= 1 ? p : 2 - p)
    }

    /// The `in_out` curve at `x`: the cubic Bézier through (0, 0), its two control points
    /// and (1, 1), solved for `x`.
    nonisolated static func inOut(_ x: Double) -> Double {
        let e = Tokens.Motion.Easing.inOut
        let (x1, y1, x2, y2) = (e[0], e[1], e[2], e[3])
        func bezier(_ t: Double, _ a: Double, _ b: Double) -> Double {
            let u = 1 - t
            return 3 * u * u * t * a + 3 * u * t * t * b + t * t * t
        }
        let target = min(max(x, 0), 1)
        var lo = 0.0
        var hi = 1.0
        for _ in 0..<40 {
            let mid = (lo + hi) / 2
            if bezier(mid, x1, x2) < target { lo = mid } else { hi = mid }
        }
        return bezier((lo + hi) / 2, y1, y2)
    }
}

/// The stepped glyph of low-memory mode: the `spinner` glyph at 14 in `accent`, a whole
/// step of 45 degrees each `interval`, with no interpolation.
struct SteppedSpinner: View {
    let interval: TimeInterval
    @Environment(\.look) private var look

    var body: some View {
        TimelineView(.periodic(from: .now, by: interval)) { context in
            LowGlyph(.spinner, size: .statusLine)
                .foregroundStyle(look.color(.accent))
                .rotationEffect(.degrees(Spinner.angle(at: context.date, interval: interval)))
        }
    }
}

/// The layers of the mark, in an `NSView` the render server animates.
struct WorkingMark: NSViewRepresentable {
    let colors: WorkingMarkView.Colors
    let moving: Bool

    func makeNSView(context: Context) -> WorkingMarkView {
        let view = WorkingMarkView()
        view.colors = colors
        view.moving = moving
        return view
    }

    func updateNSView(_ view: WorkingMarkView, context: Context) {
        view.colors = colors
        view.moving = moving
    }
}

/// The mark's bars, and on the lower bar the light: its halo, its trail, the ring of the
/// background around it and the light itself, drawn in that order. Only colours and
/// whether it moves change from SwiftUI; the glide is keyframe animations of the light's
/// position and the trail's span, sampled from the same curve and added with one begin
/// time so they stay together.
final class WorkingMarkView: NSView {
    /// The colours of the mark's parts.
    struct Colors: Equatable {
        var bars: Rgb
        var light: Rgb
        /// The ring around the light: the background the mark sits on.
        var ring: Rgb
        var glow: Layer
    }

    /// The animations' key on every layer.
    static let key = "working"
    /// The halo's radius over the light's.
    static let haloScale: CGFloat = 2.4
    /// The ring around the light, past its edge, in points of the 16 grid.
    static let ringWidth: CGFloat = 0.6
    /// The trail's half-height over the light's radius, and its strength.
    static let trailScale: CGFloat = 0.7
    static let trailAlpha = 0.45
    /// Samples of the glide a period: the keyframes of every animation.
    static let samples = 64

    let barsLayer = CAShapeLayer()
    let haloLayer = CAShapeLayer()
    let trailLayer = CALayer()
    /// The ring and the light, which move as one.
    let headLayer = CALayer()
    let ringLayer = CAShapeLayer()
    let lightLayer = CAShapeLayer()
    private var laidOutWidth: CGFloat = -1

    var colors = Colors(
        bars: Rgb(0, 0, 0), light: Rgb(0, 0, 0), ring: Rgb(0, 0, 0),
        glow: Layer(color: Rgb(0, 0, 0), alpha: 0)
    ) {
        didSet { if colors != oldValue { paint() } }
    }

    /// The light glides; else it rests at the hole.
    var moving = true {
        didSet { if moving != oldValue { restart() } }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        headLayer.addSublayer(ringLayer)
        headLayer.addSublayer(lightLayer)
        for sub in [barsLayer, haloLayer, trailLayer, headLayer] {
            layer?.addSublayer(sub)
        }
        setAccessibilityElement(false)
        paint()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    private func paint() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        barsLayer.fillColor = colors.bars.cgColor
        haloLayer.fillColor = colors.glow.color.cgColor(alpha: colors.glow.alpha)
        trailLayer.backgroundColor = colors.light.cgColor(alpha: WorkingMarkView.trailAlpha)
        ringLayer.fillColor = colors.ring.cgColor
        lightLayer.fillColor = colors.light.cgColor
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        let w = bounds.width
        guard w > 0, w != laidOutWidth else { return }
        laidOutWidth = w
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        barsLayer.frame = bounds
        barsLayer.path = WorkingMarkView.bars(width: w)
        let r = WorkingMarkView.lightRadius(width: w)
        func circle(_ radius: CGFloat) -> CGPath {
            CGPath(
                ellipseIn: CGRect(x: -radius, y: -radius, width: 2 * radius, height: 2 * radius),
                transform: nil)
        }
        haloLayer.path = circle(WorkingMarkView.haloScale * r)
        ringLayer.path = circle(WorkingMarkView.ringRadius(width: w))
        lightLayer.path = circle(r)
        trailLayer.cornerRadius = WorkingMarkView.trailScale * r
        // At rest (and where the model value shows) the light sits in its hole, its trail
        // under it.
        let (trail, light) = WorkingMarkView.frame(width: w, t: nil)
        haloLayer.position = light
        headLayer.position = light
        trailLayer.frame = trail
        CATransaction.commit()
        restart()
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        // A first frame of zero width lays out nothing; the real one must glide.
        if newSize.width != laidOutWidth { needsLayout = true }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            stop()
        } else {
            restart()
        }
    }

    /// The layers the glide moves.
    private var moved: [CALayer] { [haloLayer, trailLayer, headLayer] }

    /// Whether the glide runs (for the tests).
    var isGliding: Bool {
        moved.allSatisfy { $0.animation(forKey: WorkingMarkView.key) != nil }
    }

    private func stop() {
        for layer in moved { layer.removeAnimation(forKey: WorkingMarkView.key) }
    }

    private func restart() {
        stop()
        guard moving, window != nil, laidOutWidth > 0 else { return }
        let w = laidOutWidth
        let begin = CACurrentMediaTime()
        let n = WorkingMarkView.samples
        let period = Double(Tokens.Motion.workingMs) / 1000
        let frames = (0...n).map {
            WorkingMarkView.frame(width: w, t: period * Double($0) / Double(n))
        }
        func glide(_ keyPath: String, _ values: [NSValue]) -> CAKeyframeAnimation {
            let a = CAKeyframeAnimation(keyPath: keyPath)
            a.values = values
            a.keyTimes = (0...n).map { NSNumber(value: Double($0) / Double(n)) }
            a.calculationMode = .linear
            a.duration = period
            a.repeatCount = .infinity
            a.beginTime = begin
            a.isRemovedOnCompletion = false
            return a
        }
        let light = frames.map { NSValue(point: $0.light) }
        haloLayer.add(glide("position", light), forKey: WorkingMarkView.key)
        headLayer.add(glide("position", light), forKey: WorkingMarkView.key)
        let trail = CAAnimationGroup()
        trail.animations = [
            glide(
                "position",
                frames.map { NSValue(point: CGPoint(x: $0.trail.midX, y: $0.trail.midY)) }),
            glide(
                "bounds",
                frames.map { NSValue(rect: CGRect(origin: .zero, size: $0.trail.size)) }),
        ]
        trail.duration = period
        trail.repeatCount = .infinity
        trail.beginTime = begin
        trail.isRemovedOnCompletion = false
        // The group's children run in its time.
        for case let child as CAKeyframeAnimation in trail.animations ?? [] {
            child.beginTime = 0
            child.repeatCount = 1
        }
        trailLayer.add(trail, forKey: WorkingMarkView.key)
    }

    /// The light's radius for a mark `width` wide: the brand's hole's.
    static func lightRadius(width w: CGFloat) -> CGFloat {
        Brand.holeRadius * w
    }

    /// The ring of the background around the light.
    static func ringRadius(width w: CGFloat) -> CGFloat {
        lightRadius(width: w) + ringWidth * w / 16
    }

    /// The light's centre at a phase, for a mark `width` wide.
    static func light(width w: CGFloat, phase: Double) -> CGPoint {
        CGPoint(x: CGFloat(WorkingIndicator.lightX(phase: phase)) * w, y: Brand.hole.y * w)
    }

    /// The trail's rectangle and the light's centre `t` seconds into the glide; `nil`: at
    /// rest, the light at the hole. The trail runs from where the light was
    /// `working_trail_ms` before to where it is, the light's width high; shorter than that
    /// it lies under the ring, centred on the light.
    static func frame(width w: CGFloat, t: Double?) -> (trail: CGRect, light: CGPoint) {
        let at = t.map(WorkingIndicator.phase(at:)) ?? 1
        let was =
            t.map { WorkingIndicator.phase(at: $0 - Double(Tokens.Motion.workingTrailMs) / 1000) }
            ?? 1
        let centre = light(width: w, phase: at)
        let tail = light(width: w, phase: was)
        let half = trailScale * lightRadius(width: w)
        var a = min(centre.x, tail.x)
        var b = max(centre.x, tail.x)
        if b - a < 2 * half + 0.01 {
            a = centre.x - half - 0.005
            b = centre.x + half + 0.005
        }
        return (CGRect(x: a, y: centre.y - half, width: b - a, height: 2 * half), centre)
    }

    /// Both bars, still: the light and its ring are drawn over the lower one.
    static func bars(width w: CGFloat) -> CGPath {
        let path = CGMutablePath()
        func rect(_ r: CGRect) -> CGRect {
            CGRect(x: r.minX * w, y: r.minY * w, width: r.width * w, height: r.height * w)
        }
        path.addRoundedRect(
            in: rect(Brand.upper), cornerWidth: Brand.upperRadius * w,
            cornerHeight: Brand.upperRadius * w)
        path.addRoundedRect(
            in: rect(Brand.lower), cornerWidth: Brand.lowerRadius * w,
            cornerHeight: Brand.lowerRadius * w)
        return path
    }
}

extension Rgb {
    /// The colour for a `CALayer`.
    var cgColor: CGColor { cgColor(alpha: 1) }

    func cgColor(alpha: Double) -> CGColor {
        CGColor(
            srgbRed: CGFloat(r) / 255, green: CGFloat(g) / 255, blue: CGFloat(b) / 255,
            alpha: CGFloat(alpha))
    }
}
