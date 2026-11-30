import LowModels
import LowProtocol
import SwiftUI

/// The plan shelf (plan-design-pass 2.3): the composer's top shelf while the session has a
/// plan, so the dock is one object. As wide as the box, under its top corners, 28 high,
/// with a `border_subtle` hairline under it. At the left the step's glyph, its place in
/// `text_muted` ("Step 4 of 5 ·") and its text (`small` at weight 500, `text`); at the
/// right the plan's bar, done in `ink` and the live step in `accent`, and `chevron_right`.
/// The whole shelf is a button that opens the inspector on Plan. A new step slides in from
/// below over `base_ms` as the old one leaves upwards.
struct PlanStrip: View {
    let shelf: PlanShelf
    let action: () -> Void
    @Environment(\.look) private var look

    /// The shelf's height.
    static let height: CGFloat = 28

    /// Role, name and value (8.3): a button "Plan", "Step 4 of 5: {step}. 3 done".
    static func descriptor(_ shelf: PlanShelf) -> A11yDescriptor {
        let value =
            shelf.place.isEmpty
            ? shelf.text : "\(shelf.place): \(shelf.text). \(shelf.progress)"
        return A11yDescriptor(.button, A11y.plan, value: value)
    }

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    ZStack(alignment: .leading) {
                        HStack(spacing: Tokens.Space.sp8) {
                            StatusGlyph(todo: shelf.status)
                            words
                        }
                        .id(shelf.line)
                        .transition(
                            .asymmetric(
                                insertion: .move(edge: .bottom).combined(with: .opacity),
                                removal: .move(edge: .top).combined(with: .opacity)))
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .clipped()
                    .animation(look.animation(.base), value: shelf.line)
                    PlanSegments(
                        done: shelf.done, total: shelf.total, live: shelf.status == .inProgress)
                    LowIcon(.chevronRight, size: .mini)
                        .foregroundStyle(look.color(.textMuted))
                }
                .padding(.leading, 14)
                .padding(.trailing, 10)
                .frame(height: look.scaled(PlanStrip.height))
                .background {
                    let shape = TopRoundedShape(radius: Tokens.Radius.xl - Tokens.Stroke.hairline)
                    if state.isPressed {
                        shape.fill(look.layer(.pressed))
                    } else if state.isHovered {
                        shape.fill(look.layer(.hover))
                    }
                }
                .overlay(alignment: .bottom) {
                    Rectangle()
                        .fill(look.color(.borderSubtle))
                        .frame(height: Tokens.Stroke.hairline)
                }
                .contentShape(Rectangle())
                .focusRing(state.isFocused, corner: Tokens.Radius.md, inside: true)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help("\(shelf.line) · \(shelf.progress)")
        .accessibility(PlanStrip.descriptor(shelf))
    }

    /// "Step 4 of 5 · " in `text_muted`, then the step's text in `text`.
    private var words: some View {
        let place = shelf.place.isEmpty ? Text("") : Text(shelf.place + " · ")
        return (place.foregroundStyle(look.color(.textMuted))
            + Text(shelf.text).foregroundStyle(look.color(.text)))
            .lowFont(.small, weight: .medium)
            .lineLimit(1)
            .truncationMode(.tail)
    }
}

/// Five small segments for the share of the plan done (plan-frontier 5.2): the done ones in
/// `ink`, the step in progress in `accent` (the one live thing), the rest in `border`. They
/// fill on the smooth spring.
struct PlanSegments: View {
    let done: Int
    let total: Int
    /// A step is in progress: the segment after the done ones is `accent`.
    var live = false
    @Environment(\.look) private var look

    static let count = 5

    /// How many of the five are filled: none with nothing done, all only when all are.
    static func filled(done: Int, total: Int) -> Int {
        guard total > 0, done > 0 else { return 0 }
        if done >= total { return count }
        return min(count - 1, max(1, Int((Double(done) / Double(total) * Double(count)).rounded())))
    }

    /// The `ink` of plan-design-pass 2.2, mix(`text`, `background`, 0.45): data marks that
    /// are not live. Drawn as `text` at 0.55 until the palette derives the role.
    private var ink: Color { look.color(.text).opacity(0.55) }

    var body: some View {
        let filled = PlanSegments.filled(done: done, total: total)
        HStack(spacing: 2) {
            ForEach(0..<PlanSegments.count, id: \.self) { i in
                Capsule()
                    .fill(
                        i < filled
                            ? ink
                            : i == filled && live ? look.color(.accent) : look.color(.border)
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
