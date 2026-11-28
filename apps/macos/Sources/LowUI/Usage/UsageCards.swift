import LowModels
import LowProtocol
import SwiftUI

/// The totals card: five cells, the value in `title` and its note in `small` `text_muted`,
/// then one line per class that has usage. The plan line ends with "See your limits"; the
/// no-price line with "Add a price…".
struct UsageTotalsCard: View {
    let model: UsageModel
    @State private var addingPrice = false
    @Environment(\.look) private var look

    var body: some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                HStack(alignment: .top, spacing: Tokens.Space.sp16) {
                    ForEach(model.cells) { cell in
                        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                            Text(cell.label)
                                .lowFont(.small)
                                .foregroundStyle(look.color(.textMuted))
                            Text(cell.value)
                                .lowFont(.title, tabular: true)
                                .foregroundStyle(look.color(.textStrong))
                                .lineLimit(1)
                                .accessibilityHidden(true)
                            Text(cell.note.isEmpty ? " " : cell.note)
                                .lowFont(.small, tabular: true)
                                .foregroundStyle(look.color(.textMuted))
                                .lineLimit(1)
                                .accessibilityHidden(true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel(Text(cell.label))
                        .accessibilityValue(
                            Text(
                                [cell.value, cell.note].filter { !$0.isEmpty }.joined(
                                    separator: ", ")))
                    }
                }
                if let plan = model.planAtAPI {
                    Text(plan)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                }
                let lines = model.classLines
                if !lines.isEmpty {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                        ForEach(lines) { line in classLine(line) }
                        if lines.contains(where: { $0.kind == .plan }) {
                            Button(UsageWords.seeLimits) { model.openLimits() }
                                .buttonStyle(.link)
                                .lowFont(.small)
                                .accessibilityAddTraits(.isLink)
                                .padding(.leading, Tokens.Space.sp24)
                        }
                    }
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(UsageOutline.totals)
    }

    private func classLine(_ line: UsageModel.ClassLine) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowIcon(icon(line.kind), size: .small)
                .foregroundStyle(look.color(.textMuted))
                .accessibilityHidden(true)
            Text(line.label)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
            if let detail = line.detail {
                Text("· " + detail)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
            }
            Spacer(minLength: Tokens.Space.sp8)
            if line.kind == .noPrice, let snippet = model.priceSnippet {
                LowButton(UsageWords.addPrice, size: .small) { addingPrice = true }
                    .lowPopover(isPresented: $addingPrice) {
                        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                            Text(snippet)
                                .lowFont(.codeSmall)
                                .foregroundStyle(look.color(.text))
                                .textSelection(.enabled)
                                .fixedSize()
                            HStack(spacing: Tokens.Space.sp8) {
                                LowButton(UsageWords.copy, size: .small) { model.copySnippet() }
                                LowButton(UsageWords.openConfig, variant: .ghost, size: .small) {
                                    model.openConfig()
                                }
                            }
                        }
                    }
            }
        }
    }

    private func icon(_ kind: UsageModel.ClassLine.Kind) -> Icon {
        switch kind {
        case .local: .chip
        case .plan: .cloud
        case .noPrice: .info
        }
    }
}

/// The chart's card: Cost or Tokens, the max at the top right, the bars, and the first and
/// last dates below.
struct UsageChartCard: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        @Bindable var model = model
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack {
                    Segmented(
                        UsageOutline.chart, selection: $model.metric,
                        segments: UsageModel.Metric.allCases.map { Segment($0, $0.label) })
                    Spacer()
                    if let top = model.highest {
                        Text(maxLabel(top.value))
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                            .accessibilityHidden(true)
                    }
                }
                UsageChart(model: model)
                if let first = model.series.first?.key, let last = model.series.last?.key {
                    HStack {
                        Text(UsageWords.bucketStart(first))
                        Spacer()
                        Text(UsageWords.bucketStart(last))
                    }
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .accessibilityHidden(true)
                }
                if model.metric == .tokens { legend }
            }
        }
    }

    private func maxLabel(_ v: Double) -> String {
        (model.metric == .cost ? UsageWords.money(v) : UsageWords.tokens(Int(v))) + " max"
    }

    /// The memory-fit bar's legend (5.10): cached read, fresh input, written.
    private var legend: some View {
        HStack(spacing: Tokens.Space.sp12) {
            swatch(.tool, "cached read")
            swatch(.accent, "fresh input")
            swatch(.user, "written")
        }
        .accessibilityHidden(true)
    }

    private func swatch(_ role: ColorRole, _ label: String) -> some View {
        HStack(spacing: Tokens.Space.sp4) {
            Rectangle().fill(look.color(role)).frame(width: 8, height: 8)
            Text(label).lowFont(.micro).foregroundStyle(look.color(.textMuted))
        }
    }
}

/// The bars, in one `Canvas` (no Swift Charts, no animation). The geometry comes from
/// `UsageChartCache`; the tooltip changes only when the hovered bar does. One focus stop:
/// Left and Right move, Enter narrows the range to the bar, as a click does.
struct UsageChart: View {
    let model: UsageModel
    @State private var cache = UsageChartCache()
    @State private var width = 0
    @State private var hovered: Int?
    @State private var selected: Int?
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    var body: some View {
        let height = Int(look.density == .compact ? 96 : 120)
        let bars = cache.bars(
            model.series, version: model.version, metric: model.metric, width: width,
            height: height)
        let colors = Colors(look)
        let shown = hovered ?? (focused ? selected : nil)
        Canvas(opaque: false, rendersAsynchronously: false) { ctx, _ in
            for r in bars.rects {
                let rect = CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
                let faded = shown != nil && shown != r.bar
                ctx.fill(
                    Path(rect), with: .color(colors.of(r.part).opacity(faded ? 0.55 : 1)))
            }
        }
        .frame(height: CGFloat(height))
        .frame(maxWidth: .infinity)
        .onGeometryChange(for: Int.self) {
            Int($0.size.width.rounded(.down))
        } action: {
            width = $0
        }
        .contentShape(Rectangle())
        .onContinuousHover { phase in
            switch phase {
            case .active(let p):
                let i = bars.bar(atX: p.x)
                if i != hovered { hovered = i }
            case .ended:
                if hovered != nil { hovered = nil }
            }
        }
        .onTapGesture { p in
            if let i = bars.bar(atX: p.x) { model.narrow(to: bars.keys[i]) }
        }
        .overlay(alignment: .topLeading) {
            if let i = shown, bars.keys.indices.contains(i) {
                TooltipView(tip(bars, i))
                    .fixedSize()
                    .offset(x: min(max(0, Double(i) * bars.slot), Double(max(0, width - 160))))
                    .allowsHitTesting(false)
            }
        }
        .focusable(interactions: .activate)
        .focused($focused)
        .focusEffectDisabled()
        .focusRing(focused, corner: Tokens.Radius.sm)
        .onKeyPress(keys: [.leftArrow, .rightArrow, .return]) { press in
            guard !bars.keys.isEmpty else { return .ignored }
            let last = bars.keys.count - 1
            switch press.key {
            case .leftArrow: selected = max(0, (selected ?? last + 1) - 1)
            case .rightArrow: selected = min(last, (selected ?? -1) + 1)
            default:
                if let i = selected { model.narrow(to: bars.keys[i]) }
            }
            return .handled
        }
        .accessibility(A11yDescriptor(.image, model.chartName), grouping: .combine)
    }

    private func tip(_ bars: UsageBars, _ i: Int) -> String {
        let value =
            model.metric == .cost
            ? UsageWords.money(bars.values[i]) : "\(UsageWords.tokens(Int(bars.values[i]))) tokens"
        return "\(UsageWords.bucketLabel(bars.keys[i])) · \(value)"
    }

    /// The bars' colours in the look: cost and fresh input `accent`, cached read `tool`,
    /// written `user`.
    struct Colors {
        let accent: Color
        let tool: Color
        let user: Color

        init(_ look: Look) {
            accent = look.color(.accent)
            tool = look.color(.tool)
            user = look.color(.user)
        }

        func of(_ part: UsageBars.Part) -> Color {
            switch part {
            case .cost, .fresh: accent
            case .cached: tool
            case .written: user
            }
        }
    }
}
