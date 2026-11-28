import LowModels
import LowProtocol
import SwiftUI

/// The context meter (5.18): a button 20 high, side padding 6, radius `r.xs`, with a bar
/// 56 x 6 and a label in `small` `text_muted`, tabular. From `warn_at` the bar turns
/// `meter_warn` and an `alert` glyph in `warning` comes before it; from `compact_at`
/// `meter_crit`, the glyph in `error`; in both the label is in `text`. Hover: the `hover`
/// layer. A click or Enter opens the context popover.
struct ContextMeterView: View {
    let model: StatusModel
    @State private var isOpen = false
    @Environment(\.look) private var look

    /// The bar's fill for a state.
    static func fill(_ state: ContextMeterState) -> ColorRole {
        switch state {
        case .ok: .meterOk
        case .warning: .meterWarn
        case .critical: .meterCrit
        }
    }

    /// The colour of the `alert` glyph before the bar, when there is one.
    static func alert(_ state: ContextMeterState) -> ColorRole? {
        switch state {
        case .ok: nil
        case .warning: .warning
        case .critical: .error
        }
    }

    /// Role, name and value (8.3): a button "Context", its value the meter's spoken text.
    static func descriptor(_ meter: ContextMeterReading) -> A11yDescriptor {
        A11yDescriptor(.button, A11y.context, value: meter.spoken)
    }

    var body: some View {
        if let meter = model.meter {
            Button {
                isOpen = true
            } label: {
                Interactive(isSelected: isOpen) { state in
                    HStack(spacing: Tokens.Space.sp6) {
                        if let alert = ContextMeterView.alert(meter.state) {
                            LowIcon(.alert, size: .mini).foregroundStyle(look.color(alert))
                        }
                        MeterBar(meter: meter)
                            .frame(width: look.fixed.meterBarW, height: look.fixed.meterBarH)
                        Text(meter.label)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(meter.state == .ok ? .textMuted : .text))
                            .lineLimit(1)
                            .fixedSize()
                    }
                    .padding(.horizontal, Tokens.Space.sp6)
                    .frame(height: look.scaled(20))
                    .background {
                        if state.isPressed || state.isHovered || state.isSelected {
                            RoundedRectangle(cornerRadius: Tokens.Radius.xs, style: .continuous)
                                .fill(look.layer(state.isPressed ? .pressed : .hover))
                        }
                    }
                    .focusRing(state.isFocused, corner: Tokens.Radius.xs)
                }
            }
            .buttonStyle(PressReporting())
            .focusEffectDisabled()
            .activatesOnEnter { isOpen = true }
            .help(meter.label)
            .accessibility(ContextMeterView.descriptor(meter))
            .lowPopover(isPresented: $isOpen, arrowEdge: .top) {
                ContextPopover(model: model) { isOpen = false }
            }
        }
    }
}

/// The meter's bar, as wide and high as it is offered: track `border`, the fill up to
/// `used / window` in the state's colour, radius 3, and two 1 pt marks in `text_disabled`
/// at `warn_at` and `compact_at`. In the high-contrast profile the track is an outline.
struct MeterBar: View {
    let meter: ContextMeterReading
    @Environment(\.look) private var look

    var body: some View {
        let corner: CGFloat = 3
        ZStack(alignment: .leading) {
            FillLayout(fraction: meter.fill) {
                Track(highContrast: look.palette.highContrast, corner: corner)
                RoundedRectangle(cornerRadius: corner, style: .continuous)
                    .fill(look.color(ContextMeterView.fill(meter.state)))
            }
            MarksLayout(marks: [meter.warnMark, meter.compactMark].compactMap { $0 }) {
                Rectangle().fill(look.color(.textDisabled))
                Rectangle().fill(look.color(.textDisabled))
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: corner, style: .continuous))
        .accessibilityHidden(true)
    }
}

/// 1 pt marks at fractions of the width, one child each, the whole height.
struct MarksLayout: Layout {
    var marks: [Double]

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (index, subview) in subviews.enumerated() {
            guard index < marks.count else {
                subview.place(at: bounds.origin, proposal: .zero)
                continue
            }
            let x = (CGFloat(marks[index]) * bounds.width).rounded() - Tokens.Stroke.hairline / 2
            subview.place(
                at: CGPoint(x: bounds.minX + x, y: bounds.minY),
                proposal: ProposedViewSize(width: Tokens.Stroke.hairline, height: bounds.height))
        }
    }
}
