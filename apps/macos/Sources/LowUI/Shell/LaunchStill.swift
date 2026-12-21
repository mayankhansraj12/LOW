import AppKit
import LowModels
import QuartzCore
import SwiftUI

/// The launch animation drawn still, one moment at a time, for `LowApp --hero-frames`: the
/// README's animated picture. The overlay (`LaunchLayerView`) hands its frames to the render
/// server, which `cacheDisplay` cannot see mid-flight, so this view draws the same moment in
/// `draw(_:)` from the same parts: `LaunchFlight` sampled exactly, the overlay's keyframes
/// (opacity, growth, ink) evaluated at `time`, the crossfade to the solid mark, the ring
/// pulse in `accent`, the dock on `gentle` onto the brand row and the hand-off. Laid over
/// the root as the overlay is, it fills the same field; while `time` is before the
/// landing, the brand row hides its own lockup as it does while the launch plays.
public struct LaunchStill: NSViewRepresentable {
    let clock: LaunchStillClock
    let look: Look

    public init(clock: LaunchStillClock, look: Look) {
        self.clock = clock
        self.look = look
    }

    public func makeNSView(context: Context) -> LaunchStillView {
        let view = LaunchStillView(clock: clock, colors: LaunchColors(look))
        clock.view = view
        return view
    }

    public func updateNSView(_ view: LaunchStillView, context: Context) {}
}

/// The moment `LaunchStill` draws: seconds from the launch's first frame, or nil for none.
@MainActor public final class LaunchStillClock {
    let stage: LaunchStage
    weak var view: LaunchStillView?

    public init(stage: LaunchStage) {
        self.stage = stage
    }

    /// From the first frame until the overlay leaves, in seconds.
    public nonisolated static var length: Double { LaunchTimeline.whole }

    public var time: Double? {
        didSet {
            stage.pose(playing: time.map { $0 < LaunchTimeline.total } ?? false)
            view?.needsDisplay = true
        }
    }

    /// With no launch drawn, the launch's field at this opacity over the window: the
    /// picture fades back to it to loop.
    public var veil: Double = 0 {
        didSet { view?.needsDisplay = true }
    }
}

/// Draws the launch at its clock's time.
public final class LaunchStillView: NSView {
    private let clock: LaunchStillClock
    private let colors: LaunchColors
    /// The flights for the size last drawn at.
    private var flight: (size: CGSize, flight: LaunchFlight)?

    init(clock: LaunchStillClock, colors: LaunchColors) {
        self.clock = clock
        self.colors = colors
        super.init(frame: .zero)
        setAccessibilityElement(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override public var isFlipped: Bool { true }
    override public func hitTest(_ point: NSPoint) -> NSView? { nil }

    override public func draw(_ dirtyRect: NSRect) {
        guard bounds.width > 0, let ctx = NSGraphicsContext.current?.cgContext else { return }
        guard let t = clock.time, t < LaunchTimeline.whole else {
            if clock.veil > 0 {
                ctx.setFillColor(colors.background.copy(alpha: clock.veil) ?? colors.background)
                ctx.fill(bounds)
            }
            return
        }
        typealias T = LaunchTimeline
        // The dots and the mark are the chat pane's, as the overlay's are.
        let pane = paneRect() ?? bounds
        let p = T.pitch(pane.size)
        let markWidth = p * CGFloat(Brand.dots2x.first?.count ?? 54)
        let size = BrandLockup.size(markWidth: markWidth)
        let markCentre = LaunchLayerView.markOffset(markWidth: markWidth)
        let lockupFrame = CGRect(
            x: pane.midX - markCentre.x, y: pane.midY - markCentre.y, width: size.width,
            height: size.height)

        // The field: opaque until the lock, then it fades as the interface comes in.
        let field = 1 - StillEase.out(Self.unit(t, from: T.lockEnd, over: T.reveal))
        if field > 0 {
            ctx.setFillColor(colors.background.copy(alpha: field) ?? colors.background)
            ctx.fill(bounds)
        }
        if t < T.lockEnd { drawDots(ctx, at: t, pitch: p, in: pane) }

        // The lockup: still in the middle until the lock, then docked on `gentle`.
        var centre = CGPoint(x: lockupFrame.midX, y: lockupFrame.midY)
        var scale: CGFloat = 1
        var lockupAlpha: CGFloat = 1
        if t >= T.lockEnd {
            if let target = dockRect() {
                let place = LaunchDock.place(
                    from: (centre, 1),
                    to: (CGPoint(x: target.midX, y: target.midY), target.width / size.width),
                    k: LaunchDock.progress(t - T.lockEnd, duration: T.dock))
                centre = place.centre
                scale = place.scale
                lockupAlpha =
                    1 - CGFloat(Self.unit(t, from: T.total + T.handoffDelay, over: T.handoff))
            } else {
                lockupAlpha = 1 - CGFloat(Self.unit(t, from: T.lockEnd, over: T.reveal))
            }
        }
        guard lockupAlpha > 0 else { return }
        let fadeAt = T.lockEnd - T.crossfade
        let markAlpha = StillEase.out(Self.unit(t, from: fadeAt, over: T.crossfade))
        let wordAlpha = StillEase.in(Self.unit(t, from: T.lockEnd, over: min(T.dock, T.reveal)))
        let local = CGRect(origin: .zero, size: size)
        ctx.saveGState()
        ctx.setAlpha(lockupAlpha)
        ctx.translateBy(x: centre.x, y: centre.y)
        ctx.scaleBy(x: scale, y: scale)
        ctx.translateBy(x: -size.width / 2, y: -size.height / 2)
        for (path, alpha) in [
            (BrandLockup.mark(in: local), markAlpha), (BrandLockup.wordmark(in: local), wordAlpha),
        ] where alpha > 0 {
            ctx.addPath(path.cgPath)
            ctx.setFillColor(colors.mark.copy(alpha: CGFloat(alpha)) ?? colors.mark)
            ctx.fillPath(using: .evenOdd)
        }
        drawPulse(ctx, at: t, in: local)
        ctx.restoreGState()
    }

    /// The dots as the overlay's keyframes have them at `t`, in the chat pane `pane`.
    private func drawDots(_ ctx: CGContext, at t: Double, pitch p: CGFloat, in pane: CGRect) {
        typealias T = LaunchTimeline
        if flight?.size != pane.size {
            flight = (pane.size, T.flight(field: pane.size))
        }
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.translateBy(x: pane.minX, y: pane.minY)
        guard let flight = flight?.flight else { return }
        let travel = Double(flight.travelTime)
        let radius = 0.36 * p
        let closed = (0.5 * sqrt(2)) * p / radius
        let fadeAt = T.lockEnd - T.crossfade
        let from = Self.rgba(colors.dotFrom)
        let to = Self.rgba(colors.dotTo)
        for i in flight.dots.indices {
            let delay = Double(flight.delay(i))
            let landed = delay + travel
            let alpha = Self.keyframes(
                t, [(0, 0), (delay, 0), (delay + 0.4 * travel, 1), (fadeAt, 1), (T.lockEnd, 0)])
            guard alpha > 0 else { continue }
            let grow = Self.keyframes(
                t,
                [
                    (0, 0.4), (delay, 0.4), (landed, 1), (T.assemble, 1),
                    (T.assemble + 0.15, closed), (T.lockEnd, closed),
                ],
                eases: [
                    StillEase.linear, StillEase.out, StillEase.linear, StillEase.inOut,
                    StillEase.linear,
                ])
            let k = Self.keyframes(t, [(0, 0), (delay, 0), (landed, 1), (T.lockEnd, 1)])
            let ink = zip(from, to).map { $0 + ($1 - $0) * CGFloat(k) }
            let at = flight.position(i, at: Float(t))
            let r = radius * CGFloat(grow)
            ctx.setFillColor(red: ink[0], green: ink[1], blue: ink[2], alpha: ink[3] * alpha)
            ctx.fillEllipse(
                in: CGRect(
                    x: CGFloat(at.x) * p - r, y: CGFloat(at.y) * p - r, width: 2 * r, height: 2 * r
                ))
        }
    }

    /// The hole's one ring pulse in `accent`, in the lockup's own space.
    private func drawPulse(_ ctx: CGContext, at t: Double, in local: CGRect) {
        let begin = LaunchTimeline.assemble + 0.02
        let duration = Double(Tokens.Motion.pulseMs) / 1000 + 0.1
        guard t >= begin, t < begin + duration else { return }
        let e = StillEase.out((t - begin) / duration)
        let alpha = Self.keyframes(e, [(0, 0), (0.2, 1), (1, 0)])
        let hole = BrandLockup.hole(in: local)
        let scale = 1 + 1.6 * CGFloat(e)
        ctx.saveGState()
        ctx.translateBy(x: hole.midX, y: hole.midY)
        ctx.scaleBy(x: scale, y: scale)
        ctx.setStrokeColor(colors.accent.copy(alpha: CGFloat(alpha)) ?? colors.accent)
        ctx.setLineWidth(max(1, hole.width * 0.16))
        ctx.strokeEllipse(
            in: CGRect(
                x: -hole.width / 2, y: -hole.height / 2, width: hole.width, height: hole.height)
        )
        ctx.restoreGState()
    }

    /// The chat pane in this view's coordinates, as the overlay finds it.
    private func paneRect() -> CGRect? {
        guard let pane = clock.stage.paneFrame, let host = window?.contentView else { return nil }
        let rect = convert(pane, from: host).intersection(bounds)
        return rect.isNull || rect.width < 1 || rect.height < 1 ? nil : rect
    }

    /// The brand row's lockup in this view's coordinates, as the overlay finds it.
    private func dockRect() -> CGRect? {
        guard let dock = clock.stage.dockFrame, dock.width > 0, let host = window?.contentView
        else { return nil }
        let rect = convert(dock, from: host)
        return bounds.insetBy(dx: -0.5, dy: -0.5).contains(rect) ? rect : nil
    }

    // MARK: Sampling

    /// How far `t` is through `over` seconds from `from`, 0 to 1.
    static func unit(_ t: Double, from: Double, over: Double) -> Double {
        guard over > 0 else { return t >= from ? 1 : 0 }
        return min(max((t - from) / over, 0), 1)
    }

    /// A keyframe track at `t`: linear between its points unless `eases` gives each span
    /// its own timing, held at its ends.
    static func keyframes(
        _ t: Double, _ points: [(Double, Double)], eases: [(Double) -> Double]? = nil
    ) -> Double {
        guard let first = points.first, let last = points.last else { return 0 }
        if t <= first.0 { return first.1 }
        if t >= last.0 { return last.1 }
        for s in 0..<(points.count - 1) where t < points[s + 1].0 {
            let (t0, v0) = points[s]
            let (t1, v1) = points[s + 1]
            guard t1 > t0 else { return v1 }
            let u = (t - t0) / (t1 - t0)
            return v0 + (v1 - v0) * (eases?[s](u) ?? u)
        }
        return last.1
    }

    /// A colour's sRGB components and alpha.
    static func rgba(_ color: CGColor) -> [CGFloat] {
        let srgb = CGColorSpace(name: CGColorSpace.sRGB)!
        let c = color.converted(to: srgb, intent: .defaultIntent, options: nil) ?? color
        let parts = c.components ?? [0, 0, 0, 1]
        return parts.count >= 4 ? Array(parts.prefix(4)) : [parts[0], parts[0], parts[0], 1]
    }
}

/// Core Animation's named timing functions, as cubic Béziers solved for y at x.
enum StillEase {
    static func linear(_ x: Double) -> Double { x }
    static func `in`(_ x: Double) -> Double { bezier(x, 0.42, 0, 1, 1) }
    static func out(_ x: Double) -> Double { bezier(x, 0, 0, 0.58, 1) }
    static func inOut(_ x: Double) -> Double { bezier(x, 0.42, 0, 0.58, 1) }

    static func bezier(_ x: Double, _ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double)
        -> Double
    {
        let x = min(max(x, 0), 1)
        func curve(_ s: Double, _ a: Double, _ b: Double) -> Double {
            let r = 1 - s
            return 3 * r * r * s * a + 3 * r * s * s * b + s * s * s
        }
        // Bisection on the x curve, which rises monotonically for these control points.
        var lo = 0.0
        var hi = 1.0
        for _ in 0..<40 {
            let mid = (lo + hi) / 2
            if curve(mid, x1, x2) < x { lo = mid } else { hi = mid }
        }
        return curve((lo + hi) / 2, y1, y2)
    }
}
