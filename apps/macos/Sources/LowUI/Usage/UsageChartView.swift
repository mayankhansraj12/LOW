import LowModels
import LowProtocol
import SwiftUI

/// The chart's card (6.13, D2-06): its title names the metric ("Cost by day"; the tiles
/// choose it), the stacking (None, Model, Project, Kind) at the right, the bars over three
/// gridlines (0, half, the highest) labelled in `micro` `text_disabled`, a date under every
/// bar up to 14 bars and every nth beyond; with two series or more the legend, which lists
/// only the series above zero, also filters, and says what it left out.
struct UsageChartCard: View {
    let model: UsageModel
    @State private var cache = UsageChartCache()
    @Environment(\.look) private var look

    var body: some View {
        let series = model.chartSeries
        let legend = model.legendShown
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack(spacing: Tokens.Space.sp12) {
                    Text(model.chartTitle)
                        .lowFont(.uiStrong)
                        .foregroundStyle(look.color(.textStrong))
                        .accessibilityHidden(true)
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
                HStack(alignment: .top, spacing: Tokens.Space.sp6) {
                    UsageGridLabels(lines: UsageGeometry.gridlines(series.top, series.metric))
                    VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                        UsageChart(model: model, cache: cache)
                        UsageDates(keys: model.series.map(\.key))
                    }
                }
                if legend.count > 1 { UsageLegend(model: model, legend: legend) }
                if let foot = model.legendFoot {
                    Text(foot)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }
}

/// The gridlines' labels at the chart's left: the highest at the top, half in the middle,
/// "0" at the baseline, in `micro` `text_disabled`.
struct UsageGridLabels: View {
    let lines: [UsageGeometry.Gridline]
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .trailing, spacing: 0) {
            ForEach(Array(lines.reversed().enumerated()), id: \.offset) { i, line in
                if i > 0 { Spacer(minLength: 0) }
                Text(line.label)
                    .lowFont(.micro, tabular: true)
                    .foregroundStyle(look.color(.textDisabled))
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        .frame(height: UsageChart.height(look))
        .accessibilityHidden(true)
    }
}

/// The dates under the bars: "Mon 23" under every bar up to 14, every nth beyond, each
/// centred under its bar.
struct UsageDates: View {
    let keys: [String]
    @Environment(\.look) private var look

    var body: some View {
        let step = UsageGeometry.dateStep(keys.count)
        GeometryReader { geo in
            let slot = keys.isEmpty ? 0 : geo.size.width / CGFloat(keys.count)
            ForEach(Array(keys.enumerated()), id: \.offset) { i, key in
                if i % step == 0 {
                    Text(UsageGeometry.barDate(key))
                        .lowFont(.micro, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .fixedSize()
                        .position(x: (CGFloat(i) + 0.5) * slot, y: 7)
                }
            }
        }
        .frame(height: 14)
        .accessibilityHidden(true)
    }
}

/// The legend: a list of toggle buttons, a swatch and the series' name in `text`; one
/// turned off hides its series from the bars (its colour stays its own).
struct UsageLegend: View {
    let model: UsageModel
    let legend: [UsageSeries.Segment]
    @Environment(\.look) private var look

    var body: some View {
        let fills = UsageChart.fills(model.chartSeries, look)
        HStack(spacing: Tokens.Space.sp12) {
            ForEach(legend) { seg in
                let shown = !model.hidden.contains(seg.key)
                Button {
                    model.toggleSeries(seg.key)
                } label: {
                    HStack(spacing: Tokens.Space.sp4) {
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(shown ? fills[min(seg.slot, fills.count - 1)] : .clear)
                            .overlay(
                                RoundedRectangle(cornerRadius: 2, style: .continuous)
                                    .strokeBorder(
                                        fills[min(seg.slot, fills.count - 1)], lineWidth: 1)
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

    /// The plot's height.
    @MainActor static func height(_ look: Look) -> CGFloat { look.density == .compact ? 120 : 160 }

    var body: some View {
        let height = Int(UsageChart.height(look))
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
            fills: UsageChart.fills(series, look), hot: UsageChart.hot(series, look),
            grid: look.color(.borderSubtle), hair: look.color(.borderStrong),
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
                model.tip(at: i).map {
                    UsageChartTip(tip: $0, fills: UsageChart.fills(series, look))
                }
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

    /// The bars' colours by slot (D2-06, the accent diet): stacked, the chart's categorical
    /// series; not stacked, the ink ramp, so a single series is `ink`-like and the accent
    /// is kept for the bar under the pointer.
    @MainActor static func fills(_ series: UsageSeries, _ look: Look) -> [Color] {
        let colors = UsageChartColors(look.palette)
        return (0...UsageSeries.otherSlot).map { slot in
            series.stacked
                ? colors.color(slot)
                : slot == 0 && series.legend.count == 1
                    ? look.color(.ink)
                    : look.color(.text).opacity(
                        Tokens.inkRamp[min(slot, Tokens.inkRamp.count - 1)])
        }
    }

    /// The colour of the bar under the pointer: `accent` for a single series, else none
    /// (the others fade instead).
    @MainActor static func hot(_ series: UsageSeries, _ look: Look) -> Color? {
        !series.stacked && series.legend.count == 1 ? look.color(.accent) : nil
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
    /// The fill of each colour slot.
    let fills: [Color]
    /// The bar under the pointer, for a single series; `nil`: the others fade instead.
    let hot: Color?
    let grid: Color
    let hair: Color
    let bandFill: Color

    var animatableData: Double {
        get { grow }
        set { grow = newValue }
    }

    var body: some View {
        Canvas(opaque: false, rendersAsynchronously: false) { ctx, size in
            let h = size.height
            // The gridlines at 0, half and the highest bar.
            for at in [0.0, 0.5, 1.0] {
                let y = (h - 0.5 - (h - 1) * at).rounded(.down) + 0.5
                var line = Path()
                line.move(to: CGPoint(x: 0, y: y))
                line.addLine(to: CGPoint(x: size.width, y: y))
                ctx.stroke(line, with: .color(grid), lineWidth: 1)
            }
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
                let fill: Color
                if let hot, shown == r.bar {
                    fill = hot
                } else {
                    let faded = hot == nil && shown != nil && shown != r.bar
                    fill = fills[min(r.slot, fills.count - 1)].opacity(faded ? 0.55 : 1)
                }
                if r.top {
                    let radius = min(2, rect.width / 2, rect.height)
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
    /// The bars' fills by slot; the chart's categorical colours without it.
    var fills: [Color]?
    @Environment(\.look) private var look

    var body: some View {
        let colors = UsageChartColors(look.palette)
        let fills = fills ?? (0...UsageSeries.otherSlot).map { colors.color($0) }
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(tip.head)
                .lowFont(.smallStrong)
                .foregroundStyle(look.color(.textStrong))
            ForEach(Array(tip.lines.enumerated()), id: \.offset) { _, line in
                HStack(spacing: Tokens.Space.sp6) {
                    if let slot = line.ink?.slot {
                        Capsule().fill(fills[min(slot, fills.count - 1)]).frame(
                            width: 10, height: 2)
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
