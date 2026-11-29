import Foundation
import LowProtocol

/// One of the five tiles at the head of the Usage page (6.13): a value, a note and a
/// sparkline of the range's series. A click sets the chart's metric (`metric`); Speed has
/// none and lists the speeds by who pays instead.
public struct UsageTile: Equatable, Sendable, Identifiable {
    public enum Kind: String, Sendable, CaseIterable {
        case spend
        case tokens
        case cache
        case speed
        case work
    }

    public var kind: Kind
    /// "Spend".
    public var label: String
    /// "$2.45", "6.1M", "62 % cached", "26.8 tok/s", "412 requests".
    public var value: String
    public var note: String
    /// The sparkline, each point 0 to 1 of its height; `nil` where a bucket has no figure.
    public var spark: [Double?]
    public var metric: UsageModel.Metric?
    public var id: String { kind.rawValue }

    /// What assistive technology reads as its value: "$2.45, ChatGPT plan: about $0.548 at
    /// API prices".
    public var spoken: String { [value, note].filter { !$0.isEmpty }.joined(separator: ", ") }

    /// The tiles of a summary; with `reprice`, Spend at today's prices. `planNote`: the
    /// plan's worth at API prices, Spend's note when a plan was used.
    public static func tiles(_ s: UsageSummary?, reprice: Bool, planNote: String?) -> [UsageTile] {
        let t = s?.total ?? UsageTotals()
        let points = s?.series ?? []
        let cost = reprice ? (t.costNowUsd ?? t.costUsd) : t.costUsd
        var costNote = planNote ?? UsageWords.estimate
        if reprice, let recorded = t.costUsd, t.costNowUsd != nil {
            costNote = UsageWords.estimate + " · \(UsageWords.money(recorded)) recorded"
        }
        let read = UsageWords.read(t.usage)

        let cached = UsageWords.cachedPercent(t.usage)
        var cacheNote: String
        if let saved = t.savedUsd, saved > 0 {
            cacheNote = "saved \(UsageWords.money(saved))"
        } else if t.usage.cacheRead > 0 {
            cacheNote = "\(UsageWords.compact(t.usage.cacheRead)) from cache"
        } else {
            cacheNote = read > 0 ? "nothing read from cache" : ""
        }
        if cached == nil { cacheNote = "" }

        var speed = "Not measured"
        var speedNote = ""
        if let tps = t.outTps, tps > 0 { speed = StatusFormat.speed(tps) }
        if let ttft = t.ttftMs { speedNote = UsageWords.firstToken(ms: ttft) }

        var work = UsageWords.time(ms: t.wallMs)
        if t.retries > 0 { work += " · \(UsageWords.count(t.retries)) retried" }

        return [
            UsageTile(
                kind: .spend, label: "Spend", value: UsageWords.money(cost ?? 0),
                note: costNote,
                spark: UsageSpark.points(
                    points.map { UsageSeries.value($0.totals, .cost, now: reprice) }),
                metric: .cost),
            UsageTile(
                kind: .tokens, label: "Tokens",
                value: UsageWords.compact(read + t.usage.output),
                note:
                    "\(UsageWords.compact(read)) input · \(UsageWords.compact(t.usage.output)) output",
                spark: UsageSpark.points(points.map { UsageSeries.value($0.totals, .tokens) }),
                metric: .tokens),
            UsageTile(
                kind: .cache, label: "Cache",
                value: "\(cached ?? 0) % cached",
                note: cacheNote,
                spark: UsageSpark.points(
                    points.map { p in
                        let prompt = UsageWords.read(p.totals.usage)
                        return prompt > 0 ? Double(p.totals.usage.cacheRead) / Double(prompt) : nil
                    }, mean: true, top: 1),
                metric: .cache),
            UsageTile(
                kind: .speed, label: "Speed", value: speed, note: speedNote,
                spark: UsageSpark.points(points.map { $0.totals.outTps }, mean: true),
                metric: nil),
            UsageTile(
                kind: .work, label: "Work", value: UsageWords.requests(t.requests), note: work,
                spark: UsageSpark.points(points.map { Double($0.totals.requests) }),
                metric: .requests),
        ]
    }
}

/// One row of "Where it went" (6.13): a group of the table, its value by the chart's
/// metric, and its bar's length as a share of the largest.
public struct UsageWhereRow: Equatable, Sendable, Identifiable {
    /// The most rows the card lists; the table has the rest.
    public static let limit = 8

    public var row: UsageRow
    public var label: String
    /// The value its bar stands for.
    public var value: Double
    /// "$2.45 +", "Plan · ~$0.548", "Local", "3.3M", "94 % cached", "289 requests".
    public var text: String
    /// Its share of the card's whole, in whole percent.
    public var percent: Int
    /// Its bar, 0 to 1 of the longest.
    public var fraction: Double
    /// The chart's colour slot when the chart is stacked by the same groups, else 0.
    public var slot: Int
    public var id: String { row.key }

    /// Its accessible value: "$2.45 +, 82 percent".
    public var spoken: String { "\(text), \(percent) percent" }

    public static func rows(
        _ rows: [UsageRow], metric: UsageModel.Metric, reprice: Bool,
        legend: [UsageSeries.Segment]
    ) -> [UsageWhereRow] {
        func value(_ r: UsageRow) -> Double {
            let t = r.totals
            switch metric {
            case .cost:
                let cost = (reprice ? (t.costNowUsd ?? t.costUsd) : t.costUsd) ?? 0
                let plan = (reprice ? (t.apiEquivNowUsd ?? t.apiEquivUsd) : t.apiEquivUsd) ?? 0
                return max(0, cost + plan)
            default:
                return UsageSeries.value(t, metric)
            }
        }
        let ranked = rows.map { ($0, value($0)) }.enumerated().sorted {
            $0.element.1 != $1.element.1 ? $0.element.1 > $1.element.1 : $0.offset < $1.offset
        }.map(\.element)
        let whole = ranked.reduce(0) { $0 + $1.1 }
        let high = ranked.first?.1 ?? 0
        let slots = Dictionary(legend.map { ($0.key, $0.slot) }, uniquingKeysWith: { a, _ in a })
        return ranked.prefix(limit).map { row, v in
            let text: String
            switch metric {
            case .cost:
                text = UsageWords.costCell(row.totals, billing: row.billing, now: reprice).cell
            case .tokens: text = UsageWords.compact(Int(v))
            case .cache:
                text =
                    UsageWords.cachedPercent(row.totals.usage).map { "\($0) % cached" }
                    ?? "no input"
            case .requests: text = UsageWords.requests(row.totals.requests)
            }
            return UsageWhereRow(
                row: row, label: row.label, value: v, text: text,
                percent: StatusFormat.percent(v, of: whole), fraction: high > 0 ? v / high : 0,
                slot: slots[row.key] ?? 0)
        }
    }
}

/// The Cache health card (6.13, plan-frontier 3.4.5): how much of the input came from the
/// provider's cache, what the misses that could have been avoided re-read, and why.
public struct UsageCacheHealth: Equatable, Sendable {
    /// One part of the input bar.
    public struct Part: Equatable, Sendable, Identifiable {
        public var key: String
        public var label: String
        public var tokens: Int
        /// The chart's colour slot: the Tokens metric's for the same part.
        public var slot: Int
        public var id: String { key }
    }

    /// The misses of one reason.
    public struct Miss: Equatable, Sendable, Identifiable {
        public var reason: CacheMiss
        /// "expired", "effort changed".
        public var words: String
        public var requests: Int
        public var tokens: Int
        public var costUsd: Double?
        public var id: String { reason.rawValue }

        /// "4 requests · 192K re-read · $0.864".
        public var detail: String {
            var parts = [UsageWords.requests(requests), "\(UsageWords.compact(tokens)) re-read"]
            if let costUsd { parts.append(UsageWords.money(costUsd)) }
            return parts.joined(separator: " · ")
        }
    }

    /// "62 % of input read from cache · 6 avoidable misses · $1.08 re-read".
    public var line: String
    /// The same, as assistive technology reads it: "62 percent of input read from cache, 6
    /// avoidable misses, $1.08 re-read".
    public var spoken: String
    /// Cached input, fresh input and what was written to the cache, in tokens.
    public var parts: [Part]
    /// "3.7M of the 3.9M tokens expected from the cache were read back (95 %)".
    public var expected: String?
    /// The misses, most tokens first.
    public var misses: [Miss]
    /// "expired 4 · effort changed 1 · model changed 1".
    public var reasons: String
    /// A miss nothing LOW did explains (`unknown`): the alarm.
    public var alarm: Bool

    public init?(_ s: UsageSummary) {
        let u = s.total.usage
        let prompt = UsageWords.read(u)
        guard prompt > 0, let pct = UsageWords.cachedPercent(u) else { return nil }
        parts = [
            Part(key: "cached", label: "Cached input", tokens: u.cacheRead, slot: 0),
            Part(key: "fresh", label: "Fresh input", tokens: u.input, slot: 1),
            Part(key: "written", label: "Written to cache", tokens: u.cacheWrite, slot: 2),
        ]
        misses = s.cacheMisses.map {
            Miss(
                reason: $0.reason, words: UsageWords.missReason($0.reason), requests: $0.requests,
                tokens: $0.tokens, costUsd: $0.costUsd)
        }
        alarm = s.cacheMisses.contains { $0.reason == .unknown }
        let count = s.cacheMisses.reduce(0) { $0 + $1.requests }
        let tokens = s.cacheMisses.reduce(0) { $0 + $1.tokens }
        let priced = s.cacheMisses.compactMap(\.costUsd)
        var head = ["\(pct) % of input read from cache"]
        var spokenHead = ["\(pct) percent of input read from cache"]
        if count == 0 {
            head.append("no avoidable misses")
            spokenHead.append("no avoidable misses")
        } else {
            let misses = "\(UsageWords.count(count)) avoidable miss\(count == 1 ? "" : "es")"
            let reread =
                priced.isEmpty
                ? "\(UsageWords.compact(tokens)) re-read"
                : "\(UsageWords.money(priced.reduce(0, +))) re-read"
            head += [misses, reread]
            spokenHead += [misses, reread]
        }
        line = head.joined(separator: " · ")
        spoken = spokenHead.joined(separator: ", ")
        reasons = s.cacheMisses.map { "\(UsageWords.missReason($0.reason)) \($0.requests)" }
            .joined(separator: " · ")
        if let expect = s.total.cacheExpect, expect > 0 {
            let back = StatusFormat.percent(Double(u.cacheRead), of: Double(expect))
            expected =
                "\(UsageWords.compact(min(u.cacheRead, expect))) of the "
                + "\(UsageWords.compact(expect)) tokens expected from the cache were read back "
                + "(\(min(100, back)) %)"
        } else {
            expected = nil
        }
    }
}

/// "When you work" (6.13): the 53 weeks to today as a grid of days, a column a week from
/// Monday, in four strengths of the chart's metric. One focus stop; a click picks a day.
public struct UsageCalendar: Equatable, Sendable {
    public struct Cell: Equatable, Sendable {
        public var key: String
        public var column: Int
        /// 0 Monday … 6 Sunday.
        public var row: Int
        /// 0 for nothing, 1 to 4 by the quartiles of the active days.
        public var level: Int
        public var value: Double
    }

    public static let weeks = 53

    public var cells: [Cell] = []
    /// The columns where a month starts, and its name: "Dec".
    public var months: [(column: Int, label: String)] = []
    public var metric: UsageModel.Metric
    /// Days with any use.
    public var active = 0
    public var busiest: Cell?

    public static func == (a: UsageCalendar, b: UsageCalendar) -> Bool {
        a.cells == b.cells && a.metric == b.metric
            && a.months.map(\.column) == b.months.map(\.column)
    }

    /// The Monday that starts the first column, as a day count.
    public static func firstDay(today: Int) -> Int {
        // 1970-01-01 was a Thursday: Monday is 0 at day 4.
        let weekday = ((today - 4) % 7 + 7) % 7
        return today - weekday - (weeks - 1) * 7
    }

    public init(_ days: [UsagePoint], metric: UsageModel.Metric, today: String, now: Bool = false) {
        self.metric = metric
        guard let end = UsageWords.ordinal(today) else { return }
        let first = Self.firstDay(today: end)
        var byDay: [Int: Double] = [:]
        for p in days {
            guard let n = UsageWords.ordinal(p.key) else { continue }
            byDay[n] =
                metric == .cache
                ? Double(p.totals.usage.cacheRead) : UsageSeries.value(p.totals, metric, now: now)
        }
        let values = byDay.values.filter { $0 > 0 }.sorted()
        active = values.count
        func level(_ v: Double) -> Int {
            guard v > 0, !values.isEmpty else { return 0 }
            let rank = values.firstIndex { $0 >= v } ?? values.count - 1
            return min(4, 1 + rank * 4 / values.count)
        }
        for n in first...end {
            let v = byDay[n] ?? 0
            let cell = Cell(
                key: UsageWords.dayKey(n), column: (n - first) / 7, row: (n - first) % 7,
                level: level(v), value: v)
            cells.append(cell)
            if v > 0, v > (busiest?.value ?? 0) { busiest = cell }
        }
        // A month's name over the first column whose Monday is in it; one too close to the
        // next is left out.
        var last = 0
        for column in 0..<Self.weeks {
            let month = UsageWords.civil(first + column * 7).month
            if month != last {
                if let prev = months.last, column - prev.column < 3 { months.removeLast() }
                months.append((column, UsageWords.months[month - 1]))
                last = month
            }
        }
    }

    /// Its accessible value: "212 active days. Busiest: Wed 25 Nov, $0.534".
    public var spoken: String {
        var text = "\(UsageWords.count(active)) active day\(active == 1 ? "" : "s")."
        if let b = busiest {
            text += " Busiest: \(UsageWords.dayLabel(b.key) ?? b.key), \(words(b.value))"
        }
        return text
    }

    /// A day's value as the calendar words it.
    public func words(_ v: Double) -> String {
        metric == .cache
            ? "\(UsageWords.compact(Int(v))) cached" : UsageSeries.words(v, metric)
    }

    /// The cell at a column and row, if that day is in the grid.
    public func cell(column: Int, row: Int) -> Cell? {
        let i = column * 7 + row
        return cells.indices.contains(i) ? cells[i] : nil
    }
}
