import LowModels
import LowProtocol
import SwiftUI

/// "Where it went" and, for Year and All, "When you work", side by side when both show.
struct UsageInsights: View {
    let model: UsageModel

    var body: some View {
        let rows = model.whereRows
        let calendar = model.calendar
        if !rows.isEmpty || calendar != nil {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .top, spacing: Tokens.Space.sp12) { cards(rows, calendar) }
                VStack(alignment: .leading, spacing: Tokens.Space.sp12) { cards(rows, calendar) }
            }
        }
    }

    @ViewBuilder private func cards(_ rows: [UsageWhereRow], _ calendar: UsageCalendar?)
        -> some View
    {
        if !rows.isEmpty { UsageWhereCard(model: model, rows: rows).frame(minWidth: 360) }
        if let calendar { UsageCalendarCard(model: model, calendar: calendar).frame(minWidth: 640) }
    }
}

/// The card's title, in `small_strong` `text_muted`; hidden from assistive technology,
/// which hears the list's or the group's name instead.
private struct UsageCardTitle: View {
    let text: String
    @Environment(\.look) private var look

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .lowFont(.smallStrong)
            .foregroundStyle(look.color(.textMuted))
            .accessibilityHidden(true)
    }
}

/// "Where it went": the grouping's rows by the chart's metric, largest first, as
/// horizontal bars drawn in one `Canvas` behind the rows. A click filters, as the table's
/// row does.
struct UsageWhereCard: View {
    let model: UsageModel
    let rows: [UsageWhereRow]
    @State private var hovered: String?
    @Environment(\.look) private var look

    static let labelWidth: CGFloat = 140
    static let valueWidth: CGFloat = 112
    static let barHeight: CGFloat = 8

    var body: some View {
        let rowHeight = look.size.row
        let colors = UsageChartColors(look.palette)
        // The accent diet (D2-06): stacked, a row wears its series' colour; else `ink`, the
        // hovered row `accent`.
        let stacked = model.chartSeries.stacked
        let ink = look.color(.ink)
        let accent = look.color(.accent)
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                UsageCardTitle(A11y.whereItWent)
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(rows) { row in rowView(row, height: rowHeight) }
                }
                .background {
                    Canvas(opaque: false, rendersAsynchronously: false) { ctx, size in
                        let x0 = Self.labelWidth + Tokens.Space.sp8
                        let room = max(0, size.width - x0 - Self.valueWidth - Tokens.Space.sp8)
                        for (i, row) in rows.enumerated() where row.fraction > 0 {
                            let w = max(2, (room * row.fraction).rounded(.down))
                            let y = (Double(i) * rowHeight + (rowHeight - Self.barHeight) / 2)
                                .rounded(.down)
                            let rect = CGRect(x: x0, y: y, width: w, height: Self.barHeight)
                            let faded = hovered != nil && hovered != row.id
                            let fill =
                                stacked
                                ? colors.color(row.slot).opacity(faded ? 0.55 : 1)
                                : hovered == row.id ? accent : ink
                            ctx.fill(
                                UnevenRoundedRectangle(
                                    bottomTrailingRadius: min(4, w / 2),
                                    topTrailingRadius: min(4, w / 2), style: .continuous
                                ).path(in: rect),
                                with: .color(fill))
                        }
                    }
                    .accessibilityHidden(true)
                }
            }
        }
        .accessibility(A11yDescriptor(.list, A11y.whereItWent), grouping: .contain)
    }

    private func rowView(_ row: UsageWhereRow, height: CGFloat) -> some View {
        Button {
            model.choose(row.row)
        } label: {
            HStack(spacing: Tokens.Space.sp8) {
                Text(row.label)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.text))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .frame(width: Self.labelWidth, alignment: .leading)
                Spacer(minLength: 0)
                Text(row.text)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.text))
                    .lineLimit(1)
                    .frame(width: Self.valueWidth, alignment: .trailing)
            }
            .frame(height: height)
            .background(hovered == row.id ? look.layer(.hover) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { on in
            if on { hovered = row.id } else if hovered == row.id { hovered = nil }
        }
        .accessibility(A11yDescriptor(.button, row.label, value: row.spoken), grouping: .combine)
    }
}

/// "When you work": 53 weeks of days, a column a week from Monday, four strengths of the
/// chart's metric in one hue (`[chart]` series 1), empty days in `border_subtle`. One
/// `Canvas`, at most 371 cells. One focus stop: the arrows move a day or a week, Enter or
/// a click narrows the range to the day.
struct UsageCalendarCard: View {
    let model: UsageModel
    let calendar: UsageCalendar
    @State private var width: CGFloat = 0
    @State private var hovered: Int?
    @State private var selected: Int?
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    static let gap: CGFloat = 2
    static let gutter: CGFloat = 24
    static let monthRow: CGFloat = 14

    private var cell: CGFloat {
        let room = width - Self.gutter - Self.gap * CGFloat(UsageCalendar.weeks - 1)
        return max(4, min(12, (room / CGFloat(UsageCalendar.weeks)).rounded(.down)))
    }

    var body: some View {
        let c = cell
        let colors = UsageChartColors(look.palette)
        let ink = colors.color(0)
        let empty = look.color(.borderSubtle)
        let muted = look.color(.textMuted)
        let shown = hovered ?? (focused ? selected : nil)
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                UsageCardTitle(A11y.whenYouWork)
                Canvas(opaque: false, rendersAsynchronously: false) { ctx, _ in
                    let step = c + Self.gap
                    for m in calendar.months {
                        ctx.draw(
                            Text(m.label).font(.system(size: 10)).foregroundStyle(muted),
                            at: CGPoint(x: Self.gutter + CGFloat(m.column) * step, y: 0),
                            anchor: .topLeading)
                    }
                    for (row, day) in [(0, "Mon"), (2, "Wed"), (4, "Fri")] {
                        ctx.draw(
                            Text(day).font(.system(size: 9)).foregroundStyle(muted),
                            at: CGPoint(x: 0, y: Self.monthRow + CGFloat(row) * step + c / 2),
                            anchor: .leading)
                    }
                    let opacity: [Double] = [1, 0.3, 0.55, 0.8, 1]
                    for (i, cell) in calendar.cells.enumerated() {
                        let rect = CGRect(
                            x: Self.gutter + CGFloat(cell.column) * step,
                            y: Self.monthRow + CGFloat(cell.row) * step, width: c, height: c)
                        let fill = cell.level == 0 ? empty : ink.opacity(opacity[cell.level])
                        ctx.fill(Path(roundedRect: rect, cornerRadius: 2), with: .color(fill))
                        if i == shown {
                            ctx.stroke(
                                Path(roundedRect: rect.insetBy(dx: -1, dy: -1), cornerRadius: 3),
                                with: .color(look.color(.textStrong)), lineWidth: 1)
                        }
                    }
                }
                .frame(height: Self.monthRow + 7 * (c + Self.gap))
                .frame(maxWidth: .infinity)
                .onGeometryChange(for: CGFloat.self) {
                    $0.size.width
                } action: {
                    width = $0
                }
                .contentShape(Rectangle())
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let p):
                        let i = index(at: p, cell: c)
                        if i != hovered { hovered = i }
                    case .ended:
                        if hovered != nil { hovered = nil }
                    }
                }
                .onTapGesture { p in
                    if let i = index(at: p, cell: c) { model.narrow(to: calendar.cells[i].key) }
                }
                .overlay(alignment: .topLeading) {
                    if let i = shown, calendar.cells.indices.contains(i) {
                        let day = calendar.cells[i]
                        TooltipView(calendar.day(day))
                            .fixedSize()
                            .offset(
                                x: min(
                                    Self.gutter + CGFloat(day.column) * (c + Self.gap),
                                    max(0, width - 180)),
                                y: Self.monthRow + CGFloat(day.row + 1) * (c + Self.gap) + 4
                            )
                            .allowsHitTesting(false)
                    }
                }
                .focusable(interactions: .activate)
                .focused($focused)
                .focusEffectDisabled()
                .focusRing(focused, corner: Tokens.Radius.sm)
                .onKeyPress(keys: [.leftArrow, .rightArrow, .upArrow, .downArrow, .return]) {
                    press in
                    let last = calendar.cells.count - 1
                    guard last >= 0 else { return .ignored }
                    let at = selected ?? last
                    switch press.key {
                    case .leftArrow: selected = max(0, at - 7)
                    case .rightArrow: selected = min(last, at + 7)
                    case .upArrow: selected = max(0, at - 1)
                    case .downArrow: selected = min(last, at + 1)
                    default:
                        model.narrow(to: calendar.cells[at].key)
                    }
                    return .handled
                }
                .accessibility(
                    A11yDescriptor(.image, A11y.whenYouWork, value: calendar.spoken),
                    grouping: .combine)
                legend(ink: ink, empty: empty)
            }
        }
    }

    private func index(at p: CGPoint, cell c: CGFloat) -> Int? {
        let step = c + Self.gap
        let col = Int(((p.x - Self.gutter) / step).rounded(.down))
        let row = Int(((p.y - Self.monthRow) / step).rounded(.down))
        guard p.x >= Self.gutter, p.y >= Self.monthRow, (0..<7).contains(row), col >= 0 else {
            return nil
        }
        let i = col * 7 + row
        return calendar.cells.indices.contains(i) ? i : nil
    }

    private func legend(ink: Color, empty: Color) -> some View {
        HStack(spacing: Tokens.Space.sp4) {
            Spacer(minLength: 0)
            Text("Less")
            RoundedRectangle(cornerRadius: 2).fill(empty).frame(width: 10, height: 10)
            ForEach([0.3, 0.55, 0.8, 1], id: \.self) { o in
                RoundedRectangle(cornerRadius: 2).fill(ink.opacity(o)).frame(width: 10, height: 10)
            }
            Text("More")
        }
        .lowFont(.micro)
        .foregroundStyle(look.color(.textMuted))
        .accessibilityHidden(true)
    }
}

/// Cache health (6.13, plan-frontier 3.4.5): the share of input cached, the misses that
/// could have been avoided and what they re-read; a bar of the input (cached, uncached,
/// cache writes) with the exact figures; how much of what was expected from the cache was
/// cached; what the cache saved; and the misses by reason. "What is this?" explains.
struct UsageCacheCard: View {
    let health: UsageCacheHealth
    @State private var explaining = false
    @Environment(\.look) private var look

    var body: some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                    UsageCardTitle(A11y.cacheHealth)
                    Spacer(minLength: Tokens.Space.sp8)
                    LowButton(UsageWords.whatIsThis, variant: .ghost, size: .small) {
                        explaining = true
                    }
                    .lowPopover(isPresented: $explaining) { UsageCacheExplainer() }
                }
                Text(health.line)
                    .lowFont(.ui, tabular: true)
                    .foregroundStyle(look.color(.textStrong))
                    .accessibilityHidden(true)
                UsageInputBar(parts: health.parts, look: look)
                    .frame(height: UsageInputBar.height)
                    .accessibilityHidden(true)
                HStack(spacing: Tokens.Space.sp12) {
                    ForEach(health.parts) { part in
                        HStack(spacing: Tokens.Space.sp4) {
                            RoundedRectangle(cornerRadius: 2)
                                .fill(UsageInputBar.fill(part, look))
                                .frame(width: 10, height: 10)
                            Text(part.label).foregroundStyle(look.color(.textMuted))
                            Text(UsageWords.count(part.tokens))
                                .foregroundStyle(look.color(.text))
                        }
                    }
                    Spacer(minLength: 0)
                }
                .lowFont(.small, tabular: true)
                .accessibilityHidden(true)
                ForEach([health.expected, health.saved].compactMap { $0 }, id: \.self) { line in
                    Text(line)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .accessibilityHidden(true)
                }
                if !health.misses.isEmpty {
                    CardDivider()
                    VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                        ForEach(health.misses) { miss in missRow(miss) }
                    }
                    .accessibilityHidden(true)
                }
            }
        }
        .accessibility(
            A11yDescriptor(.group, A11y.cacheHealth, value: health.spoken), grouping: .contain)
    }

    private func missRow(_ miss: UsageCacheHealth.Miss) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            if miss.reason == .unknown {
                LowIcon(.alert, size: .small).foregroundStyle(look.color(.warning))
            } else {
                LowIcon(.info, size: .small).foregroundStyle(look.color(.textMuted))
            }
            Text(miss.name)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
            Text(miss.detail)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
            if miss.reason == .unknown {
                Text(UsageWords.unknownMiss)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.warning))
            }
        }
    }
}

/// The tall segmented bar of the input: each part its own block, 4 pt corners, 2 pt of
/// surface between, its share printed inside when it fits. The accent diet (D2-06): what
/// the cache served is `accent`, uncached input `ink`, cache writes the ink ramp's
/// lighter step.
struct UsageInputBar: View {
    let parts: [UsageCacheHealth.Part]
    let look: Look

    static let height: CGFloat = 28

    /// A part's fill.
    @MainActor static func fill(_ part: UsageCacheHealth.Part, _ look: Look) -> Color {
        switch part.key {
        case "cached": look.color(.accent)
        case "fresh": look.color(.ink)
        default: look.color(.text).opacity(Tokens.inkRamp[3])
        }
    }

    /// The share's words on a part's fill.
    @MainActor static func ink(_ part: UsageCacheHealth.Part, _ look: Look) -> Color {
        part.key == "cached" ? look.color(.onAccent) : look.color(.background)
    }

    var body: some View {
        Canvas(opaque: false, rendersAsynchronously: false) { ctx, size in
            let total = Double(parts.reduce(0) { $0 + $1.tokens })
            guard total > 0 else { return }
            let shown = parts.filter { $0.tokens > 0 }
            let room = size.width - CGFloat(max(0, shown.count - 1)) * CGFloat(UsageBars.gap)
            var x: CGFloat = 0
            for part in shown {
                let w = max(2, (room * Double(part.tokens) / total).rounded(.down))
                let rect = CGRect(x: x, y: 0, width: w, height: size.height)
                ctx.fill(
                    Path(roundedRect: rect, cornerRadius: min(4, w / 2)),
                    with: .color(UsageInputBar.fill(part, look)))
                let pct = StatusFormat.percent(Double(part.tokens), of: total)
                let label = Text("\(pct) %").font(.system(size: 11, weight: .medium))
                    .foregroundStyle(UsageInputBar.ink(part, look))
                let measured = ctx.resolve(label).measure(in: size)
                if measured.width + 12 <= w {
                    ctx.draw(label, at: CGPoint(x: x + 6, y: size.height / 2), anchor: .leading)
                }
                x += w + CGFloat(UsageBars.gap)
            }
        }
    }
}

/// "What is this?": what the cache is and what a miss is (docs/caching.md in short).
struct UsageCacheExplainer: View {
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            ForEach(UsageWords.cacheExplainer, id: \.self) { paragraph in
                Text(paragraph)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(width: 340, alignment: .leading)
    }
}

/// A session's waterfall (6.13): one bar a request in the order they ran, split into cached
/// tokens, uncached input tokens, cache writes and output tokens, with a little more room
/// between turns. A request that missed the cache carries a mark in `text_strong` above it. One
/// `Canvas`; the geometry is kept until the requests or the width change.
struct UsageWaterfallCard: View {
    let records: [UsageRecord]
    @State private var width = 0
    @State private var hovered: Int?
    @State private var cache = UsageWaterfallCache()
    @Environment(\.look) private var look

    static let height = 96

    var body: some View {
        let fall = cache.layout(records, width: width, height: Self.height)
        let colors = UsageChartColors(look.palette)
        // The miss mark is ink on the surface (`text_strong`): no series hue is near it.
        let fills = (0..<4).map { colors.color($0) } + [look.color(.textStrong)]
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack {
                    UsageCardTitle(UsageWords.waterfallTitle(records.count))
                    Spacer()
                }
                Canvas(opaque: false, rendersAsynchronously: false) { ctx, _ in
                    for r in fall.rects {
                        let rect = CGRect(x: r.x, y: r.y, width: r.width, height: r.height)
                        let faded = hovered != nil && hovered != r.bar
                        let fill = fills[min(r.part, 4)].opacity(faded ? 0.55 : 1)
                        if r.top {
                            let radius = min(3, rect.width / 2, rect.height)
                            ctx.fill(
                                UnevenRoundedRectangle(
                                    topLeadingRadius: radius, topTrailingRadius: radius
                                ).path(in: rect), with: .color(fill))
                        } else {
                            ctx.fill(Path(rect), with: .color(fill))
                        }
                    }
                }
                .frame(height: CGFloat(Self.height))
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
                        let i = fall.bar(atX: p.x)
                        if i != hovered { hovered = i }
                    case .ended:
                        if hovered != nil { hovered = nil }
                    }
                }
                .overlay(alignment: .topLeading) {
                    if let i = hovered, fall.records.indices.contains(i) {
                        TooltipView(
                            UsageTip.request(
                                fall.records[i], number: i + 1,
                                utcOffset: TimeZone.current.secondsFromGMT(
                                    for: Date(
                                        timeIntervalSince1970: Double(fall.records[i].atMs) / 1000))
                            ).text
                        )
                        .fixedSize()
                        .offset(x: min(Double(fall.slots[i].x), Double(max(0, width - 240))))
                        .allowsHitTesting(false)
                    }
                }
                .accessibility(
                    A11yDescriptor(
                        .image, A11y.requestsOfThisSession,
                        value: UsageWaterfall.spoken(records)),
                    grouping: .combine)
                HStack(spacing: Tokens.Space.sp12) {
                    ForEach(Array(UsageSeries.tokenParts.enumerated()), id: \.offset) { i, part in
                        swatch(fills[i], part.label)
                    }
                    swatch(fills[4], UsageSeries.cacheParts[1].label)
                    Spacer(minLength: 0)
                }
                .accessibilityHidden(true)
            }
        }
    }

    private func swatch(_ color: Color, _ label: String) -> some View {
        HStack(spacing: Tokens.Space.sp4) {
            RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 10, height: 10)
            Text(label).lowFont(.small).foregroundStyle(look.color(.textMuted))
        }
    }
}

/// The waterfall's last geometry, by the requests and the width.
@MainActor final class UsageWaterfallCache {
    private var key: (count: Int, first: Int?, width: Int)?
    private var fall = UsageWaterfall()

    func layout(_ records: [UsageRecord], width: Int, height: Int) -> UsageWaterfall {
        if let key, key.count == records.count, key.first == records.first?.atMs,
            key.width == width
        {
            return fall
        }
        fall = UsageWaterfall.layout(records, width: width, height: height)
        key = (records.count, records.first?.atMs, width)
        return fall
    }
}
