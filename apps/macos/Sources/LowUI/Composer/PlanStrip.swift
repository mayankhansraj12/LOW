import LowModels
import LowProtocol
import SwiftUI

/// The plan strip (5.17): 28 high, 12 in from the box's sides and attached to its top; a
/// 1 pt `border_subtle` line on the top and sides, radius `r.md` on the top corners, fill
/// `background`, side padding 10. At the left the step in progress (or the first pending
/// one, or that all are done); at the right "Plan · 3 of 5" and `chevron_right`. The whole
/// strip is a button that opens the inspector on Plan. Before the count, five small
/// segments fill with the share done (plan-frontier 5.2); a new step slides in from below
/// over `base_ms` as the old one leaves upwards.
struct PlanStrip: View {
    let strip: ComposerPlanStrip
    let action: () -> Void
    @Environment(\.look) private var look

    /// Role, name and value (8.3): a button "Plan", "3 of 5 done. Now: {step}".
    static func descriptor(_ strip: ComposerPlanStrip) -> A11yDescriptor {
        let now = strip.status == .done ? strip.text : "Now: \(strip.text)"
        return A11yDescriptor(
            .button, A11y.plan, value: "\(strip.done) of \(strip.total) done. \(now)")
    }

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    ZStack(alignment: .leading) {
                        HStack(spacing: Tokens.Space.sp8) {
                            StatusGlyph(todo: strip.status)
                            Text(strip.text)
                                .lowFont(.small, weight: .medium)
                                .foregroundStyle(look.color(.text))
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        .id(strip.text)
                        .transition(
                            .asymmetric(
                                insertion: .move(edge: .bottom).combined(with: .opacity),
                                removal: .move(edge: .top).combined(with: .opacity)))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .clipped()
                    .animation(look.animation(.base), value: strip.text)
                    PlanSegments(done: strip.done, total: strip.total)
                    Text(strip.progress)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                    LowIcon(.chevronRight, size: .mini)
                        .foregroundStyle(look.color(.textMuted))
                }
                .padding(.horizontal, 10)
                .frame(height: look.scaled(28))
                .background {
                    let shape = TopRoundedShape(radius: Tokens.Radius.md)
                    ZStack {
                        shape.fill(look.color(.background))
                        if state.isPressed {
                            shape.fill(look.layer(.pressed))
                        } else if state.isHovered {
                            shape.fill(look.layer(.hover))
                        }
                        TopRoundedShape(radius: Tokens.Radius.md, open: true)
                            .stroke(look.color(.borderSubtle), lineWidth: Tokens.Stroke.hairline)
                    }
                }
                .focusRing(state.isFocused, corner: Tokens.Radius.md)
            }
        }
        .buttonStyle(PressReporting())
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help(strip.text)
        .accessibility(PlanStrip.descriptor(strip))
    }
}

/// Five small segments, filled with the share of the plan done (plan-frontier 5.2): the
/// filled ones in `accent` (`success` when all are done), the rest in `border`. They fill
/// on the smooth spring.
struct PlanSegments: View {
    let done: Int
    let total: Int
    @Environment(\.look) private var look

    static let count = 5

    /// How many of the five are filled: none with nothing done, all only when all are.
    static func filled(done: Int, total: Int) -> Int {
        guard total > 0, done > 0 else { return 0 }
        if done >= total { return count }
        return min(count - 1, max(1, Int((Double(done) / Double(total) * Double(count)).rounded())))
    }

    var body: some View {
        let filled = PlanSegments.filled(done: done, total: total)
        HStack(spacing: 2) {
            ForEach(0..<PlanSegments.count, id: \.self) { i in
                Capsule()
                    .fill(
                        look.color(
                            i < filled
                                ? (filled == PlanSegments.count ? .success : .accent) : .border)
                    )
                    .frame(width: look.scaled(6), height: look.scaled(3))
            }
        }
        .animation(look.spring(.smooth), value: filled)
        .accessibilityHidden(true)
    }
}

/// A rectangle with rounded top corners; `open` leaves out the bottom edge, for an outline
/// that meets the box below.
struct TopRoundedShape: Shape {
    var radius: CGFloat
    var open = false

    func path(in rect: CGRect) -> Path {
        // The outline is drawn on the half point inside, so the 1 pt line is crisp.
        let r =
            open
            ? rect.insetBy(dx: Tokens.Stroke.hairline / 2, dy: Tokens.Stroke.hairline / 2) : rect
        let radius = min(radius, r.width / 2, r.height)
        var path = Path()
        path.move(to: CGPoint(x: r.minX, y: open ? rect.maxY : r.maxY))
        path.addLine(to: CGPoint(x: r.minX, y: r.minY + radius))
        path.addArc(
            center: CGPoint(x: r.minX + radius, y: r.minY + radius), radius: radius,
            startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
        path.addLine(to: CGPoint(x: r.maxX - radius, y: r.minY))
        path.addArc(
            center: CGPoint(x: r.maxX - radius, y: r.minY + radius), radius: radius,
            startAngle: .degrees(270), endAngle: .degrees(0), clockwise: false)
        path.addLine(to: CGPoint(x: r.maxX, y: open ? rect.maxY : r.maxY))
        if !open { path.closeSubpath() }
        return path
    }
}
