import Foundation
import LowProtocol
import Testing

@testable import LowModels

/// The Usage page's charts and figures (ui-spec 6.13, plan-frontier 5.3) on the data of
/// `usage-summary.json`: the bars and their budget, the stacking, the tiles, Where it went,
/// Cache health, the calendar, the waterfall and the words they use.
func usage(input: Int, cacheRead: Int = 0, cacheWrite: Int = 0, output: Int = 0) -> Usage {
    var u = Usage()
    u.input = input
    u.cacheRead = cacheRead
    u.cacheWrite = cacheWrite
    u.output = output
    return u
}

@MainActor
@Suite("The Usage page's charts")
struct UsageChartTests {
    static func summary(_ key: String = "by_model") throws -> UsageSummary {
        try UsageFormatTests.summary(key)
    }

    /// `n` buckets, each stacked into `groups` groups with costs and tokens.
    static func stacked(_ n: Int, groups: Int) -> (points: [UsagePoint], groups: [SeriesGroup]) {
        let gs = (0..<groups).map { i in
            SeriesGroup(key: i == groups - 1 ? "other" : "g\(i)", label: "Group \(i)")
        }
        let points = (0..<n).map { b in
            let parts = (0..<groups).map { g in
                var t = UsageTotals()
                t.costUsd = Double(1 + (b + g) % 7)
                t.requests = 1 + g
                t.usage = usage(input: 100 * (g + 1), cacheRead: 50 * (b % 3), output: 10)
                return t
            }
            var total = UsageTotals()
            total.costUsd = parts.compactMap(\.costUsd).reduce(0, +)
            return UsagePoint(key: UsageWords.dayKey(20_000 + b), totals: total, groups: parts)
        }
        return (points, gs)
    }

    @Test("bars are whole points, at most 24 wide, the highest fills the height")
    func costBars() throws {
        let s = try Self.summary()
        let series = UsageSeries.make(s.series, groups: [], metric: .cost)
        let bars = UsageBars.layout(series, width: 700, height: 120)
        #expect(bars.count == 7 && bars.rects.count == 7)
        #expect(series.highest?.index == 2)
        let top = try #require(bars.rects.first { $0.bar == 2 })
        #expect(top.height == 120 && top.y == 0 && top.top)
        #expect(bars.rects.allSatisfy { $0.y + $0.height == 120 && $0.width == 24 && $0.slot == 0 })
        #expect(bars.bar(atX: 250) == 2 && bars.bar(atX: 701) == nil)
        #expect(UsageBars.layout(UsageSeries(metric: .cost), width: 880, height: 96).rects.isEmpty)
    }

    @Test("a token bar is cached, fresh, written to cache and output, 2 pt apart, bottom up")
    func tokenBars() throws {
        let s = try Self.summary()
        let series = UsageSeries.make(s.series, groups: [], metric: .tokens)
        #expect(
            series.legend.map(\.label) == [
                "Cached input", "Fresh input", "Written to cache", "Output",
            ])
        let bars = UsageBars.layout(series, width: 700, height: 160)
        for bar in 0..<7 {
            let parts = bars.rects.filter { $0.bar == bar }
            #expect(parts.map(\.slot) == [0, 1, 2, 3])
            for (low, high) in zip(parts, parts.dropFirst()) {
                #expect(high.y + high.height + UsageBars.gap == low.y)
            }
            #expect(parts.filter(\.top).count == 1 && parts.last?.top == true)
        }
        // Tooltips are exact, top of the stack first.
        #expect(series.tips[2].map(\.value) == ["40,412", "13,325", "476,213", "803,883"])
        #expect(series.heads[2] == "1,293,421 in · 40,412 out")
    }

    @Test("the Cache metric draws cached input and what was expected but missed")
    func cacheBars() throws {
        let s = try Self.summary()
        let series = UsageSeries.make(s.series, groups: [], metric: .cache)
        #expect(series.legend.map(\.label) == ["Cached input", "Missed the cache"])
        // 25 Nov: 803,883 read of 847,572 expected.
        #expect(series.values[2] == [803_883, 43_689])
        #expect(series.heads[2] == "62 % of input cached")
        let name = UsageWords.chartName(
            metric: .cache, unit: .day, from: s.from, to: s.to,
            highest: (key: "2026-11-25", value: 803_883))
        #expect(name == "Cache per day, 23 to 29 Nov. Highest 804K cached on Wed 25 Nov")
    }

    @Test("stacked by model: one segment a group, colour by the group, hidden ones left out")
    func stackedBars() throws {
        let s = try Self.summary("by_model_stacked")
        let series = UsageSeries.make(s.series, groups: s.seriesGroups, metric: .requests)
        #expect(series.legend.map(\.slot) == [0, 1, 2, 3])
        #expect(series.legend.first?.label == "claude-opus-5-5")
        for (i, p) in s.series.enumerated() {
            #expect(series.totals[i] == Double(p.totals.requests))
        }
        let hidden = UsageSeries.make(
            s.series, groups: s.seriesGroups, metric: .requests,
            hidden: ["anthropic/claude-opus-5-5"])
        #expect(hidden.segments.map(\.slot) == [1, 2, 3])
        // The highest bar fills the height again.
        let bars = UsageBars.layout(hidden, width: 700, height: 120)
        #expect(bars.rects.contains { $0.y == 0 })
        #expect(bars.rects.allSatisfy { $0.slot != 0 })
    }

    @Test("a chart stays within 400 rectangles: the smallest segments fold into Other")
    func budget() {
        // Two years of weeks, stacked by six groups: 630 segments before folding.
        let (points, groups) = Self.stacked(105, groups: 6)
        let series = UsageSeries.make(points, groups: groups, metric: .cost)
        let bars = UsageBars.layout(series, width: 880, height: 160)
        #expect(bars.rects.count <= UsageBars.budget)
        #expect(bars.rects.contains { $0.slot == UsageSeries.otherSlot })
        // Every bar keeps its height: what was folded still counts.
        for i in 0..<105 {
            let parts = bars.rects.filter { $0.bar == i }
            let h = (parts.map { $0.y + $0.height }.max() ?? 0) - (parts.map(\.y).min() ?? 0)
            let want = Int((series.totals[i] / series.top * 160).rounded())
            #expect(abs(h - want) <= 1)
        }
        // Tokens over 105 weeks: four parts, 420, folded too.
        let tokens = UsageSeries.make(points, groups: [], metric: .tokens)
        #expect(UsageBars.layout(tokens, width: 880, height: 160).rects.count <= UsageBars.budget)
        #expect(UsageWaterfall.maxBars * 5 <= UsageBars.budget)
    }

    @Test("the geometry is kept until the data, the width, the metric or the legend changes")
    func cache() throws {
        let s = try Self.summary()
        let cache = UsageChartCache()
        _ = cache.bars(s.series, version: 1, metric: .cost, width: 700, height: 120)
        _ = cache.bars(s.series, version: 1, metric: .cost, width: 700, height: 120)
        #expect(cache.layouts == 1)
        _ = cache.bars(s.series, version: 1, metric: .tokens, width: 700, height: 120)
        _ = cache.bars(s.series, version: 1, metric: .tokens, width: 640, height: 120)
        _ = cache.bars(s.series, version: 2, metric: .tokens, width: 640, height: 120)
        _ = cache.bars(
            s.series, version: 2, metric: .tokens, hidden: ["output"], width: 640, height: 120)
        _ = cache.bars(
            s.series, version: 2, metric: .tokens, hidden: ["output"], width: 640, height: 120)
        #expect(cache.layouts == 5)
    }

    @Test("the bars' entrance staggers by at most 12 ms and ends by 320 ms")
    func entrance() {
        #expect(UsageBars.grown(0, of: 7, progress: 0) == 0)
        #expect(UsageBars.grown(0, of: 7, progress: 1) == 1)
        #expect(UsageBars.grown(6, of: 7, progress: 0.2) == 0)
        #expect(UsageBars.grown(0, of: 7, progress: 0.5) > UsageBars.grown(6, of: 7, progress: 0.5))
        for n in [1, 7, 105] {
            #expect(UsageBars.grown(n - 1, of: n, progress: 0.999) > 0.99)
        }
    }

    @Test("the tiles: Spend, Tokens, Cache, Speed and Work, with their notes")
    func tiles() throws {
        let s = try Self.summary()
        let tiles = UsageTile.tiles(
            s, reprice: false, planNote: "ChatGPT plan: about $0.548 at API prices")
        #expect(tiles.map(\.label) == ["Spend", "Tokens", "Cache", "Speed", "Work"])
        #expect(
            tiles.map(\.value) == [
                "$2.45", "6.1M", "62 % cached", "27 tok/s", "412 requests",
            ])
        #expect(tiles[0].spoken == "$2.45, ChatGPT plan: about $0.548 at API prices")
        #expect(tiles[1].note == "5.9M input · 185K output")
        #expect(tiles[2].note == "saved $13.95")
        #expect(tiles[3].note == "1.4 s to first token")
        #expect(tiles[4].note.hasSuffix(" · 3 retried"))
        #expect(tiles.map(\.metric) == [.cost, .tokens, .cache, nil, .requests])
        #expect(tiles.allSatisfy { $0.spark.count == 7 })
        #expect(tiles[0].spark[2] == 1)
    }

    @Test("a sparkline has at most 92 points, each 0 to 1, gaps kept")
    func spark() {
        let long = (0..<400).map { Double($0) as Double? }
        let p = UsageSpark.points(long)
        #expect(p.count == UsageSpark.maxPoints)
        #expect(p.compactMap { $0 }.allSatisfy { (0...1).contains($0) } && p.last == 1)
        #expect(UsageSpark.points([1, nil, 2]) == [0.5, nil, 1])
        #expect(UsageSpark.points([0.5, 0.25], top: 1) == [0.5, 0.25])
    }

    @Test("Where it went ranks the groups by the metric, a share each")
    func whereRows() throws {
        let s = try Self.summary()
        let rows = UsageWhereRow.rows(s.rows, metric: .cost, reprice: false, legend: [])
        #expect(rows.map(\.label) == ["claude-opus-5-5", "gpt-6.2-sol", "bonsai-2.5-27b", "gpt-x"])
        #expect(rows.map(\.text) == ["$2.45", "Plan · ~$0.548", "Local", "no price"])
        #expect(rows[0].spoken == "$2.45, 82 percent" && rows[0].fraction == 1)
        let byCache = UsageWhereRow.rows(s.rows, metric: .cache, reprice: false, legend: [])
        #expect(byCache.first?.text == "94 % cached")
    }

    @Test("Cache health: the share cached, the avoidable misses, what they re-read, why")
    func health() throws {
        let h = try #require(UsageCacheHealth(Self.summary()))
        #expect(h.line == "62 % of input read from cache · 6 avoidable misses · $1.08 re-read")
        #expect(
            h.spoken == "62 percent of input read from cache, 6 avoidable misses, $1.08 re-read")
        #expect(h.reasons == "expired 4 · effort changed 1 · model changed 1")
        #expect(
            h.expected == "3.7M of the 3.9M tokens expected from the cache were read back (95 %)")
        #expect(h.parts.map(\.tokens) == [3_680_000, 2_180_000, 61_000])
        #expect(h.misses.first?.detail == "4 requests · 192K re-read · $0.864")
        #expect(!h.alarm)
        var none = try Self.summary()
        none.cacheMisses = []
        #expect(
            UsageCacheHealth(none)?.line == "62 % of input read from cache · no avoidable misses")
        none.total.usage = Usage()
        #expect(UsageCacheHealth(none) == nil)
    }

    @Test("When you work: 53 weeks from a Monday to today, four strengths")
    func calendar() {
        let today = "2026-11-29"
        let days = (0..<30).map { i in
            var t = UsageTotals()
            t.costUsd = Double(30 - i) / 100
            return UsagePoint(key: UsageWords.dayKey(UsageWords.ordinal(today)! - i * 3), totals: t)
        }
        let c = UsageCalendar(days, metric: .cost, today: today)
        #expect(c.cells.first.map { UsageWords.dayLabel($0.key)?.hasPrefix("Mon") } == true)
        #expect(c.cells.last?.key == today && c.cells.last?.row == 6)
        #expect(c.cells.count <= 371 && c.cells.map(\.column).max() == 52)
        #expect(c.active == 30)
        #expect(Set(c.cells.map(\.level)) == [0, 1, 2, 3, 4])
        #expect(c.spoken == "30 active days. Busiest: Sun 29 Nov, $0.300")
        #expect(c.months.count >= 12)
    }

    @Test("the waterfall: one bar a request, oldest first, a mark on a miss, in the budget")
    func waterfall() throws {
        let page = try UsageFormatTests.ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: page))
        var records = try #require(all["records"]).decode(UsagePage.self).records
        records[0].cacheMiss = .expired
        let fall = UsageWaterfall.layout(records, width: 600, height: 96)
        #expect(fall.records.map(\.atMs) == records.map(\.atMs).reversed())
        #expect(fall.rects.filter { $0.part == 4 }.map(\.bar) == [records.count - 1])
        #expect(fall.rects.allSatisfy { $0.y >= 0 && $0.y + $0.height <= 96 })
        #expect(
            UsageWaterfall.spoken(records)
                == "5 requests. Request 5 missed the cache: expired.")
        let many = Array(repeating: records[0], count: 300)
        #expect(UsageWaterfall.layout(many, width: 900, height: 96).rects.count <= UsageBars.budget)
    }

    @Test("words: millions, requests, hours, the per-request cell, input and output exactly")
    func words() {
        #expect(UsageWords.compact(999_999) == "1000K")
        #expect(
            UsageWords.compact(5_921_000) == "5.9M" && UsageWords.compact(128_400_000) == "128M")
        #expect(
            UsageWords.requests(1) == "1 request" && UsageWords.requests(1240) == "1,240 requests")
        #expect(UsageWords.bucket("2026-11-29T09")! == ("2026-11-29", "2026-11-29"))
        #expect(UsageWords.bucketLabel("2026-11-29T09") == "09:00 on Sun 29 Nov")
        #expect(UsageWords.bucketStart("2026-11-29T09") == "09:00")
        #expect(
            UsageWords.chartName(
                metric: .requests, unit: .hour, from: "2026-11-29", to: "2026-11-29",
                highest: (key: "2026-11-29T09", value: 12))
                == "Requests per hour, 29 Nov. Highest 12 requests at 09:00 on Sun 29 Nov")
        #expect(
            UsageWords.chartName(
                metric: .cost, unit: .month, from: "2025-12-01", to: "2026-11-29",
                highest: (key: "2026-03", value: 1))
                == "Cost per month, 1 Dec 2025 to 29 Nov 2026. Highest $1.00 in Mar 2026")
        let u = usage(input: 2_180_000, cacheRead: 3_680_000, cacheWrite: 61_000, output: 185_000)
        #expect(
            UsageWords.inputDetail(u)
                == "Input 5,921,000 (3,680,000 cached · 61,000 written to cache)")
        var withReasoning = u
        withReasoning.reasoning = 21_000
        #expect(UsageWords.outputDetail(withReasoning) == "Output 185,000 (21,000 reasoning)")
        var t = UsageTotals()
        t.requests = 4
        t.costUsd = 0.1
        #expect(UsageWords.perRequest(t) == "$0.025")
        t.costUsd = nil
        #expect(UsageWords.perRequest(t) == "")
        #expect(UsageWords.missReason(.system) == "system prompt changed")
    }
}
