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
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Track(highContrast: look.palette.highContrast)
                Capsule()
                    .fill(look.color(state.fill))
                    .frame(width: ProgressBar.filledWidth(value, of: proxy.size.width))
            }
        }
        .frame(height: height)
        .accessibility(ProgressBar.descriptor(name, value: value), grouping: .combine)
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
