import LowModels
import LowProtocol
import SwiftUI

/// The Context tab (ui-spec 6.1.5): what fills the model's window and what reading it
/// costs. The meter at full width with its two marks, the categories largest first, the
/// facts, the pins, and the commands: "Compact…" and "Clear…" ask first in a popover.
struct ContextPanel: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    static let heading = "Context"
    static let pins = "Pins"
    static let unpin = "Unpin"
    static let compact = "Compact\u{2026}"
    static let clear = "Clear\u{2026}"
    static let reload = "Reload memory files"
    static let report = "Full report"

    var body: some View {
        if let facts = model.contextFacts {
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
                    meter(facts)
                    if !facts.categories.isEmpty { categories(facts) }
                    VStack(spacing: Tokens.Space.sp4) {
                        ForEach(facts.facts) { FactRow(fact: $0) }
                    }
                    pins
                    commands
                }
                .padding(Tokens.Space.sp12)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    private func meter(_ facts: ContextFacts) -> some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            HStack(alignment: .firstTextBaseline) {
                Text(ContextPanel.heading)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: Tokens.Space.sp8)
                Text(facts.epoch)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
            }
            ContextBar(facts: facts)
            Text(facts.usage)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.text))
            if let marks = facts.marks {
                Text(marks)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
            }
        }
    }

    private func categories(_ facts: ContextFacts) -> some View {
        Grid(alignment: .leading, horizontalSpacing: Tokens.Space.sp8, verticalSpacing: 6) {
            ForEach(facts.categories) { category in
                GridRow {
                    Text(category.name)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                    Text(category.value)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.text))
                        .gridColumnAlignment(.trailing)
                    FillLayout(fraction: category.share) {
                        Color.clear
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(look.color(.borderStrong))
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: 4)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(category.name))
                .accessibilityValue(Text(category.value))
            }
        }
    }

    @ViewBuilder private var pins: some View {
        if model.pins?.isEmpty != true {
            VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                Text(ContextPanel.pins)
                    .lowFont(.smallStrong)
                    .foregroundStyle(look.color(.textMuted))
                    .accessibilityAddTraits(.isHeader)
                if let pins = model.pins {
                    ForEach(pins) { pin in
                        HStack(alignment: .center, spacing: Tokens.Space.sp8) {
                            Text("\(pin.id)")
                                .lowFont(.small, tabular: true)
                                .foregroundStyle(look.color(.textMuted))
                            Text(pin.text)
                                .lowFont(.small)
                                .foregroundStyle(look.color(.text))
                                .lineLimit(2)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            IconButton(.close, name: ContextPanel.unpin, size: .small) {
                                Task { await model.unpin(pin.id) }
                            }
                        }
                    }
                } else {
                    Text(ContextFacts.pinsFallback)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
            }
        }
    }

    private var commands: some View {
        // While a turn runs the commands wait for it to end; the tooltips say so.
        let waits = model.busy ? InspectorModel.waitsForTurn : ""
        return FlowLayout(spacing: Tokens.Space.sp8, lineSpacing: Tokens.Space.sp8) {
            LowButton(ContextPanel.compact, size: .small) { model.ask(.compact) }
                .help(waits)
                .lowPopover(isPresented: prompt(.compact)) { ContextPrompt(model: model) }
            LowButton(ContextPanel.clear, size: .small) { model.ask(.clear) }
                .help(waits)
                .lowPopover(isPresented: prompt(.clear)) { ContextPrompt(model: model) }
            LowButton(ContextPanel.reload, size: .small) {
                Task { await model.reloadMemory() }
            }
            .help(waits)
            LowButton(ContextPanel.report, size: .small) {
                Task { await model.fullReport() }
            }
            .help(waits)
        }
    }

    private func prompt(_ command: ContextCommand) -> Binding<Bool> {
        Binding(
            get: { model.contextPrompt == command },
            set: { shown in
                if !shown, model.contextPrompt == command { model.cancelContextPrompt() }
            })
    }
}

/// The context meter at full width (6.1.5): 8 high, radius 4, track `border`, the fill up
/// to `used / window` in `meter_ok`, `meter_warn` or `meter_crit`, and 1 pt marks in
/// `text_disabled` at `warn_at` and `compact_at`.
struct ContextBar: View {
    let facts: ContextFacts
    @Environment(\.look) private var look

    static func fill(_ level: ContextFacts.Level) -> ColorRole {
        switch level {
        case .ok: .meterOk
        case .warning: .meterWarn
        case .critical: .meterCrit
        }
    }

    var body: some View {
        let marks = [facts.warnMark, facts.compactMark].compactMap { $0 }
        ZStack {
            FillLayout(fraction: facts.fill) {
                Track(highContrast: look.palette.highContrast, corner: 4)
                Rectangle().fill(look.color(ContextBar.fill(facts.level)))
            }
            MarkLayout(fractions: marks) {
                ForEach(Array(marks.enumerated()), id: \.offset) { _, _ in
                    Rectangle().fill(look.color(.textDisabled))
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
        .frame(height: 8)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(A11y.context))
        .accessibilityValue(Text(facts.spoken))
    }
}

/// 1 pt lines at fractions of the width, in whole points.
struct MarkLayout: Layout {
    var fractions: [Double]

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(
        in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
    ) {
        for (subview, fraction) in zip(subviews, fractions) {
            let x = (CGFloat(fraction) * bounds.width).rounded()
            subview.place(
                at: CGPoint(x: bounds.minX + min(x, max(0, bounds.width - 1)), y: bounds.minY),
                proposal: ProposedViewSize(width: Tokens.Stroke.hairline, height: bounds.height))
        }
    }
}

/// A label in `small` `text_muted` and its value at the right, tabular.
struct FactRow: View {
    let fact: ContextFacts.Fact
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
            Text(fact.label)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
            Spacer(minLength: Tokens.Space.sp8)
            Text(fact.value)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.text))
                .multilineTextAlignment(.trailing)
                .lineLimit(1)
                .truncationMode(.middle)
                .help(fact.value)
        }
        .accessibilityElement(children: .combine)
    }
}

/// The popover of "Compact…" and "Clear…".
struct ContextPrompt: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    var body: some View {
        if let command = model.contextPrompt {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                Text(model.contextPromptText ?? "")
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Tokens.Space.sp8) {
                    Spacer(minLength: 0)
                    // Clearing takes the conversation out of the model's context: as for
                    // anything that destroys, Cancel is the default (5.11).
                    LowButton("Cancel", size: .small) { model.cancelContextPrompt() }
                        .keyboardShortcut(command == .clear ? .defaultAction : nil)
                    LowButton(command.action, variant: .primary, size: .small) {
                        Task { await model.confirmContextPrompt() }
                    }
                    .keyboardShortcut(command == .compact ? .defaultAction : nil)
                }
            }
        }
    }
}
