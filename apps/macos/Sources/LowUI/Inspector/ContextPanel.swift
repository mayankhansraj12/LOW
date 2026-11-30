import LowModels
import LowProtocol
import SwiftUI

/// The Context tab (ui-spec 6.1.5, D2-08): what fills the model's window and what reading
/// it costs. The total in `metric`, then one stacked meter, 8 high, its categories'
/// segments in the ink ramp with the two marks; each category a row of a swatch, a label,
/// a value and a share; the facts; the files in context (plan-attachments 7.12); the pins;
/// one soft "Compact…" and a `more` menu with
/// Clear…, Reload memory files and Full report. "Compact…" and "Clear…" ask first in a
/// popover.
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
    /// The `more` menu's name.
    static let more = A11y.moreContextActions

    var body: some View {
        if let facts = model.contextFacts {
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
                    meter(facts)
                    if !facts.categories.isEmpty { categories(facts) }
                    VStack(spacing: Tokens.Space.sp4) {
                        ForEach(facts.facts) { FactRow(fact: $0) }
                    }
                    if let files = model.contextFiles, !files.isEmpty {
                        ContextFilesList(model: model, files: files)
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
                if let compacted = facts.compacted {
                    Text(compacted)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                }
            }
            HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp6) {
                Text(facts.total)
                    .lowFont(.metric)
                    .foregroundStyle(look.color(ContextBar.text(facts.level)))
                Text(facts.totalOf)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
            }
            .accessibilityElement(children: .combine)
            ContextBar(facts: facts)
            if let marks = facts.marks {
                Text(marks)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
            }
        }
    }

    /// A row a category: an 8 x 8 swatch in its segment's colour, the label, the value and
    /// its share of what is used.
    private func categories(_ facts: ContextFacts) -> some View {
        Grid(alignment: .leading, horizontalSpacing: Tokens.Space.sp8, verticalSpacing: 6) {
            ForEach(Array(facts.categories.enumerated()), id: \.element.id) { i, category in
                GridRow {
                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                        .fill(ContextBar.ink(i, look))
                        .frame(width: StackedBar.swatch, height: StackedBar.swatch)
                    Text(category.name)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(category.value)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.text))
                        .gridColumnAlignment(.trailing)
                    Text(category.percent)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .gridColumnAlignment(.trailing)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(category.name))
                .accessibilityValue(Text("\(category.value), \(category.percent)"))
            }
        }
    }

    @ViewBuilder private var pins: some View {
        // The host sends the pins with the session (D7); none: no section.
        if let pins = model.pins, !pins.isEmpty {
            VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                Text(ContextPanel.pins)
                    .lowFont(.smallStrong)
                    .foregroundStyle(look.color(.textMuted))
                    .accessibilityAddTraits(.isHeader)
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
            }
        }
    }

    /// One soft "Compact…", and the rest in a `more` menu. While a turn runs the commands
    /// wait for it to end; the tooltips say so.
    private var commands: some View {
        let waits = model.busy ? InspectorModel.waitsForTurn : ""
        return HStack(spacing: Tokens.Space.sp8) {
            LowButton(ContextPanel.compact, variant: .secondary, size: .small) {
                model.ask(.compact)
            }
            .help(waits)
            .lowPopover(isPresented: prompt(.compact)) { ContextPrompt(model: model) }
            IconButton(.more, name: ContextPanel.more, size: .small, menu: menu(waits))
                .help(waits)
                .lowPopover(isPresented: prompt(.clear)) { ContextPrompt(model: model) }
            Spacer(minLength: 0)
        }
    }

    private func menu(_ waits: String) -> [MenuEntry] {
        let reason = waits.isEmpty ? nil : waits
        return [
            .item(MenuItem(ContextPanel.clear, reason: reason) { model.ask(.clear) }),
            .separator,
            .item(
                MenuItem(ContextPanel.reload, reason: reason) {
                    Task { await model.reloadMemory() }
                }),
            .item(
                MenuItem(ContextPanel.report, reason: reason) {
                    Task { await model.fullReport() }
                }),
        ]
    }

    private func prompt(_ command: ContextCommand) -> Binding<Bool> {
        Binding(
            get: { model.contextPrompt == command },
            set: { shown in
                if !shown, model.contextPrompt == command { model.cancelContextPrompt() }
            })
    }
}

/// The context meter at full width (6.1.5, D2-08): one stacked meter, 8 high, radius 4,
/// its categories' segments (largest first) in the ink ramp over the `border` track, 1 pt
/// apart, up to `used / window`; 1 pt marks in `text_disabled` at `warn_at` and
/// `compact_at`.
struct ContextBar: View {
    let facts: ContextFacts
    @Environment(\.look) private var look

    /// The total's colour by the meter's level: a warning shows in the figure, not in the
    /// bar, whose colours are the categories'.
    static func text(_ level: ContextFacts.Level) -> ColorRole {
        switch level {
        case .ok: .text
        case .warning: .meterWarn
        case .critical: .meterCrit
        }
    }

    /// The colour of the `i`th category: `text` at the ink ramp's `i`th alpha (3.3).
    @MainActor static func ink(_ i: Int, _ look: Look) -> Color {
        let ramp = Tokens.inkRamp
        return look.color(.text).opacity(ramp[min(i, ramp.count - 1)])
    }

    /// The categories as the bar's parts, with the window as the whole.
    static func parts(_ facts: ContextFacts) -> [StackedPart] {
        facts.categories.map { StackedPart($0.name, value: Double($0.tokens), shown: $0.value) }
    }

    var body: some View {
        let marks = [facts.warnMark, facts.compactMark].compactMap { $0 }
        let parts = ContextBar.parts(facts)
        let categorized = parts.reduce(0) { $0 + $1.value }
        // What the categories do not cover of what is used is one more, quiet, part.
        let rest = max(0, Double(facts.usedTokens) - categorized)
        let all = parts + [StackedPart("", value: rest, shown: "")]
        let window = Double(max(facts.windowTokens, facts.usedTokens, 1))
        ZStack(alignment: .leading) {
            Track(highContrast: look.palette.highContrast, corner: 4)
            GeometryReader { geo in
                let widths = StackedBar.segmentWidths(all, total: window, width: geo.size.width)
                HStack(spacing: StackedBar.gap) {
                    ForEach(Array(widths.enumerated()), id: \.offset) { i, w in
                        if w > 0 {
                            Rectangle()
                                .fill(
                                    i < parts.count
                                        ? ContextBar.ink(i, look) : look.color(.borderStrong)
                                )
                                .frame(width: w)
                        }
                    }
                    Spacer(minLength: 0)
                }
            }
            MarkLayout(fractions: marks) {
                ForEach(Array(marks.enumerated()), id: \.offset) { _, _ in
                    Rectangle().fill(look.color(.textDisabled))
                }
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
        .frame(height: look.fixed.stackedBar)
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

/// "Files in context" (plan-attachments 7.12): the head with the total, a row per file of
/// this epoch (its icon, name, facts and tokens), and the fact under them; then "Earlier
/// files", folded, the files a compaction took out of what is sent. A row scrolls the
/// transcript to its message; its menu has Preview, Go to the message, Remove from LOW…,
/// and an earlier file's has Attach again and Go to the message.
struct ContextFilesList: View {
    let model: InspectorModel
    let files: ContextFiles
    @State private var earlierOpen = false
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            if !files.rows.isEmpty { now }
            if !files.earlier.isEmpty { earlier }
        }
    }

    private var earlier: some View {
        Disclosure(
            isExpanded: $earlierOpen, name: files.earlierLabel, value: ContextFiles.earlierDetail
        ) {
            HStack(spacing: Tokens.Space.sp6) {
                Text(files.earlierLabel)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.text))
                Text(ContextFiles.earlierDetail)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
        } content: {
            VStack(spacing: 0) {
                ForEach(files.earlier) { row in
                    ContextFileRowView(model: model, row: row, earlier: true)
                }
            }
        }
    }

    private var now: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .firstTextBaseline) {
                Text(ContextFiles.heading)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: Tokens.Space.sp8)
                Text(files.total)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.text))
            }
            .padding(.bottom, Tokens.Space.sp4)
            ForEach(files.rows) { row in
                ContextFileRowView(model: model, row: row)
            }
            if let fact = files.fact {
                Text(fact)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, Tokens.Space.sp6)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibility(A11yDescriptor(.list, A11y.filesInContext), grouping: .contain)
    }
}

/// One file of the Context tab, `row` high: an icon at 14, the name with a middle ellipsis,
/// the facts in `small` `text_muted`, the tokens at the right.
struct ContextFileRowView: View {
    let model: InspectorModel
    let row: ContextFileRow
    /// An earlier epoch's file: no tokens, and "Attach again" in its menu.
    var earlier = false
    @Environment(\.look) private var look

    var body: some View {
        let card = row.card
        Button {
            model.goToMessage(card)
        } label: {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(card.kind == .image ? .image : .file, size: .small)
                        .foregroundStyle(look.color(.textMuted))
                    Text(card.name)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(card.state == nil ? .text : .textMuted))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .layoutPriority(1)
                    Text(row.facts)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(row.tokensText)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.text))
                }
                .padding(.horizontal, Tokens.Space.sp6)
                .frame(height: look.size.row)
                .contentShape(Rectangle())
                .background {
                    if state.isHovered || state.isFocused {
                        RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                            .fill(look.layer(.hover))
                    }
                }
                .focusRing(state.isFocused, corner: Tokens.Radius.sm)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .help(card.name)
        .lowContextMenu(menu(card))
        .accessibility(A11yDescriptor(.button, card.name, value: row.spoken))
    }

    private func menu(_ card: FileCard) -> [MenuEntry] {
        if earlier {
            return [
                .item(MenuItem("Attach again") { model.attachAgain(card) }),
                .item(MenuItem("Go to the message") { model.goToMessage(card) }),
            ]
        }
        var out: [MenuEntry] = []
        if card.state == nil {
            out.append(
                .item(
                    MenuItem("Preview") {
                        Task {
                            let items = await model.previewItems()
                            let index = items.firstIndex { $0.card.handle == card.handle } ?? 0
                            QuickLook.shared.show(items.map(\.url), at: index)
                        }
                    }))
        }
        out.append(.item(MenuItem("Go to the message") { model.goToMessage(card) }))
        if card.state == nil {
            out.append(
                .item(
                    MenuItem("Remove from LOW…", isDestructive: true) {
                        if MessageFileCard.confirmRemove(card.name) {
                            Task { await model.removeFromLow(card) }
                        }
                    }))
        }
        return out
    }
}
