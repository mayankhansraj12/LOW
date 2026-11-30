import SwiftUI

/// What a progress bar's fill says (5.10).
public enum ProgressState: Hashable, Sendable, CaseIterable {
    case running
    case paused
    case failed

    /// The fill: `accent`, `text_muted` while paused, `error` when failed.
    public var fill: ColorRole {
        switch self {
        case .running: .accent
        case .paused: .textMuted
        case .failed: .error
        }
    }
}

/// A progress bar (ui-spec 5.10): 4 high (thin: 2), a pill, track `border`, fill `accent`.
/// It shows a known fraction only; when the fraction is unknown, show the spinner glyph
/// and words instead. Its filled width is rounded to whole points, so it redraws only when
/// a point is gained. In the high-contrast profile the track is a 1 pt `border` outline.
public struct ProgressBar: View {
    let name: String
    let value: Double
    let state: ProgressState
    let thin: Bool
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - name: what it measures ("Downloading granite-4.2-8b").
    ///   - value: the fraction done, 0 to 1.
    public init(_ name: String, value: Double, state: ProgressState = .running, thin: Bool = false)
    {
        self.name = name
        self.value = value
        self.state = state
        self.thin = thin
    }

    /// The filled width for a fraction of a width, in whole points.
    public nonisolated static func filledWidth(_ value: Double, of width: CGFloat) -> CGFloat {
        (CGFloat(min(max(value, 0), 1)) * width).rounded()
    }

    /// Role, name and value (8.3): a progress indicator, its value in percent.
    public nonisolated static func descriptor(_ name: String, value: Double) -> A11yDescriptor {
        let percent = Int((min(max(value, 0), 1) * 100).rounded())
        return A11yDescriptor(.progressIndicator, name, value: "\(percent) percent")
    }

    public var body: some View {
        let height = thin ? Tokens.Size.fixed.progress / 2 : Tokens.Size.fixed.progress
        FillLayout(fraction: value) {
            Track(highContrast: look.palette.highContrast)
            Capsule().fill(look.color(state.fill))
        }
        .frame(height: height)
        // A progress indicator for assistive technology, its value in percent (8.3).
        .accessibilityRepresentation {
            ProgressView(name, value: min(max(value, 0), 1))
        }
    }
}

/// The track of a bar: filled with `border`, or in the high-contrast profile an outline.
struct Track: View {
    let highContrast: Bool
    var corner: CGFloat?
    @Environment(\.look) private var look

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: corner ?? Tokens.Radius.pill, style: .continuous)
        if highContrast {
            shape.strokeBorder(look.color(.border), lineWidth: Tokens.Stroke.hairline)
        } else {
            shape.fill(look.color(.border))
        }
    }
}

/// A progress ring (plan-frontier 5.4): the Discover row's Download button while its file
/// comes in, and the sidebar foot's transfers row. A `border` ring with the done share in
/// `accent` from the top, clockwise, rounded to whole degrees; with no share known, a
/// quarter in `accent_soft`, still (it never spins).
public struct ProgressRing: View {
    let name: String
    let value: Double?
    let diameter: CGFloat
    @Environment(\.look) private var look

    /// - Parameters:
    ///   - name: what it measures ("Downloading granite-4.2-8b").
    ///   - value: the fraction done, 0 to 1; `nil` while it is not known.
    public init(_ name: String, value: Double?, diameter: CGFloat = 16) {
        self.name = name
        self.value = value
        self.diameter = diameter
    }

    /// The share drawn, in whole degrees of the ring.
    public nonisolated static func drawn(_ value: Double) -> Double {
        (min(max(value, 0), 1) * 360).rounded() / 360
    }

    public var body: some View {
        let line: CGFloat = 2
        ZStack {
            Circle().stroke(look.color(.border), lineWidth: line)
            if let value {
                Circle()
                    .trim(from: 0, to: ProgressRing.drawn(value))
                    .stroke(
                        look.color(.accent), style: StrokeStyle(lineWidth: line, lineCap: .round)
                    )
                    .rotationEffect(.degrees(-90))
            } else {
                Circle()
                    .trim(from: 0, to: 0.25)
                    .stroke(look.layer(.accentSoft), lineWidth: line)
                    .rotationEffect(.degrees(-90))
            }
        }
        .padding(line / 2)
        .frame(width: diameter, height: diameter)
        .accessibilityElement()
        .accessibilityLabel(Text(name))
        .accessibilityValue(
            Text(value.map { ProgressBar.descriptor(name, value: $0).value } ?? ""))
    }
}

/// The transfer rate behind a download's bar (plan-frontier 5.4): the last 60 samples as
/// an area in `ink` at a quarter of its strength, the highest sample at the full height.
/// It is drawn once per sample that arrives; nothing moves between them.
public struct RateArea: View {
    let samples: [Double]
    @Environment(\.look) private var look

    /// The most samples drawn.
    public static let capacity = 60

    public init(_ samples: [Double]) {
        self.samples = samples
    }

    /// The points of the area's top edge in a box of `size`, oldest at the left; the last
    /// `capacity` samples, scaled to the highest. Fewer than two samples draw nothing.
    public nonisolated static func points(_ samples: [Double], in size: CGSize) -> [CGPoint] {
        let shown = Array(samples.suffix(capacity))
        guard shown.count >= 2, let top = shown.max(), top > 0 else { return [] }
        let step = size.width / CGFloat(capacity - 1)
        let start = size.width - step * CGFloat(shown.count - 1)
        return shown.enumerated().map { i, v in
            CGPoint(
                x: start + step * CGFloat(i),
                y: size.height - size.height * CGFloat(max(0, v) / top))
        }
    }

    public var body: some View {
        Canvas { context, size in
            let top = RateArea.points(samples, in: size)
            guard let first = top.first, let last = top.last else { return }
            var path = Path()
            path.move(to: CGPoint(x: first.x, y: size.height))
            for point in top { path.addLine(to: point) }
            path.addLine(to: CGPoint(x: last.x, y: size.height))
            path.closeSubpath()
            context.fill(path, with: .color(look.color(.ink).opacity(0.25)))
        }
        .accessibilityHidden(true)
    }
}
