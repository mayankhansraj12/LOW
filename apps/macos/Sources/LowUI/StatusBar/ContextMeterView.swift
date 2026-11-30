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

    private func label(_ text: String, _ meter: ContextMeterReading) -> some View {
        Text(text)
            .lowFont(.small, tabular: true)
            .foregroundStyle(look.color(meter.state == .ok ? .textMuted : .text))
            .lineLimit(1)
            .fixedSize()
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
                        // At narrow widths the label yields before the status words: whole,
                        // then the counts alone, then the bar alone (the value says all).
                        ViewThatFits(in: .horizontal) {
                            label(meter.label, meter)
                            if meter.short != meter.label { label(meter.short, meter) }
                            Color.clear.frame(width: 0, height: 0)
                        }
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
            .pressReporting()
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
/// The fill moves to a new value on `smooth`; crossing a mark upwards, the bar pulses once
/// (`pulse_ms`, 1.7 #16).
struct MeterBar: View {
    let meter: ContextMeterReading
    @State private var pulse = false
    @Environment(\.look) private var look

    /// How far up the states a reading is, so a pulse marks only a rise.
    static func rank(_ state: ContextMeterState) -> Int {
        switch state {
        case .ok: 0
        case .warning: 1
        case .critical: 2
        }
    }

    var body: some View {
        let corner: CGFloat = 3
        let colour = look.color(ContextMeterView.fill(meter.state))
        ZStack(alignment: .leading) {
            FillLayout(fraction: 1) {
                Track(highContrast: look.palette.highContrast, corner: corner)
            }
            // What the tray will add (plan-attachments 7.7): after the fill, the same colour
            // at 40 %, `meter_warn` when it would reach `compact_at`.
            MeterFill(fraction: meter.fill + meter.pending, corner: corner)
                .fill(
                    look.color(
                        meter.pendingCompacts ? .meterWarn : ContextMeterView.fill(meter.state)
                    )
                    .opacity(meter.pending > 0 ? 0.4 : 0)
                )
                .animation(look.spring(.smooth), value: meter.pending)
            MeterFill(fraction: meter.fill, corner: corner)
                .fill(colour)
                .animation(look.spring(.smooth), value: meter.fill)
            MarksLayout(marks: [meter.warnMark, meter.compactMark].compactMap { $0 }) {
                Rectangle().fill(look.color(.textDisabled))
                Rectangle().fill(look.color(.textDisabled))
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: corner, style: .continuous))
        .overlay {
            RoundedRectangle(cornerRadius: corner + 1, style: .continuous)
                .stroke(colour, lineWidth: 1.5)
                .scaleEffect(pulse ? 1 : 1.35)
                .opacity(pulse ? 0.9 : 0)
                .allowsHitTesting(false)
        }
        .onChange(of: meter.state) { old, new in
            guard MeterBar.rank(new) > MeterBar.rank(old), !look.reducesMotion else { return }
            pulse = true
            withAnimation(.easeOut(duration: Double(Tokens.Motion.pulseMs) / 1000)) {
                pulse = false
            }
        }
        .accessibilityHidden(true)
    }
}

/// The meter's fill: from the left edge to `fraction` of the width, whole points, radius
/// `corner`; it animates between values.
struct MeterFill: Shape {
    var fraction: Double
    var corner: CGFloat

    var animatableData: Double {
        get { fraction }
        set { fraction = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let width = CGFloat(min(max(fraction, 0), 1)) * rect.width
        return Path(
            roundedRect: CGRect(x: rect.minX, y: rect.minY, width: width, height: rect.height),
            cornerRadius: min(corner, width / 2), style: .continuous)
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
