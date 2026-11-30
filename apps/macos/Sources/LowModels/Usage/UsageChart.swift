import Foundation
import LowProtocol

/// What the Usage chart plots (ui-spec 6.13, plan-frontier 5.3), before it has a size: one
/// bucket a bar, and in each bar the segments from the bottom up. Not stacked, Cost and
/// Requests are one segment, Tokens four (cached tokens, uncached input tokens, cache
/// writes, output tokens) and Cache two (cached tokens, and what was expected from the
/// cache but missed);
/// stacked, one segment a group of `UsageSummary.seriesGroups`, the top five and "Other".
/// A segment's `slot` picks its colour: 0 to 4 the chart's series in
/// order, 5 its `other`. Colour follows the group, never its rank among the shown ones, so
/// hiding a series in the legend repaints nothing else.
public struct UsageSeries: Equatable, Sendable {
    /// One series of the stack.
    public struct Segment: Equatable, Sendable, Identifiable {
        /// The group's key (`other` for the rest), or the part's name when not stacked.
        public var key: String
        public var label: String
        public var slot: Int
        public var id: String { key }
    }

    /// The colour slot of the rest.
    public static let otherSlot = 5

    public var metric: UsageModel.Metric
    public var keys: [String] = []
    /// Every series the legend lists, hidden ones included.
    public var legend: [Segment] = []
    /// The series drawn, in stack order.
    public var segments: [Segment] = []
    /// `values[bucket][segment]`, in the metric's unit.
    public var values: [[Double]] = []
    /// Each bucket's value: the sum of its drawn segments.
    public var totals: [Double] = []
    /// What the full height stands for: the highest bucket.
    public var top: Double = 0
    /// Stacked by groups.
    public var stacked = false

    public init(metric: UsageModel.Metric) { self.metric = metric }

    /// The parts of a token bar, bottom up: their keys and words
    /// (`low_view::usage::BarPart::label`). Cached, uncached input and cache writes make up
    /// the input.
    public static let tokenParts: [(key: String, label: String)] = [
        ("cached", "Cached tokens"), ("fresh", "Uncached input tokens"),
        ("written", "Cache writes"), ("output", "Output tokens"),
    ]

    /// The parts of a Cache bar, bottom up: what was cached, and what was expected from the
    /// cache but missed.
    public static let cacheParts: [(key: String, label: String)] = [
        ("cached", "Cached tokens"), ("missed", "Missed the cache"),
    ]

    /// The series of `points` for `metric`; `groups` when stacked; `hidden` are the keys
    /// the legend turned off; `now`: at today's prices.
    public static func make(
        _ points: [UsagePoint], groups: [SeriesGroup], metric: UsageModel.Metric,
        hidden: Set<String> = [], now: Bool = false
    ) -> UsageSeries {
        var s = UsageSeries(metric: metric)
        s.keys = points.map(\.key)
        let stacked = !groups.isEmpty && points.contains { !$0.groups.isEmpty }
        s.stacked = stacked
        let own: [(key: String, label: String)] =
            switch metric {
            case .tokens: tokenParts
            case .cache: cacheParts
            default: [(metric.rawValue, metric.label)]
            }
        if stacked {
            var next = 0
            for g in groups {
                let slot: Int
                if g.key == OtherGroup.key {
                    slot = otherSlot
                } else {
                    slot = min(next, otherSlot - 1)
                    next += 1
                }
                s.legend.append(Segment(key: g.key, label: g.label, slot: slot))
            }
        } else {
            s.legend = own.enumerated().map {
                Segment(key: $0.element.key, label: $0.element.label, slot: $0.offset)
            }
        }
        let shown = s.legend.enumerated().filter { !hidden.contains($0.element.key) }
        s.segments = shown.map(\.element)
        for p in points {
            let t = p.totals
            var row: [Double] = []
            for (index, _) in shown {
                let v: Double
                if stacked {
                    let g = index < p.groups.count ? p.groups[index] : UsageTotals()
                    v = value(g, metric, now: now)
                } else {
                    v = part(t, metric, index, now: now)
                }
                row.append(v)
            }
            s.values.append(row)
            s.totals.append(row.reduce(0, +))
        }
        s.top = s.totals.max() ?? 0
        return s
    }

    /// A part of a bar that is not stacked: Tokens' four, Cache's two, else the value.
    static func part(_ t: UsageTotals, _ metric: UsageModel.Metric, _ i: Int, now: Bool)
        -> Double
    {
        let u = t.usage
        switch metric {
        case .tokens: return Double([u.cacheRead, u.input, u.cacheWrite, u.output][min(i, 3)])
        case .cache: return i == 0 ? Double(u.cacheRead) : Double(UsageWords.missed(t))
        default: return value(t, metric, now: now)
        }
    }

    /// A bucket's or a group's value for a metric: what was billed (at today's prices with
    /// `now`), its tokens read and written, its tokens read from the cache, its requests.
    public static func value(_ t: UsageTotals, _ metric: UsageModel.Metric, now: Bool = false)
        -> Double
    {
        switch metric {
        case .cost: max(0, (now ? (t.costNowUsd ?? t.costUsd) : t.costUsd) ?? 0)
        case .tokens: Double(UsageWords.read(t.usage) + t.usage.output)
        case .cache: Double(t.usage.cacheRead)
        case .requests: Double(t.requests)
        }
    }

    /// The highest bucket, `nil` when every bucket is 0.
    public var highest: (index: Int, value: Double)? {
        guard let top = totals.max(), top > 0, let i = totals.firstIndex(of: top) else {
            return nil
        }
        return (i, top)
    }
}

/// `OTHER_GROUP`: the key of the rest of a stacked chart's groups.
public enum OtherGroup {
    public static let key = "other"
}

/// The chart's geometry (ui-spec 6.13): one bar a bucket, whole points; at most `budget`
/// rectangles. Bars are `clamp(slot × 0.6, 6, 40)` wide (`UsageGeometry.barWidth`) with a
/// 2 pt rounded top (`top`), square
/// at the baseline; the segments of a stack are `gap` apart, the surface showing between
/// them. The view paints these rectangles in one `Canvas`; `UsageChartCache` keeps them
/// until the data, the width, the metric, the stacking or the legend changes.
public struct UsageBars: Equatable, Sendable {
    /// One rectangle, in points from the chart's top left.
    public struct Rect: Equatable, Sendable {
        public var bar: Int
        /// Its colour slot (`UsageSeries.Segment.slot`).
        public var slot: Int
        public var x: Int
        public var y: Int
        public var width: Int
        public var height: Int
        /// The top of its bar: drawn with rounded top corners.
        public var top: Bool
    }

    /// The most rectangles one chart draws (plan-frontier 5.3).
    public static let budget = 400
    /// The surface gap between the segments of a stack.
    public static let gap = 2
    /// The widest bar (`UsageGeometry.barMax`).
    public static let maxBar = 40

    public var rects: [Rect] = []
    /// The width of one bucket's slot.
    public var slot: Double = 0
    public var count = 0

    public init() {}

    /// The bars of `s` in a chart `width` x `height`. Over the budget, each bar keeps its
    /// largest segments and folds the rest into one segment of the `other` colour.
    public static func layout(_ s: UsageSeries, width: Int, height: Int, budget: Int = budget)
        -> UsageBars
    {
        var out = UsageBars()
        let n = s.keys.count
        guard n > 0, width > 0, height > 0 else { return out }
        out.count = n
        out.slot = Double(width) / Double(n)
        let barWidth = max(1, Int(UsageGeometry.barWidth(out.slot)))
        guard s.top > 0 else { return out }
        let shown = s.values.map { row in row.enumerated().filter { $0.element > 0 } }
        let total = shown.reduce(0) { $0 + $1.count }
        let keep = total > budget ? max(1, budget / n) : Int.max
        for (i, parts) in shown.enumerated() {
            var parts = parts.map { (slot: s.segments[$0.offset].slot, value: $0.element) }
            if parts.count > keep {
                let order = parts.indices.sorted { parts[$0].value > parts[$1].value }
                let kept = Set(order.prefix(keep - 1))
                let rest = parts.indices.filter { !kept.contains($0) }.reduce(0.0) {
                    $0 + parts[$1].value
                }
                parts = parts.indices.filter { kept.contains($0) }.map { parts[$0] }
                parts.append((UsageSeries.otherSlot, rest))
            }
            let sum = parts.reduce(0) { $0 + $1.value }
            guard sum > 0 else { continue }
            let h = min(height, max(1, Int((sum / s.top * Double(height)).rounded())))
            let x = Int((Double(i) * out.slot + (out.slot - Double(barWidth)) / 2).rounded(.down))
            let gaps = gap * max(0, parts.count - 1)
            if h < parts.count + gaps {
                // Too short for each part and the gaps between them: the largest alone.
                let largest = parts.max { $0.value < $1.value }?.slot ?? 0
                out.rects.append(
                    Rect(
                        bar: i, slot: largest, x: x, y: height - h, width: barWidth, height: h,
                        top: true))
                continue
            }
            let heights = split(h - gaps, parts.map(\.value))
            var bottom = height
            for (k, part) in parts.enumerated() where heights[k] > 0 {
                let ph = heights[k]
                out.rects.append(
                    Rect(
                        bar: i, slot: part.slot, x: x, y: bottom - ph, width: barWidth, height: ph,
                        top: k == parts.count - 1))
                bottom -= ph + gap
            }
        }
        return out
    }

    /// `total` whole points over `values` in proportion, each part at least 1, the sum
    /// fixed on the largest.
    static func split(_ total: Int, _ values: [Double]) -> [Int] {
        let sum = values.reduce(0, +)
        guard sum > 0, total > 0 else { return values.map { _ in 0 } }
        var out = values.map { v in v > 0 ? max(1, Int((Double(total) * v / sum).rounded())) : 0 }
        let got = out.reduce(0, +)
        if let i = out.indices.max(by: { out[$0] < out[$1] }) {
            out[i] = max(1, out[i] + total - got)
        }
        return out
    }

    /// The bucket under a point's x, if any.
    public func bar(atX x: Double) -> Int? {
        guard slot > 0, x >= 0 else { return nil }
        let i = Int(x / slot)
        return i < count ? i : nil
    }

    /// The middle of a bucket's slot.
    public func center(_ i: Int) -> Double { (Double(i) + 0.5) * slot }

    /// How far up its bar's growth is at `progress` of the entrance (3.8 #18): bars start
    /// 12 ms apart, all within 320 ms, each growing for the rest of its time.
    public static func grown(_ bar: Int, of n: Int, progress: Double) -> Double {
        guard progress < 1 else { return 1 }
        let total = Double(Tokens.growMs)
        let step = n > 1 ? min(12, (total - Double(Tokens.growEachMs)) / Double(n - 1)) : 0
        let start = Double(bar) * step
        let t = (progress * total - start) / max(1, total - start)
        let c = max(0, min(1, t))
        // `enter`, (0.16, 1, 0.3, 1): close to an ease-out cubic.
        return 1 - pow(1 - c, 3)
    }

    /// The entrance's lengths.
    public enum Tokens {
        public static let growMs = 320
        public static let growEachMs = 200
    }
}

/// The last geometry, kept by data version, width, metric, stacking and legend (the theme
/// only colours it: rectangles carry slots), so a redraw that changes none of them paints
/// the same rectangles again.
@MainActor public final class UsageChartCache {
    struct Key: Equatable {
        var version: Int
        var width: Int
        var height: Int
        var metric: UsageModel.Metric
        var hidden: Set<String>
        var now: Bool
    }

    private var key: Key?
    public private(set) var series = UsageSeries(metric: .cost)
    private var bars = UsageBars()
    /// How many layouts were made, for the tests.
    public private(set) var layouts = 0

    public init() {}

    public func bars(
        _ points: [UsagePoint], groups: [SeriesGroup] = [], version: Int,
        metric: UsageModel.Metric, hidden: Set<String> = [], now: Bool = false, width: Int,
        height: Int
    ) -> (series: UsageSeries, bars: UsageBars) {
        let k = Key(
            version: version, width: width, height: height, metric: metric, hidden: hidden,
            now: now)
        if k == key { return (series, bars) }
        series = UsageSeries.make(
            points, groups: groups, metric: metric, hidden: hidden, now: now)
        bars = UsageBars.layout(series, width: width, height: height)
        key = k
        layouts += 1
        return (series, bars)
    }
}

/// A tile's sparkline (6.13): at most 92 points, each 0 to 1 of the tile's height; `nil`
/// where a bucket has no figure (no speed measured).
public enum UsageSpark {
    public static let maxPoints = 92

    /// `values` folded to at most `maxPoints` (sums, or means with `mean`), scaled to 0...1
    /// by their highest, or by `top` when given.
    public static func points(_ values: [Double?], mean: Bool = false, top: Double? = nil)
        -> [Double?]
    {
        var folded = values
        if values.count > maxPoints {
            folded = (0..<maxPoints).map { k in
                let a = k * values.count / maxPoints
                let b = (k + 1) * values.count / maxPoints
                let part = values[a..<max(a + 1, b)].compactMap { $0 }
                guard !part.isEmpty else { return nil }
                let sum = part.reduce(0, +)
                return mean ? sum / Double(part.count) : sum
            }
        }
        let high = top ?? (folded.compactMap { $0 }.max() ?? 0)
        guard high > 0 else { return folded.map { $0.map { _ in 0 } } }
        return folded.map { $0.map { min(1, max(0, $0 / high)) } }
    }
}

/// A session's waterfall (6.13): one bar a request in the order they ran, split into cached
/// tokens, uncached input tokens, cache writes and output tokens; a little more room between
/// turns.
/// A healthy session shows the cached part growing and the fresh part small; a request that
/// missed the cache carries a mark above its bar.
public struct UsageWaterfall: Equatable, Sendable {
    public struct Rect: Equatable, Sendable {
        public var bar: Int
        /// 0 to 3, the parts of `UsageSeries.tokenParts`; 4: the miss mark.
        public var part: Int
        public var x: Int
        public var y: Int
        public var width: Int
        public var height: Int
        public var top: Bool
    }

    /// Requests drawn: the latest, so that four parts and a mark stay in the budget with the
    /// hover's two (`low_view::usage::WATERFALL_MAX`).
    public static let maxBars = 78
    /// The miss mark's height and its gap above the bar.
    public static let mark = 3

    public var rects: [Rect] = []
    /// The requests drawn, oldest first.
    public var records: [UsageRecord] = []
    /// Each bar's slot, `(x, width)`.
    public var slots: [(x: Int, width: Int)] = []

    public init() {}

    public static func == (a: UsageWaterfall, b: UsageWaterfall) -> Bool {
        a.rects == b.rects && a.records == b.records
            && a.slots.map(\.x) == b.slots.map(\.x) && a.slots.map(\.width) == b.slots.map(\.width)
    }

    /// `records` newest first, as the drill-down holds them.
    public static func layout(_ records: [UsageRecord], width: Int, height: Int)
        -> UsageWaterfall
    {
        var out = UsageWaterfall()
        out.records = shown(records)
        let n = out.records.count
        guard n > 0, width > 0, height > Self.mark * 2 else { return out }
        let turnGap = 4
        let breaks = zip(out.records, out.records.dropFirst()).filter {
            $0.turn != $1.turn || $0.session != $1.session
        }.count
        let room = Double(width - breaks * turnGap)
        let slot = max(1, room / Double(n))
        let barWidth = max(1, min(UsageBars.maxBar, Int((slot * 0.7).rounded(.down))))
        func parts(_ r: UsageRecord) -> [Int] {
            [r.usage.cacheRead, r.usage.input, r.usage.cacheWrite, r.usage.output]
        }
        let top = out.records.map { parts($0).reduce(0, +) }.max() ?? 0
        let room2 = height - mark * 2
        var x0 = 0.0
        for (i, r) in out.records.enumerated() {
            if i > 0, r.turn != out.records[i - 1].turn || r.session != out.records[i - 1].session {
                x0 += Double(turnGap)
            }
            let x = Int((x0 + (slot - Double(barWidth)) / 2).rounded(.down))
            out.slots.append((Int(x0.rounded(.down)), max(1, Int(slot.rounded(.down)))))
            x0 += slot
            let values = parts(r).map(Double.init)
            let sum = values.reduce(0, +)
            guard top > 0, sum > 0 else { continue }
            let h = min(room2, max(1, Int((sum / Double(top) * Double(room2)).rounded())))
            let shown = values.enumerated().filter { $0.element > 0 }
            let gaps = UsageBars.gap * max(0, shown.count - 1)
            var bottom = height
            if h < shown.count + gaps {
                let largest = shown.max { $0.element < $1.element }?.offset ?? 0
                out.rects.append(
                    Rect(
                        bar: i, part: largest, x: x, y: height - h, width: barWidth, height: h,
                        top: true))
                bottom = height - h
            } else {
                let heights = UsageBars.split(h - gaps, shown.map(\.element))
                for (k, part) in shown.enumerated() where heights[k] > 0 {
                    out.rects.append(
                        Rect(
                            bar: i, part: part.offset, x: x, y: bottom - heights[k],
                            width: barWidth, height: heights[k], top: k == shown.count - 1))
                    bottom -= heights[k] + UsageBars.gap
                }
                bottom += UsageBars.gap
            }
            if r.missedCache {
                out.rects.append(
                    Rect(
                        bar: i, part: 4, x: x, y: max(0, bottom - mark * 2), width: barWidth,
                        height: mark, top: false))
            }
        }
        return out
    }

    /// The request under a point's x, if any.
    public func bar(atX x: Double) -> Int? {
        slots.lastIndex { Double($0.x) <= x }.flatMap { i in
            x < Double(slots[i].x + slots[i].width + 4) ? i : nil
        }
    }

    /// The requests drawn, oldest first, from a page of them newest first
    /// (`low_view::usage::waterfall_records`).
    public static func shown(_ records: [UsageRecord]) -> [UsageRecord] {
        records.prefix(maxBars).sorted { ($0.atMs, $0.seq) < ($1.atMs, $1.seq) }
    }

    /// Its accessible value, of a page newest first (`low_view::usage::waterfall_spoken`):
    /// "14 requests. Request 6 missed the cache: expired".
    public static func spoken(_ records: [UsageRecord]) -> String {
        let rs = shown(records)
        let head = UsageWords.requests(rs.count)
        let missed = rs.enumerated().filter { $0.element.missedCache }
        func why(_ r: UsageRecord) -> String { UsageWords.missReason(r.cacheMiss ?? .unknown) }
        switch missed.count {
        case 0: return "\(head). None missed the cache"
        case 1:
            return
                "\(head). Request \(missed[0].offset + 1) missed the cache: \(why(missed[0].element))"
        default:
            let named = missed.prefix(3).map { "request \($0.offset + 1) (\(why($0.element)))" }
            return "\(head). \(missed.count) missed the cache: " + named.joined(separator: ", ")
        }
    }
}

extension UsageRecord {
    /// It got less than 80 % of what was expected from the cache: a miss
    /// (`UsageRecord::missed_cache`).
    public var missedCache: Bool {
        cacheExpect > 0 && Double(usage.cacheRead) < 0.8 * Double(cacheExpect)
    }
}

/// A tooltip (`low_view::usage::bucket_tip` and `request_tip`): its head, then a line a part
/// with its colour, its value and its name.
public struct UsageTip: Equatable, Sendable {
    /// What colours a line's key: a slot of the chart's series, the rest, or the warning.
    public enum Ink: Equatable, Sendable {
        case series(Int)
        case other
        case warning

        /// The chart's colour slot (`UsageSeries.Segment.slot`); `nil` for the warning.
        public var slot: Int? {
            switch self {
            case .series(let n): n
            case .other: UsageSeries.otherSlot
            case .warning: nil
            }
        }
    }

    public struct Line: Equatable, Sendable {
        public var ink: Ink?
        public var value: String
        public var name: String
    }

    public var head: String
    public var lines: [Line]

    /// Its spoken line, while a bar has focus: "Wed 25 Nov: $0.534".
    public var spoken: String {
        let body = lines.map { l in
            l.value.isEmpty ? l.name : l.name.isEmpty ? l.value : "\(l.name) \(l.value)"
        }
        return "\(head): " + body.joined(separator: ", ")
    }

    /// As one block of text, a line each.
    public var text: String {
        ([head] + lines.map { [$0.value, $0.name].filter { !$0.isEmpty }.joined(separator: " ") })
            .joined(separator: "\n")
    }

    /// A bucket as a tooltip heads it: "Wed 25 Nov", "09:00 on Sun 29 Nov", "Week of 23 Nov",
    /// "Nov 2026".
    public static func head(_ key: String, unit: SeriesUnit) -> String {
        let first = UsageWords.bucket(key)?.from ?? key
        switch unit {
        case .hour:
            let time = UsageWords.hour(key)?.time ?? key
            return "\(time) on \(UsageWords.dayLabel(first) ?? first)"
        case .week: return "Week of \(UsageWords.shortDate(first) ?? first)"
        case .month:
            guard let p = UsageWords.parts(first) else { return key }
            return "\(UsageWords.months[p.month - 1]) \(p.year)"
        default: return UsageWords.dayLabel(first) ?? first
        }
    }

    /// A bucket's tooltip: its head, every series at it (stacked by `groups` less `hidden`,
    /// or the metric's own parts when there are several), then the total in words.
    public static func bucket(
        _ p: UsagePoint, unit: SeriesUnit, metric: UsageModel.Metric, now: Bool,
        groups: [SeriesGroup] = [], hidden: Set<String> = []
    ) -> UsageTip {
        var lines: [Line] = []
        let t = p.totals
        if !groups.isEmpty, !p.groups.isEmpty {
            for (i, g) in p.groups.enumerated() where i < groups.count {
                guard !hidden.contains(groups[i].key) else { continue }
                let v = UsageSeries.value(g, metric, now: now)
                lines.append(
                    Line(
                        ink: groups[i].key == OtherGroup.key ? .other : .series(min(i, 4)),
                        value: UsageWords.exactValue(v, metric), name: groups[i].label))
            }
        } else {
            let own: [(key: String, label: String)] =
                switch metric {
                case .tokens: UsageSeries.tokenParts
                case .cache: UsageSeries.cacheParts
                default: []
                }
            for (i, part) in own.enumerated() {
                let v = UsageSeries.part(t, metric, i, now: now)
                lines.append(
                    Line(
                        ink: .series(i), value: UsageWords.count(Int(max(0, v).rounded())),
                        name: part.label))
            }
        }
        let total: String
        switch metric {
        case .cost: total = UsageWords.costCell(t, billing: nil, now: now).long
        case .tokens:
            total =
                "\(UsageWords.count(UsageWords.read(t.usage))) input, "
                + "\(UsageWords.count(t.usage.output)) output"
        case .cache:
            total =
                UsageWords.cachedPercent(t.usage).map { "\($0) % of input cached" } ?? "No input"
        case .requests:
            total =
                UsageWords.requests(t.requests)
                + (t.retries > 0 ? ", \(UsageWords.count(t.retries)) retried" : "")
        }
        // The total's words carry its figure.
        lines.append(Line(ink: nil, value: "", name: total))
        return UsageTip(head: head(p.key, unit: unit), lines: lines)
    }

    /// A request's tooltip: "Request 6 · Turn 3 · 09:31", then its parts and, when it
    /// missed the cache, why.
    public static func request(_ r: UsageRecord, number n: Int, utcOffset: Int) -> UsageTip {
        let u = r.usage
        let head =
            "Request \(n) · \(UsageWords.kind(r.kind, turn: r.turn)) · "
            + UsageWords.clock(atMs: r.atMs, utcOffset: utcOffset)
        var lines = zip(UsageSeries.tokenParts, [u.cacheRead, u.input, u.cacheWrite, u.output])
            .enumerated().map { i, pair in
                Line(ink: .series(i), value: UsageWords.count(pair.1), name: pair.0.label)
            }
        if r.missedCache {
            lines.append(
                Line(
                    ink: .warning, value: UsageWords.count(max(0, r.cacheExpect - u.cacheRead)),
                    name: "missed the cache: \(UsageWords.missReason(r.cacheMiss ?? .unknown))"))
        }
        return UsageTip(head: head, lines: lines)
    }
}
