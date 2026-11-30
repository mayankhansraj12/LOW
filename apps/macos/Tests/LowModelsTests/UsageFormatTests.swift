import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// The words of cost and usage (ui-spec 7.9, 6.13) against the fixture the Rust views read
/// too (`tests/fixtures/ui/usage-format.json`), and the chart's geometry.
@Suite("Usage words and chart geometry")
struct UsageFormatTests {
    struct Format: Decodable {
        struct SessionCase: Decodable {
            var `case`: String
            var stats: SessionStats
            var billing: Billing?
            var price: Rate?
            var status: String?
            var inspector: String?
        }
        struct CellCase: Decodable {
            var `case`: String
            var billing: Billing
            var costUsd: Double?
            var unpriced: Int?
            var apiEquivUsd: Double?
            var cell: String
            var long: String

            enum CodingKeys: String, CodingKey {
                case `case`, billing, unpriced, cell, long
                case costUsd = "cost_usd"
                case apiEquivUsd = "api_equiv_usd"
            }
        }
        struct UnitCase: Decodable {
            var days: Int
            var unit: SeriesUnit
        }
        struct AsOfCase: Decodable {
            var asOf: String
            var updated: String?
            var today: String
            var words: String

            enum CodingKeys: String, CodingKey {
                case updated, today, words
                case asOf = "as_of"
            }
        }
        var sessionCost: [SessionCase]
        var costCell: [CellCase]
        var seriesUnit: [UnitCase]
        var pricesAsOf: [AsOfCase]
        var estimateFoot: String
        var notConfigured: String

        enum CodingKeys: String, CodingKey {
            case sessionCost = "session_cost"
            case costCell = "cost_cell"
            case seriesUnit = "series_unit"
            case pricesAsOf = "prices_as_of"
            case estimateFoot = "estimate_foot"
            case notConfigured = "not_configured"
        }
    }

    static var ui: URL {
        Fixture.directory.deletingLastPathComponent().appendingPathComponent("ui")
    }

    static func format() throws -> Format {
        let data = try Data(contentsOf: ui.appendingPathComponent("usage-format.json"))
        return try JSONDecoder().decode(Format.self, from: data)
    }

    /// The `by_model` summary of `usage-summary.json`.
    static func summary(_ key: String = "by_model") throws -> UsageSummary {
        let data = try Data(contentsOf: ui.appendingPathComponent("usage-summary.json"))
        let all = try JSONDecoder().decode([String: JSONValue].self, from: data)
        return try #require(all[key]).decode(UsageSummary.self)
    }

    @Test("a session's cost reads as the fixture says, for every case")
    func sessionCost() throws {
        let f = try Self.format()
        #expect(f.sessionCost.count == 8)
        for c in f.sessionCost {
            let words = UsageWords.sessionCost(c.stats, billing: c.billing, price: c.price)
            #expect(words.status == c.status, "\(c.case)")
            #expect(words.inspector == c.inspector, "\(c.case)")
        }
    }

    @Test("a row's Cost cell and its long form read as the fixture says")
    func costCell() throws {
        let f = try Self.format()
        #expect(f.costCell.count == 6)
        for c in f.costCell {
            let words = UsageWords.costCell(
                billing: c.billing, cost: c.costUsd, unpriced: c.unpriced, apiEquiv: c.apiEquivUsd)
            #expect(words.cell == c.cell, "\(c.case)")
            #expect(words.long == c.long, "\(c.case)")
        }
    }

    @Test("the chart's bucket switches at 92 and 730 days")
    func seriesUnit() throws {
        for c in try Self.format().seriesUnit {
            #expect(UsageWords.seriesUnit(days: c.days) == c.unit, "\(c.days) days")
        }
    }

    @Test("the prices' date, the foot and the words for a build without an address")
    func prices() throws {
        let f = try Self.format()
        for c in f.pricesAsOf {
            #expect(
                UsageWords.pricesAsOf(asOf: c.asOf, updated: c.updated, today: c.today) == c.words)
        }
        #expect(UsageWords.estimateFoot(asOf: "2026-11-29") == f.estimateFoot)
        #expect(UsageWords.notConfigured == f.notConfigured)
        #expect(
            UsageWords.updated(PricesUpdated(asOf: "2026-12-15", changed: 3, added: 2))
                == "3 prices changed, 2 added.")
        #expect(UsageWords.updated(PricesUpdated(asOf: "x", added: 1)) == "1 price added.")
        #expect(UsageWords.updated(PricesUpdated(asOf: "x")) == "No prices changed.")
    }

    @Test("days, ISO weeks and months as dates and spans")
    func dates() {
        #expect(UsageWords.dayLabel("2026-11-25") == "Wed 25 Nov")
        #expect(UsageWords.dayLabel("1969-12-31") == "Wed 31 Dec")
        #expect(UsageWords.date("2026-05-01") == "1 May 2026")
        #expect(UsageWords.span("2026-11-23", "2026-11-29") == "23 to 29 Nov")
        #expect(UsageWords.span("2026-11-30", "2026-12-06") == "30 Nov to 6 Dec")
        #expect(UsageWords.span("2025-12-30", "2026-01-05") == "30 Dec 2025 to 5 Jan 2026")
        #expect(UsageWords.days(from: "2026-11-23", to: "2026-11-29") == 7)
        #expect(UsageWords.bucket("2026-W48")! == ("2026-11-23", "2026-11-29"))
        #expect(UsageWords.bucket("2026-W01")! == ("2025-12-29", "2026-01-04"))
        #expect(UsageWords.bucket("2024-02")! == ("2024-02-01", "2024-02-29"))
        #expect(UsageWords.bucket("2026-12")! == ("2026-12-01", "2026-12-31"))
        #expect(UsageWords.bucketLabel("2026-W48") == "week of 23 Nov")
        #expect(UsageWords.bucketLabel("2026-11") == "Nov 2026")
        for n in [-800, -1, 0, 1, 20_000, 20_786] {
            let c = UsageWords.civil(n)
            #expect(UsageWords.ordinal(c.year, c.month, c.day) == n)
        }
    }

    @Test("prices per million tokens and the inspector's Price row")
    func perMillion() {
        #expect(UsageWords.perMillion(4) == "$4")
        #expect(UsageWords.perMillion(0.2) == "$0.20")
        #expect(UsageWords.perMillion(0.125) == "$0.125")
        #expect(UsageWords.perMillion(1.5) == "$1.50")
        var rate = Rate(id: "shipped:2026-11-29:434e229b", input: 4, output: 20)
        rate.asOf = "2026-11-29"
        #expect(
            UsageWords.price(rate) == "$4 in / $20 out per million tokens · as of 29 Nov 2026")
    }

    @Test("the chart's name says the range and its highest bucket")
    @MainActor func chartName() throws {
        let s = try Self.summary()
        let highest = (key: "2026-11-25", value: 0.5341)
        #expect(
            UsageWords.chartName(
                metric: .cost, unit: s.seriesUnit, from: s.from, to: s.to, highest: highest)
                == "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25 Nov")
        #expect(
            UsageWords.chartName(metric: .tokens, unit: .week, from: s.from, to: s.to, highest: nil)
                == "Tokens per week, 23 to 29 Nov. No usage")
    }

    @Test("the status line and the inspector say who pays, as the fixture words it")
    @MainActor func statusAndInspector() throws {
        let f = try Self.format()
        let id: SessionID = "20261129-0915-k3f9aq"
        for c in f.sessionCost {
            var status = Status(
                model: c.billing == .local ? "local/bonsai-2.5-27b" : "anthropic/claude-opus-5-5")
            status.stats = c.stats
            status.billing = c.billing
            status.price = c.price
            let line = StatusModel(session: id, client: FakeHost(), env: .testing())
            line.reset(SessionState(id: id, cwd: "/p", totalCells: 0, cells: [], status: status))
            // `nil`: the speeds, which these stats do not have.
            #expect(line.rates == c.status, "\(c.case)")
            let facts = ModelFacts(status: status, session: id, cwd: "/p")
            let cost = facts.session.first { $0.label == "Cost" }?.value
            #expect(cost == c.inspector, "\(c.case)")
        }
        // A metered session also shows its price and its cache writes.
        var status = Status(model: "anthropic/claude-opus-5-5")
        status.stats.usage.input = 1200
        status.stats.usage.cacheRead = 48000
        status.stats.usage.cacheWrite = 900
        status.stats.usage.reasoning = 300
        status.billing = .metered
        var rate = Rate(id: "shipped:2026-11-29:434e229b", input: 4, output: 20)
        rate.asOf = "2026-11-29"
        status.price = rate
        let facts = ModelFacts(status: status, session: id, cwd: "")
        let rows = Dictionary(uniqueKeysWithValues: facts.session.map { ($0.label, $0.value) })
        #expect(rows["Input tokens"] == "50.1K · 48K cached")
        #expect(rows["Cache writes"] == "900")
        #expect(rows["Reasoning tokens"] == "300")
        #expect(rows["Price"] == "$4 in / $20 out per million tokens · as of 29 Nov 2026")
        // A local model keeps its speeds on the line.
        var local = Status(model: "local/bonsai-2.5-27b")
        local.billing = .local
        local.stats.lastReadTps = 400
        let line = StatusModel(session: id, client: FakeHost(), env: .testing())
        line.reset(SessionState(id: id, cwd: "/p", totalCells: 0, cells: [], status: local))
        #expect(line.rates == "input 400 tok/s")
    }

    /// The shared page rules of D2-06 (`geometry`): bar widths, date steps, dates,
    /// gridlines, the legend's footnote and when a sparkline is drawn.
    @Test("the chart's geometry is the fixture's: bars, dates, gridlines, legend, sparklines")
    func geometry() throws {
        struct Geometry: Decodable {
            var barWidth: [[Double]]
            var dateStep: [[Int]]
            var barDate: [[String]]
            var gridlines: [[JSONValue]]
            var legendFoot: [[JSONValue]]
            var sparkShown: [[JSONValue]]

            enum CodingKeys: String, CodingKey {
                case barWidth = "bar_width"
                case dateStep = "date_step"
                case barDate = "bar_date"
                case gridlines
                case legendFoot = "legend_foot"
                case sparkShown = "spark_shown"
            }
        }
        struct Doc: Decodable { var geometry: Geometry }
        let data = try Data(contentsOf: Self.ui.appendingPathComponent("usage-format.json"))
        let g = try JSONDecoder().decode(Doc.self, from: data).geometry
        #expect(g.barWidth.count == 9)
        for c in g.barWidth { #expect(UsageGeometry.barWidth(c[0]) == c[1], "\(c[0])") }
        for c in g.dateStep { #expect(UsageGeometry.dateStep(c[0]) == c[1], "\(c[0])") }
        for c in g.barDate { #expect(UsageGeometry.barDate(c[0]) == c[1]) }
        let lines = UsageGeometry.gridlines(0.534, .cost)
        #expect(lines.map(\.label) == g.gridlines.compactMap { $0[1].stringValue })
        #expect(lines.map(\.at) == g.gridlines.compactMap { try? $0[0].decode(Double.self) })
        for c in g.legendFoot {
            let left = try c[0].decode([String].self)
            let foot = UsageGeometry.legendFoot(
                UsageGeometry.Legend(shown: [0], leftOut: left), .cost, noun: "model")
            #expect(foot == c[1].stringValue)
        }
        #expect(
            UsageGeometry.legendFoot(UsageGeometry.Legend(shown: [0]), .cost, noun: "model") == nil)
        for c in g.sparkShown {
            let values = try c[0].decode([Double?].self)
            #expect(UsageGeometry.sparkShown(values) == c[1].boolValue)
        }
        // L-07: a row's tokens per turn, "—" without turns.
        var t = UsageTotals()
        #expect(UsageGeometry.perTurnCell(t) == "\u{2014}")
        t.turns = 4
        t.usage.input = 3000
        t.usage.output = 1000
        #expect(UsageGeometry.perTurnCell(t) == "1K")
        #expect(UsageWords.chartTitle(.cost, unit: .day) == "Cost by day")
        #expect(UsageWords.chartTitle(.tokens, unit: .week) == "Tokens by week")
    }

    @Test("the legend lists only the series above zero and says what it left out")
    func legend() {
        func group(_ key: String, cost: Double?, api: Double? = nil, unpriced: Int? = nil)
            -> SeriesGroup
        {
            var t = UsageTotals()
            t.requests = 3
            t.costUsd = cost
            t.apiEquivUsd = api
            t.unpriced = unpriced
            return SeriesGroup(
                key: key, label: String(key.split(separator: "/").last ?? ""), totals: t)
        }
        let groups = [
            group("anthropic/claude", cost: 1.2), group("chatgpt/gpt-5.2", cost: 0, api: 0.5),
            group("local/bonsai", cost: nil), group("x/granite", cost: nil, unpriced: 2),
        ]
        let l = UsageGeometry.legend(groups, .cost, now: false)
        #expect(l.shown == [0])
        #expect(l.leftOut == ["gpt-5.2 (plan)", "bonsai", "granite (no price)"])
        #expect(
            UsageGeometry.legendFoot(l, .cost, noun: "model")
                == "3 models have no cost here: gpt-5.2 (plan), bonsai, granite (no price)")
        #expect(UsageGeometry.legend(groups, .requests, now: false).shown == [0, 1, 2, 3])
    }
}
