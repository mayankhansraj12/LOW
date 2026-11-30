import Foundation
import LowProtocol

/// The chart's shared page rules (plan-design-pass 2.3, D2-06), the Swift twin of
/// `low_view::usage::{bar_width, date_step, bar_date, gridlines, legend, legend_foot,
/// spark_shown, per_turn_cell}`. Both match `tests/fixtures/ui/usage-format.json`'s
/// `geometry`.
public enum UsageGeometry {
    /// A bar is at most this thick; the rest of its column is air.
    public static let barMax = 40.0
    /// A bar is at least this thick while its column has the room.
    public static let barMin = 6.0
    /// A bar takes this share of its column.
    public static let barShare = 0.6
    /// A date under every bar up to this many bars, every nth beyond.
    public static let datedBars = 14

    /// The air between two columns `room` wide (`bar_gap`).
    static func gap(_ room: Double) -> Double {
        switch room {
        case 24...: 8
        case 10...: 4
        case 5...: 2
        case 3...: 1
        default: 0
        }
    }

    /// The thickness of a bar in a column `slot` wide, in whole points:
    /// `clamp(slot × 0.6, 6, 40)`, never wider than the column less its air.
    public static func barWidth(_ slot: Double) -> Double {
        let air = max((slot - gap(slot)).rounded(.down), 1)
        return min(min(max(slot * barShare, barMin), barMax).rounded(.down), air)
    }

    /// Every how many bars a date is written under the chart.
    public static func dateStep(_ bars: Int) -> Int {
        bars <= datedBars ? 1 : (bars + datedBars - 1) / datedBars
    }

    /// The date under a bar: "Mon 23" for a day, else the bucket's first day ("23 Nov").
    public static func barDate(_ key: String) -> String {
        guard let n = UsageWords.ordinal(key), let p = UsageWords.parts(key) else {
            return UsageWords.bucketStart(key)
        }
        return "\(UsageWords.weekdays[((n % 7) + 11) % 7]) \(p.day)"
    }

    /// One of the chart's three gridlines: its height as a share of the chart's, and its
    /// label.
    public struct Gridline: Equatable, Sendable {
        public var at: Double
        public var label: String
    }

    /// The gridlines at 0, half and the tallest bar's `max`, labelled in the metric's words.
    public static func gridlines(_ max: Double, _ metric: UsageModel.Metric) -> [Gridline] {
        let top = Swift.max(max, 0)
        return [0.0, 0.5, 1.0].map { at in
            Gridline(at: at, label: at == 0 ? "0" : UsageWords.chartValue(top * at, metric))
        }
    }

    /// What a stacked chart's legend lists: the groups above zero in the metric, by index,
    /// and the labels of those left out with a reason where one is known (bug 15).
    public struct Legend: Equatable, Sendable {
        public var shown: [Int] = []
        public var leftOut: [String] = []

        public init(shown: [Int] = [], leftOut: [String] = []) {
            self.shown = shown
            self.leftOut = leftOut
        }
    }

    public static func legend(_ groups: [SeriesGroup], _ metric: UsageModel.Metric, now: Bool)
        -> Legend
    {
        var out = Legend()
        for (i, g) in groups.enumerated() {
            if UsageSeries.value(g.totals, metric, now: now) > 0 {
                out.shown.append(i)
                continue
            }
            let label = g.key == OtherGroup.key ? "Other" : g.label
            var reason: String?
            if metric == .cost {
                if (g.totals.apiEquivUsd ?? 0) > 0 {
                    reason = "plan"
                } else if (g.totals.unpriced ?? 0) > 0 {
                    reason = UsageWords.noPrice
                }
            }
            out.leftOut.append(reason.map { "\(label) (\($0))" } ?? label)
        }
        return out
    }

    /// The legend's footnote: "3 models have no cost here: gpt-5.2 (plan), bonsai,
    /// granite"; `nil` when nothing was left out. `noun` is the stacking's, singular.
    public static func legendFoot(_ legend: Legend, _ metric: UsageModel.Metric, noun: String)
        -> String?
    {
        let n = legend.leftOut.count
        guard n > 0 else { return nil }
        let what =
            switch metric {
            case .cost: "cost"
            case .tokens: "tokens"
            case .cache: "cached tokens"
            case .requests: "requests"
            }
        let (nouns, have) = n == 1 ? (noun, "has") : (noun + "s", "have")
        return "\(n) \(nouns) \(have) no \(what) here: \(legend.leftOut.joined(separator: ", "))"
    }

    /// A tile draws its sparkline only for a series of at least three distinct values.
    public static func sparkShown(_ values: [Double?]) -> Bool {
        var seen: [Double] = []
        for v in values.compactMap({ $0 }) where !seen.contains(where: { abs($0 - v) < 1e-12 }) {
            seen.append(v)
            if seen.count >= 3 { return true }
        }
        return false
    }

    /// The table's "Per turn" column (L-07).
    public static let perTurnColumn = "Per turn"

    /// A row's tokens per turn ("4.2K"), or "—" without turns.
    public static func perTurnCell(_ t: UsageTotals) -> String {
        guard let n = t.turns, n > 0 else { return "\u{2014}" }
        return UsageWords.compact((UsageWords.read(t.usage) + t.usage.output) / n)
    }
}
