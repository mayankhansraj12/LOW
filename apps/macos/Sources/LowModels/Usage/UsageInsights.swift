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
    /// The note's second line (`low_view::usage::Tile::note2`): a tile's note is exactly
    /// two lines, so tiles in a row line up (bug 18); empty when there is nothing to say.
    public var note2: String = ""
    /// The sparkline, each point 0 to 1 of its height; `nil` where a bucket has no figure.
    public var spark: [Double?]
    public var metric: UsageModel.Metric?
    public var id: String { kind.rawValue }

    /// What assistive technology reads as its value: "$2.45, ChatGPT plan: about $0.548 at
    /// API prices", "62 percent cached, saved $13.95".
    public var spoken: String {
        let v = value.replacingOccurrences(of: " %", with: " percent")
        return ([v] + [note, note2].filter { !$0.isEmpty }).joined(separator: ", ")
    }

    /// The words after a figure divided by turns (`low_view::format::PER_TURN`).
    public static let perTurn = "per turn"

    /// A count of cache writes: "—" when the route does not report them
    /// (`low_view::format::cache_writes`).
    public static func cacheWrites(_ u: Usage) -> String {
        u.cacheWrite == 0 && u.cacheWriteReported == false ? "—" : UsageWords.compact(u.cacheWrite)
    }

    /// The tiles of a summary (`low_view::usage::tiles`); with `reprice`, Spend at today's
    /// prices.
    public static func tiles(_ s: UsageSummary?, reprice: Bool) -> [UsageTile] {
        let t = s?.total ?? UsageTotals()
        let points = s?.series ?? []
        let cost = reprice ? (t.costNowUsd ?? t.costUsd) : t.costUsd
        var costNote = UsageWords.estimate
        if let s, let line = UsageWords.planAPILine(s, reprice: reprice) {
            costNote = line
        } else if reprice, let recorded = t.costUsd, t.costNowUsd != nil {
            costNote = "\(UsageWords.money(recorded)) recorded"
        }
        let input = UsageWords.read(t.usage)

        let cacheNote: String
        if let saved = t.savedUsd, saved > 0 {
            cacheNote = "saved \(UsageWords.money(saved))"
        } else if t.usage.cacheRead > 0 {
            cacheNote = "\(UsageWords.compact(t.usage.cacheRead)) cached"
        } else {
            cacheNote = input > 0 ? "nothing cached" : ""
        }

        var speed = UsageWords.notMeasured
        if let tps = t.outTps, tps > 0 { speed = UsageWords.speed(tps) }
        let speedNote = t.ttftMs.map { UsageWords.firstToken(ms: $0) } ?? ""

        var work = UsageWords.duration(ms: t.wallMs)
        if t.retries > 0 { work += " · \(UsageWords.count(t.retries)) retried" }

        // The second lines: per turn where the turns are known, and the cache writes.
        let turns = (t.turns ?? 0) > 0 ? t.turns : nil
        var spend2 = ""
        if let cost, let turns { spend2 = "\(UsageWords.money(cost / Double(turns))) \(perTurn)" }
        var tokens2 = ""
        if let turns {
            tokens2 = "\(UsageWords.compact((input + t.usage.output) / turns)) \(perTurn)"
        }
        let cache2 =
            input > 0 || t.usage.cacheWriteReported == false ? "writes \(cacheWrites(t.usage))" : ""
        var work2 = ""
        if let turns { work2 = turns == 1 ? "1 turn" : "\(UsageWords.count(turns)) turns" }

        return [
            UsageTile(
                kind: .spend, label: "Spend", value: UsageWords.money(cost ?? 0),
                note: costNote, note2: spend2,
                spark: UsageSpark.points(
                    points.map { UsageSeries.value($0.totals, .cost, now: reprice) }),
                metric: .cost),
            UsageTile(
                kind: .tokens, label: "Tokens",
                value: UsageWords.compact(input + t.usage.output),
                note:
                    "\(UsageWords.compact(input)) input · \(UsageWords.compact(t.usage.output)) output",
                note2: tokens2,
                spark: UsageSpark.points(points.map { UsageSeries.value($0.totals, .tokens) }),
                metric: .tokens),
            UsageTile(
                kind: .cache, label: "Cache",
                value: "\(UsageWords.cachedPercent(t.usage) ?? 0) % cached",
                note: cacheNote, note2: cache2,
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
                note2: work2,
                spark: UsageSpark.points(points.map { Double($0.totals.requests) }),
                metric: .requests),
        ]
    }
}

/// One row of "Where it went" (6.13, `low_view::usage::where_rows`): a group of the table,
/// its value by the chart's metric, and its bar's length as a share of the largest.
public struct UsageWhereRow: Equatable, Sendable, Identifiable {
    /// The most rows the card lists; the table has the rest.
    public static let limit = 8

    public var row: UsageRow
    public var label: String
    /// The value its bar stands for; a plan's worth at API prices is never a cost.
    public var value: Double
    /// "$2.45 +", "Plan · ~$0.548", "Local", "3.3M tokens", "3.1M cached", "289 requests".
    public var words: String
    /// Its share of the range, in whole percent; `nil` at zero.
    public var share: Int?
    /// Its bar, 0 to 1 of the longest.
    public var fraction: Double
    /// The chart's colour slot when the chart is stacked by the same groups, else 0.
    public var slot: Int
    public var id: String { row.key }

    /// What its row shows at the right: "$2.45 · 82 %", "Local".
    public var text: String { share.map { "\(words) · \($0) %" } ?? words }

    /// Its accessible value: "$2.45 +, 82 percent".
    public var spoken: String { share.map { "\(words), \($0) percent" } ?? words }

    public static func rows(
        _ s: UsageSummary, metric: UsageModel.Metric, reprice: Bool,
        legend: [UsageSeries.Segment] = []
    ) -> [UsageWhereRow] {
        let total = UsageSeries.value(s.total, metric, now: reprice)
        let ranked = s.rows.map { ($0, UsageSeries.value($0.totals, metric, now: reprice)) }
            .enumerated().sorted {
                $0.element.1 != $1.element.1 ? $0.element.1 > $1.element.1 : $0.offset < $1.offset
            }.map(\.element).prefix(limit)
        let high = ranked.first?.1 ?? 0
        let slots = Dictionary(legend.map { ($0.key, $0.slot) }, uniquingKeysWith: { a, _ in a })
        return ranked.map { row, v in
            let words =
                metric == .cost
                ? UsageWords.costCell(row.totals, billing: row.billing, now: reprice).cell
                : UsageWords.valueWords(v, metric)
            return UsageWhereRow(
                row: row, label: row.label, value: v, words: words,
                share: v > 0 && total > 0 ? StatusFormat.percent(v, of: total) : nil,
                fraction: high > 0 ? v / high : 0, slot: slots[row.key] ?? 0)
        }
    }
}

/// The Cache health card (6.13, plan-frontier 3.4.5; `low_view::usage::cache_health`): how
/// much of the input was cached, what the misses that could have been avoided re-read, and
/// why.
public struct UsageCacheHealth: Equatable, Sendable {
    /// One part of the input bar.
    public struct Part: Equatable, Sendable, Identifiable {
        public var key: String
        /// "Cached tokens", "Uncached input tokens", "Cache writes".
        public var label: String
        public var tokens: Int
        /// The chart's colour slot: the Tokens metric's for the same part.
        public var slot: Int
        public var id: String { key }
    }

    /// The misses of one reason.
    public struct Miss: Equatable, Sendable, Identifiable {
        public var reason: CacheMiss
        /// "Expired", "Effort changed".
        public var name: String
        /// "4 requests · 192K tok re-read · $0.864".
        public var detail: String
        public var id: String { reason.rawValue }
    }

    /// "62 % of input cached · 6 avoidable misses · $1.08 re-read".
    public var line: String
    /// The same, as assistive technology reads it: "62 percent of input cached, 6 avoidable
    /// misses, $1.08 re-read".
    public var spoken: String {
        line.replacingOccurrences(of: " % ", with: " percent ")
            .replacingOccurrences(of: " · ", with: ", ")
    }
    /// Cached input, uncached input and cache writes, in tokens.
    public var parts: [Part]
    /// "3.7M of the 3.9M tokens expected from the cache were cached (95 %)".
    public var expected: String?
    /// "Saved $13.95 against uncached prices".
    public var saved: String?
    /// The misses by reason, in the host's order.
    public var misses: [Miss]
    /// A miss nothing LOW did explains (`unknown`): the alarm.
    public var alarm: Bool

    public init?(_ s: UsageSummary) {
        let u = s.total.usage
        guard let pct = UsageWords.cachedPercent(u) else { return nil }
        parts = [
            Part(
                key: "cached", label: UsageSeries.tokenParts[0].label, tokens: u.cacheRead, slot: 0),
            Part(key: "fresh", label: UsageSeries.tokenParts[1].label, tokens: u.input, slot: 1),
            Part(
                key: "written", label: UsageSeries.tokenParts[2].label, tokens: u.cacheWrite,
                slot: 2),
        ]
        misses = s.cacheMisses.map { m in
            var detail =
                "\(UsageWords.requests(m.requests)) · \(UsageWords.compact(m.tokens)) tok re-read"
            if let c = m.costUsd { detail += " · \(UsageWords.money(c))" }
            let words = UsageWords.missReason(m.reason)
            return Miss(
                reason: m.reason, name: words.prefix(1).uppercased() + words.dropFirst(),
                detail: detail)
        }
        alarm = s.cacheMisses.contains { $0.reason == .unknown }
        let count = s.cacheMisses.reduce(0) { $0 + $1.requests }
        var head = ["\(pct) % of input cached"]
        if count == 0 {
            head.append("no avoidable misses")
        } else {
            head.append("\(UsageWords.count(count)) avoidable miss\(count == 1 ? "" : "es")")
            let priced = s.cacheMisses.compactMap(\.costUsd)
            let tokens = s.cacheMisses.reduce(0) { $0 + $1.tokens }
            head.append(
                priced.isEmpty
                    ? "\(UsageWords.compact(tokens)) tok re-read"
                    : "\(UsageWords.money(priced.reduce(0, +))) re-read")
        }
        line = head.joined(separator: " · ")
        if let expect = s.total.cacheExpect, expect > 0 {
            let got = min(u.cacheRead, expect)
            expected =
                "\(UsageWords.compact(got)) of the \(UsageWords.compact(expect)) tokens expected "
                + "from the cache were cached "
                + "(\(StatusFormat.percent(Double(got), of: Double(expect))) %)"
        } else {
            expected = nil
        }
        saved = s.total.savedUsd.flatMap {
            $0 > 0 ? "Saved \(UsageWords.money($0)) against uncached prices" : nil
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
            byDay[n] = UsageSeries.value(p.totals, metric, now: now)
        }
        let values = byDay.values.filter { $0 > 0 }.sorted()
        active = values.count
        // Four strengths by the quartiles of the active days (`low_view::usage::calendar`).
        func quartile(_ f: Double) -> Double {
            values.isEmpty ? 0 : values[Int((Double(values.count - 1) * f).rounded())]
        }
        let (q1, q2, q3) = (quartile(0.25), quartile(0.5), quartile(0.75))
        func level(_ v: Double) -> Int {
            guard v > 0 else { return 0 }
            return 1 + (v > q1 ? 1 : 0) + (v > q2 ? 1 : 0) + (v > q3 ? 1 : 0)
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

    /// Its accessible value (`low_view::usage::calendar_spoken`): "212 active days.
    /// Busiest: Wed 25 Nov, $0.534"; "No active days".
    public var spoken: String {
        guard active > 0 else { return "No active days" }
        let days = active == 1 ? "1 active day" : "\(UsageWords.count(active)) active days"
        guard let b = busiest else { return days }
        return "\(days). Busiest: " + day(b).replacingOccurrences(of: " · ", with: ", ")
    }

    /// A day as its tooltip says it: "Wed 25 Nov · $0.534", "Sun 29 Nov · 3.1M cached".
    public func day(_ c: Cell) -> String {
        "\(UsageWords.dayLabel(c.key) ?? c.key) · \(UsageWords.valueWords(c.value, metric))"
    }

    /// The cell at a column and row, if that day is in the grid.
    public func cell(column: Int, row: Int) -> Cell? {
        let i = column * 7 + row
        return cells.indices.contains(i) ? cells[i] : nil
    }
}
