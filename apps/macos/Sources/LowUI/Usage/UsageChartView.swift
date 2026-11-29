import LowModels
import LowProtocol
import SwiftUI

/// The chart's card (6.13): the metric (Cost, Tokens, Cache, Requests) and the stacking
/// (None, Model, Project, Kind), the max label at the top right, the bars, the first and
/// last dates below, and, with two series or more, the legend, which also filters.
struct UsageChartCard: View {
    let model: UsageModel
    @State private var cache = UsageChartCache()
    @Environment(\.look) private var look

    var body: some View {
        let series = model.chartSeries
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack(spacing: Tokens.Space.sp12) {
                    Segmented(
                        UsageOutline.chart,
                        selection: Binding(get: { model.metric }, set: { model.setMetric($0) }),
                        segments: UsageModel.Metric.allCases.map { Segment($0, $0.label) })
                    Spacer(minLength: Tokens.Space.sp8)
                    Text("Stack by")
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .accessibilityHidden(true)
                    Segmented(
                        UsageOutline.stackBy,
                        selection: Binding(get: { model.stack }, set: { model.setStack($0) }),
                        segments: UsageModel.Stack.allCases.map { Segment($0, $0.label) })
                }
                HStack {
                    Spacer()
                    if let label = maxLabel(series) {
                        Text(label)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                            .accessibilityHidden(true)
                    }
                }
                UsageChart(model: model, cache: cache)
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
                if series.legend.count > 1 { UsageLegend(model: model, legend: series.legend) }
            }
        }
    }

    /// "$0.534 max".
    private func maxLabel(_ s: UsageSeries) -> String? {
        s.highest.map {
            UsageWords.chartValue($0.value, s.metric) + " max"
        }
    }
}

/// The legend: a list of toggle buttons, a swatch and the series' name in `text`; one
/// turned off hides its series from the bars (its colour stays its own).
struct UsageLegend: View {
    let model: UsageModel
    let legend: [UsageSeries.Segment]
    @Environment(\.look) private var look

    var body: some View {
        let colors = UsageChartColors(look.palette)
        HStack(spacing: Tokens.Space.sp12) {
            ForEach(legend) { seg in
                let shown = !model.hidden.contains(seg.key)
                Button {
                    model.toggleSeries(seg.key)
                } label: {
                    HStack(spacing: Tokens.Space.sp4) {
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(shown ? colors.color(seg.slot) : .clear)
                            .overlay(
                                RoundedRectangle(cornerRadius: 2, style: .continuous)
                                    .strokeBorder(colors.color(seg.slot), lineWidth: 1)
                            )
                            .frame(width: 10, height: 10)
                        Text(seg.label)
                            .lowFont(.small)
                            .foregroundStyle(look.color(shown ? .text : .textMuted))
                            .lineLimit(1)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibility(
                    A11yDescriptor(.toggleButton, seg.label, state: shown ? .pressed : []),
                    grouping: .combine)
            }
            Spacer(minLength: 0)
        }
        .accessibility(A11yDescriptor(.list, UsageOutline.legend), grouping: .contain)
    }
}

/// The bars, in one `Canvas` (no Swift Charts). The geometry comes from `UsageChartCache`;
/// the crosshair and the tooltip change only when the hovered bucket does. A drag selects
/// buckets and narrows the range to them (Esc undoes it); a click narrows to one. One
/// focus stop: Left and Right move, Enter narrows. The bars grow from the baseline on
/// first show and when the range changes (1.7 #18), and at no other time.
struct UsageChart: View {
    let model: UsageModel
    let cache: UsageChartCache
    @State private var hovered: Int?
    @State private var selected: Int?
    @State private var drag: (from: Int, to: Int)?
    /// The entrance: 0 before the bars of a range first show, 1 once grown.
    @State private var grow: Double = 0
    @State private var grownFor: String?
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    var body: some View {
        let height = Int(look.density == .compact ? 120 : 160)
        // The width comes with the layout, so the first frame already has its bars.
        GeometryReader { geo in
            chart(width: Int(geo.size.width.rounded(.down)), height: height)
        }
        .frame(height: CGFloat(height))
        .frame(maxWidth: .infinity)
        .accessibility(
            A11yDescriptor(
                .image, model.chartName,
                value: (focused ? selected.flatMap { model.tip(at: $0)?.spoken } : nil) ?? ""),
            grouping: .combine
        )
        .onAppear { enter() }
        .onChange(of: model.version) { enter() }
        .onChange(of: rangeKey) {
            // The old range's bars go at once; the new ones grow when they come.
            if !look.reducesMotion, model.summary != nil { grow = 0 }
        }
    }

    private func chart(width: Int, height: Int) -> some View {
        let made = cache.bars(
            model.series, groups: model.seriesGroups, version: model.version,
            metric: model.metric, hidden: model.hidden, now: model.reprice, width: width,
            height: height)
        let bars = made.bars
        let series = made.series
        let shown = hovered ?? (focused ? selected : nil)
        return UsageBarsCanvas(
            bars: bars, grow: grow, shown: shown,
            band: drag.map { (min($0.from, $0.to), max($0.from, $0.to)) },
            colors: UsageChartColors(look.palette), hair: look.color(.borderStrong),
            bandFill: look.layer(.selected)
        )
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
        .gesture(
            DragGesture(minimumDistance: 0)
                .onChanged { g in
                    guard let start = bars.bar(atX: g.startLocation.x) else { return }
                    let end = bars.bar(atX: min(max(0, g.location.x), Double(width - 1))) ?? start
                    if abs(g.translation.width) >= 4, drag?.from != start || drag?.to != end {
                        drag = (start, end)
                    }
                    if hovered != end { hovered = end }
                }
                .onEnded { g in
                    defer { drag = nil }
                    let keys = series.keys
                    if let d = drag, d.from != d.to {
                        model.narrow(from: keys[d.from], to: keys[d.to])
                    } else if let i = bars.bar(atX: g.startLocation.x) {
                        model.narrow(to: keys[i])
                    }
                }
        )
        .overlay(alignment: .topLeading) {
            if let i = shown, series.keys.indices.contains(i) {
                model.tip(at: i).map { UsageChartTip(tip: $0) }
                    .fixedSize()
                    .offset(x: tipX(bars, i, width: width), y: 4)
                    .allowsHitTesting(false)
            }
        }
        .focusable(interactions: .activate)
        .focused($focused)
        .focusEffectDisabled()
        .focusRing(focused, corner: Tokens.Radius.sm)
        .onKeyPress(keys: [.leftArrow, .rightArrow, .return]) { press in
            let keys = series.keys
            guard !keys.isEmpty else { return .ignored }
            let last = keys.count - 1
            switch press.key {
            case .leftArrow: selected = max(0, (selected ?? last + 1) - 1)
            case .rightArrow: selected = min(last, (selected ?? -1) + 1)
            default:
                if let i = selected { model.narrow(to: keys[i]) }
            }
            return .handled
        }
    }

    /// What the entrance is played for: the range, or the days narrowed to.
    private var rangeKey: String {
        model.rangeShown?.rawValue ?? "\(model.query.from ?? "")…\(model.query.to ?? "")"
    }

    /// Grow the bars once for each range shown, then stop.
    private func enter() {
        guard model.summary != nil else { return }
        guard grownFor != rangeKey || grow < 1 else { return }
        grownFor = rangeKey
        guard !look.reducesMotion else {
            grow = 1
            return
        }
        var t = Transaction(
            animation: .linear(duration: Double(UsageBars.Tokens.growMs) / 1000))
        t[UsageGrowKey.self] = true
        withTransaction(t) { grow = 1 }
    }

    private func tipX(_ bars: UsageBars, _ i: Int, width: Int) -> Double {
        let x = bars.center(i) + 12
        let room = Double(width) - 220
        return x > room ? max(0, bars.center(i) - 232) : x
    }
}

/// The canvas itself, animatable by `grow` so the entrance redraws only while it runs.
struct UsageBarsCanvas: View, @preconcurrency Animatable {
    let bars: UsageBars
    var grow: Double
    let shown: Int?
    let band: (Int, Int)?
    let colors: UsageChartColors
    let hair: Color
    let bandFill: Color

    var animatableData: Double {
        get { grow }
        set { grow = newValue }
    }

    var body: some View {
        let fills = (0...UsageSeries.otherSlot).map { colors.color($0) }
        Canvas(opaque: false, rendersAsynchronously: false) { ctx, size in
            let h = size.height
            if let (a, b) = band {
                let x0 = Double(a) * bars.slot
                let x1 = Double(b + 1) * bars.slot
                ctx.fill(
                    Path(CGRect(x: x0, y: 0, width: x1 - x0, height: h)), with: .color(bandFill))
            }
            if let i = shown {
                let x = bars.center(i).rounded(.down) + 0.5
                var line = Path()
                line.move(to: CGPoint(x: x, y: 0))
                line.addLine(to: CGPoint(x: x, y: h))
                ctx.stroke(line, with: .color(hair), lineWidth: 1)
            }
            for r in bars.rects {
                let g = UsageBars.grown(r.bar, of: bars.count, progress: grow)
                guard g > 0 else { continue }
                let y = h - (h - Double(r.y)) * g
                let rect = CGRect(
                    x: Double(r.x), y: y, width: Double(r.width), height: Double(r.height) * g)
                let faded = shown != nil && shown != r.bar
                let fill = fills[min(r.slot, fills.count - 1)].opacity(faded ? 0.55 : 1)
                if r.top {
                    let radius = min(4, rect.width / 2, rect.height)
                    ctx.fill(
                        UnevenRoundedRectangle(
                            topLeadingRadius: radius, topTrailingRadius: radius, style: .continuous
                        ).path(in: rect), with: .color(fill))
                } else {
                    ctx.fill(Path(rect), with: .color(fill))
                }
            }
        }
    }
}

/// The tooltip of a bucket (`low_view::usage::bucket_tip`): when, then a row for every
/// series at that bucket, each keyed by a short stroke of its colour, then the total.
struct UsageChartTip: View {
    let tip: UsageTip
    @Environment(\.look) private var look

    var body: some View {
        let colors = UsageChartColors(look.palette)
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(tip.head)
                .lowFont(.smallStrong)
                .foregroundStyle(look.color(.textStrong))
            ForEach(Array(tip.lines.enumerated()), id: \.offset) { _, line in
                HStack(spacing: Tokens.Space.sp6) {
                    if let slot = line.ink?.slot {
                        Capsule().fill(colors.color(slot)).frame(width: 10, height: 2)
                    } else {
                        Color.clear.frame(width: 10, height: 2)
                    }
                    if !line.value.isEmpty {
                        Text(line.value)
                            .lowFont(.smallStrong, tabular: true)
                            .foregroundStyle(look.color(.textStrong))
                    }
                    Text(line.name)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                }
            }
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp8)
        .frame(maxWidth: 260, alignment: .leading)
        .floatingSurface(.overlay, corner: Tokens.Radius.sm)
        .accessibilityHidden(true)
    }
}
