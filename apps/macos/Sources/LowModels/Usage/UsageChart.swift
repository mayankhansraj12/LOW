import Foundation
import LowProtocol

/// The Usage chart's geometry (ui-spec 6.13): one bar a bucket, whole points, no grid.
/// Cost is one bar; tokens are three segments 1 pt apart, from the bottom cached read,
/// fresh input (with what was written to the cache) and written. The view paints these
/// rectangles in one `Canvas`; `UsageChartCache` keeps them until the data, the width or
/// the metric changes.
public struct UsageBars: Equatable, Sendable {
    /// What a rectangle shows, which picks its colour: `accent` for cost and fresh input,
    /// `tool` for cached read, `user` for written.
    public enum Part: Equatable, Sendable {
        case cost
        case cached
        case fresh
        case written
    }

    /// One rectangle, in points from the chart's top left.
    public struct Rect: Equatable, Sendable {
        public var bar: Int
        public var part: Part
        public var x: Int
        public var y: Int
        public var width: Int
        public var height: Int
    }

    public var rects: [Rect] = []
    /// Each bucket's key and value, in order.
    public var keys: [String] = []
    public var values: [Double] = []
    /// The width of one bucket's slot.
    public var slot: Double = 0
    /// The highest bucket, `nil` when every bucket is 0.
    public var highest: Int?

    /// The gap between token segments.
    public static let gap = 1

    public init() {}

    /// The value of a bucket for a metric.
    public static func value(_ t: UsageTotals, _ metric: UsageModel.Metric) -> Double {
        switch metric {
        case .cost: t.costUsd ?? 0
        case .tokens: Double(UsageWords.read(t.usage) + t.usage.output)
        }
    }

    public static func layout(
        _ series: [UsagePoint], metric: UsageModel.Metric, width: Int, height: Int
    ) -> UsageBars {
        var out = UsageBars()
        guard !series.isEmpty, width > 0, height > 0 else { return out }
        out.keys = series.map(\.key)
        out.values = series.map { value($0.totals, metric) }
        let top = out.values.max() ?? 0
        if top > 0 { out.highest = out.values.firstIndex(of: top) }
        let n = series.count
        out.slot = Double(width) / Double(n)
        let barWidth = max(1, min(24, Int((out.slot * 0.7).rounded(.down))))
        guard top > 0 else { return out }
        func points(_ v: Double, of room: Int) -> Int {
            guard v > 0 else { return 0 }
            return max(1, Int((v / top * Double(room)).rounded()))
        }
        for (i, point) in series.enumerated() {
            let x = Int((Double(i) * out.slot + (out.slot - Double(barWidth)) / 2).rounded(.down))
            switch metric {
            case .cost:
                let h = min(height, points(out.values[i], of: height))
                guard h > 0 else { continue }
                out.rects.append(
                    Rect(bar: i, part: .cost, x: x, y: height - h, width: barWidth, height: h))
            case .tokens:
                let u = point.totals.usage
                let parts: [(Part, Double)] = [
                    (.cached, Double(u.cacheRead)), (.fresh, Double(u.input + u.cacheWrite)),
                    (.written, Double(u.output)),
                ]
                let shown = parts.filter { $0.1 > 0 }
                let room = max(shown.count, height - gap * max(0, shown.count - 1))
                var bottom = height
                for (part, v) in shown {
                    let h = min(points(v, of: room), max(0, bottom))
                    guard h > 0 else { continue }
                    out.rects.append(
                        Rect(bar: i, part: part, x: x, y: bottom - h, width: barWidth, height: h))
                    bottom -= h + gap
                }
            }
        }
        return out
    }

    /// The bucket under a point's x, if any.
    public func bar(atX x: Double) -> Int? {
        guard slot > 0, x >= 0 else { return nil }
        let i = Int(x / slot)
        return keys.indices.contains(i) ? i : nil
    }
}

/// The last geometry, kept by data version, width and metric (the theme only colours
/// it), so a redraw that changes none of them paints the same rectangles again.
@MainActor public final class UsageChartCache {
    private var key: (version: Int, width: Int, height: Int, metric: UsageModel.Metric)?
    private var bars = UsageBars()
    /// How many layouts were made, for the tests.
    public private(set) var layouts = 0

    public init() {}

    public func bars(
        _ series: [UsagePoint], version: Int, metric: UsageModel.Metric, width: Int, height: Int
    ) -> UsageBars {
        if let key, key.version == version, key.width == width, key.height == height,
            key.metric == metric
        {
            return bars
        }
        bars = UsageBars.layout(series, metric: metric, width: width, height: height)
        key = (version, width, height, metric)
        layouts += 1
        return bars
    }
}
