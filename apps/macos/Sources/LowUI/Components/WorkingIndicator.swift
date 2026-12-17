import AppKit
import SwiftUI

/// The working indicator (ui-spec 5.9, 3.8; plan-frontier 1.7 #11): the mark at 16 pt in
/// `text`, its light (the hole of the lower bar) lit in `accent`, larger than the brand's
/// hole, in a ring of `glow` at twice its alpha and a soft `accent` glow around it, gliding
/// along the lower bar and back every `working_ms` (1.6 s) on `in_out`. Phase 0 is the left
/// end, the hole mirrored; phase 1 is the hole (`low_view::motion::working_phase`).
///
/// It is the one ambient indicator. A `CAKeyframeAnimation` on `CAShapeLayer`s runs it, so
/// the render server draws every frame and the app applies no updates: SwiftUI's body is
/// not evaluated while it glides. The animation is added when the view enters a window and
/// removed when it leaves, so it exists only while a turn runs on screen. In the reduced
/// tier the `spinner` glyph at 14 steps 45 degrees 4 times a second instead.
public struct WorkingIndicator: View {
    @Environment(\.look) private var look

    public init() {}

    /// The mark's width (5.9): 16 pt.
    public static let width: CGFloat = 16

    public var body: some View {
        if look.reducesMotion {
            SteppedSpinner(interval: WorkingIndicator.steppedInterval)
        } else {
            WorkingMark(
                bars: look.palette.rgb(WorkingIndicator.barsRole),
                light: look.palette.rgb(.accent), glow: WorkingIndicator.glow(look.palette)
            )
            .frame(
                width: look.scaled(WorkingIndicator.width),
                height: look.scaled(WorkingIndicator.width) * Brand.aspect)
        }
    }

    /// The bars' colour: `text`, so the mark reads at a glance in every theme.
    public static let barsRole = ColorRole.text

    /// The ring around the light: the palette's `glow` at twice its alpha.
    public static func glow(_ palette: Palette) -> Layer {
        let glow = palette.layer(.glow)
        return Layer(color: glow.color, alpha: min(1, glow.alpha * 2))
    }

    /// Seconds between the reduced tier's steps: `spinner_fps_reading` (4) a second.
    public static var steppedInterval: TimeInterval {
        1 / Double(MotionTier.reduced.ambientFps)
    }

    /// The light's centre along the lower bar at a phase, in the mark's unit: 0 is the
    /// left end (the hole mirrored), 1 is the hole.
    public nonisolated static func lightX(phase: Double) -> Double {
        let home = Double(Brand.hole.x)
        let left = Double(Brand.lower.minX) + (Double(Brand.lower.maxX) - home)
        return left + (home - left) * phase
    }
}

/// The reduced tier's indicator: the `spinner` glyph at 14 in `accent`, a whole step of 45
/// degrees each `interval`, with no interpolation.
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
    let bars: Rgb
    let light: Rgb
    let glow: Layer

    func makeNSView(context: Context) -> WorkingMarkView {
        let view = WorkingMarkView()
        view.colors(bars: bars, light: light, glow: glow)
        return view
    }

    func updateNSView(_ view: WorkingMarkView, context: Context) {
        view.colors(bars: bars, light: light, glow: glow)
    }
}

/// The mark's bars with a moving hole, and the light in it. Only colours change from
/// SwiftUI; the glide is one keyframe animation on the bars' path and one on the light's
/// position, added with one begin time so they stay together.
final class WorkingMarkView: NSView {
    /// The animations' key on both layers.
    static let key = "working"
    /// The light's radius over the brand's hole's: larger, so it reads at 16 pt.
    static let lightScale: CGFloat = 1.4
    /// The moving hole's radius over the light's; it stays inside the lower bar.
    static let holeScale: CGFloat = 1.3
    /// The soft glow around the light, in the mark's unit, and how strong it is.
    static let shadowRadius: CGFloat = 0.12
    static let shadowOpacity: Float = 0.9

    let barsLayer = CAShapeLayer()
    let lightLayer = CAShapeLayer()
    let haloLayer = CAShapeLayer()
    private var laidOutWidth: CGFloat = -1

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        barsLayer.fillRule = .evenOdd
        lightLayer.addSublayer(haloLayer)
        layer?.addSublayer(barsLayer)
        layer?.addSublayer(lightLayer)
        setAccessibilityElement(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    func colors(bars: Rgb, light: Rgb, glow: Layer) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        barsLayer.fillColor = bars.cgColor
        lightLayer.fillColor = light.cgColor
        lightLayer.shadowColor = light.cgColor
        haloLayer.fillColor = glow.color.cgColor(alpha: glow.alpha)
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
        let r = WorkingMarkView.lightRadius(width: w)
        lightLayer.path = CGPath(
            ellipseIn: CGRect(x: -r, y: -r, width: 2 * r, height: 2 * r), transform: nil)
        // A soft glow of the light's colour; the path spares the render server a pass.
        lightLayer.shadowPath = lightLayer.path
        lightLayer.shadowOffset = .zero
        lightLayer.shadowRadius = WorkingMarkView.shadowRadius * w
        lightLayer.shadowOpacity = WorkingMarkView.shadowOpacity
        // The glow fills the hole around the light.
        let halo = WorkingMarkView.holeScale * r
        haloLayer.path = CGPath(
            ellipseIn: CGRect(x: -halo, y: -halo, width: 2 * halo, height: 2 * halo),
            transform: nil)
        // At rest (and where the model value shows) the light sits in its hole.
        barsLayer.path = WorkingMarkView.bars(width: w, phase: 1)
        lightLayer.position = WorkingMarkView.light(width: w, phase: 1)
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

    /// Whether the glide runs (for the tests).
    var isGliding: Bool {
        barsLayer.animation(forKey: WorkingMarkView.key) != nil
            && lightLayer.animation(forKey: WorkingMarkView.key) != nil
    }

    private func stop() {
        barsLayer.removeAnimation(forKey: WorkingMarkView.key)
        lightLayer.removeAnimation(forKey: WorkingMarkView.key)
    }

    private func restart() {
        guard window != nil, laidOutWidth > 0 else { return }
        stop()
        let w = laidOutWidth
        let begin = CACurrentMediaTime()
        let path = WorkingMarkView.glide(keyPath: "path", begin: begin)
        path.values = [0.0, 1.0, 0.0].map { WorkingMarkView.bars(width: w, phase: $0) }
        let position = WorkingMarkView.glide(keyPath: "position", begin: begin)
        position.values = [0.0, 1.0, 0.0].map {
            NSValue(point: WorkingMarkView.light(width: w, phase: $0))
        }
        barsLayer.add(path, forKey: WorkingMarkView.key)
        lightLayer.add(position, forKey: WorkingMarkView.key)
    }

    /// Left end, hole, left end: `in_out` each way over `working_ms`, for ever.
    static func glide(keyPath: String, begin: CFTimeInterval) -> CAKeyframeAnimation {
        let a = CAKeyframeAnimation(keyPath: keyPath)
        let e = Tokens.Motion.Easing.inOut
        let curve = CAMediaTimingFunction(
            controlPoints: Float(e[0]), Float(e[1]), Float(e[2]), Float(e[3]))
        a.keyTimes = [0, 0.5, 1]
        a.timingFunctions = [curve, curve]
        a.duration = Double(Tokens.Motion.workingMs) / 1000
        a.repeatCount = .infinity
        a.beginTime = begin
        a.isRemovedOnCompletion = false
        return a
    }

    /// The light's radius for a mark `width` wide.
    static func lightRadius(width w: CGFloat) -> CGFloat {
        Brand.holeRadius * w * lightScale
    }

    /// The light's centre at a phase, for a mark `width` wide.
    static func light(width w: CGFloat, phase: Double) -> CGPoint {
        CGPoint(x: CGFloat(WorkingIndicator.lightX(phase: phase)) * w, y: Brand.hole.y * w)
    }

    /// Both bars with the hole where the light is: the same elements at every phase, so
    /// the path animation is a slide.
    static func bars(width w: CGFloat, phase: Double) -> CGPath {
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
        let c = light(width: w, phase: phase)
        // The hole is a little wider than the light; the glow fills the ring between.
        let r = lightRadius(width: w) * holeScale
        path.addEllipse(in: CGRect(x: c.x - r, y: c.y - r, width: 2 * r, height: 2 * r))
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
