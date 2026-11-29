import AppKit
import SwiftUI

/// A skeleton (ui-spec 5.16): a still placeholder for content on its way. Rectangles with
/// radius `r.xs` filled with the `hover` layer, shaped like the lines they stand for: 12
/// high, 60 %, 85 % and 40 % of the width, one to a line of body text. While it shows, one
/// shimmer sweeps across it every `shimmer_ms` (1.7 #12): a `CAGradientLayer` the render
/// server animates, so the app applies no updates; it is still in the reduced tier. It
/// appears only once loading has taken 150 ms; in low-memory mode the word "Loading"
/// replaces it.
public struct Skeleton: View {
    let lines: Int
    let delayed: Bool
    @State private var shown = false
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - lines: the lines it stands for.
    ///   - delayed: wait 150 ms before appearing; false where the wait already happened.
    public init(lines: Int = 3, delayed: Bool = true) {
        self.lines = lines
        self.delayed = delayed
    }

    /// The widths of the lines, in turn, as fractions of the width.
    public nonisolated static let widths: [CGFloat] = [0.6, 0.85, 0.4]

    /// How long loading takes before a skeleton appears.
    public nonisolated static let delay: Duration = .milliseconds(150)

    /// The word shown in low-memory mode.
    public nonisolated static let word = "Loading"

    /// Role and name: a status, "Loading".
    public nonisolated static let descriptor = A11yDescriptor(.status, word)

    public var body: some View {
        Group {
            if look.lowMemory {
                Text(Skeleton.word).lowFont(.small).foregroundStyle(look.color(.textMuted))
            } else {
                bars(look.layer(.hover))
                    .overlay {
                        if !look.reducesMotion {
                            Shimmer(peak: look.palette.layer(.hover))
                                .mask { bars(.black) }
                                .allowsHitTesting(false)
                        }
                    }
            }
        }
        .opacity(shown || !delayed ? 1 : 0)
        .task {
            guard delayed else { return }
            try? await Task.sleep(for: Skeleton.delay)
            shown = true
        }
        .accessibility(Skeleton.descriptor, grouping: .combine)
    }

    private func bars(_ fill: Color) -> some View {
        SkeletonLayout(
            fractions: Skeleton.widths, lineHeight: look.size.bodyLine, barHeight: 12
        ) {
            ForEach(0..<lines, id: \.self) { _ in
                RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous).fill(fill)
            }
        }
    }
}

/// The skeleton's shimmer: a band brighter by the `hover` layer, moving from left to right
/// once every `shimmer_ms`. Every shimmer on screen starts on the same beat, so a column of
/// skeletons sweeps together. The animation exists only while the view is in a window.
struct Shimmer: NSViewRepresentable {
    let peak: Layer

    func makeNSView(context: Context) -> ShimmerView {
        let view = ShimmerView()
        view.peak = peak
        return view
    }

    func updateNSView(_ view: ShimmerView, context: Context) {
        view.peak = peak
    }
}

final class ShimmerView: NSView {
    static let key = "shimmer"
    let band = CAGradientLayer()
    var peak: Layer? {
        didSet { if peak != oldValue { colour() } }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        band.startPoint = CGPoint(x: 0, y: 0.5)
        band.endPoint = CGPoint(x: 1, y: 0.5)
        layer?.addSublayer(band)
        setAccessibilityElement(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    /// Whether the sweep runs (for the tests).
    var isSweeping: Bool { band.animation(forKey: ShimmerView.key) != nil }

    private func colour() {
        guard let peak else { return }
        let c = peak.color
        let clear = CGColor(
            srgbRed: CGFloat(c.r) / 255, green: CGFloat(c.g) / 255, blue: CGFloat(c.b) / 255,
            alpha: 0)
        let lit = clear.copy(alpha: CGFloat(peak.alpha)) ?? clear
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        band.colors = [clear, lit, clear]
        CATransaction.commit()
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        band.frame = CGRect(x: 0, y: 0, width: bounds.width * 0.5, height: bounds.height)
        CATransaction.commit()
        restart()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            band.removeAnimation(forKey: ShimmerView.key)
        } else {
            restart()
        }
    }

    private func restart() {
        band.removeAnimation(forKey: ShimmerView.key)
        guard window != nil, bounds.width > 0 else { return }
        let period = Double(Tokens.Motion.shimmerMs) / 1000
        let sweep = CABasicAnimation(keyPath: "position.x")
        sweep.fromValue = -bounds.width * 0.25
        sweep.toValue = bounds.width * 1.25
        sweep.duration = period
        sweep.repeatCount = .infinity
        sweep.isRemovedOnCompletion = false
        let e = Tokens.Motion.Easing.inOut
        sweep.timingFunction = CAMediaTimingFunction(
            controlPoints: Float(e[0]), Float(e[1]), Float(e[2]), Float(e[3]))
        // On the beat: every shimmer's sweep starts at a whole number of periods.
        let now = CACurrentMediaTime()
        sweep.beginTime = (now / period).rounded(.down) * period
        band.add(sweep, forKey: ShimmerView.key)
    }
}
