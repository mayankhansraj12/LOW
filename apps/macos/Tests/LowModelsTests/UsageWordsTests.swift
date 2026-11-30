import Foundation
import LowProtocol
import Testing

@testable import LowModels

/// The Usage page's words (ui-spec 6.13) against `tests/fixtures/ui/usage-format.json`, the
/// cases `low_view::usage` checks in Rust and the egui page draws: the tiles, the speeds,
/// Where it went, Cache health, the calendar, the chart's name and tooltips, the exact
/// figures, the tables' columns and cells, the requests and the waterfall. Each case names
/// a summary (or the records) of `usage-summary.json` and a `patch` merged into it.
@Suite("Usage page words, as usage-format.json says them")
struct UsageWordsTests {
    static func load(_ name: String) throws -> JSONValue {
        let url = UsageFormatTests.ui.appendingPathComponent(name)
        return try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: url))
    }

    static let format = try! load("usage-format.json")
    static let data = try! load("usage-summary.json")

    /// `patch` merged into `base`: objects key by key (null removes), arrays of the same
    /// length element by element (null keeps), anything else replaces.
    static func merge(_ base: JSONValue, _ patch: JSONValue) -> JSONValue {
        switch (base, patch) {
        case (.object(var b), .object(let p)):
            for (k, v) in p {
                if v == .null { b[k] = nil } else { b[k] = merge(b[k] ?? .null, v) }
            }
            return .object(b)
        case (.array(let b), .array(let p)) where b.count == p.count:
            return .array(zip(b, p).map { $1 == .null ? $0 : merge($0, $1) })
        default:
            return patch
        }
    }

    static func patched(_ v: JSONValue, _ c: JSONValue) -> JSONValue {
        c["patch"].map { merge(v, $0) } ?? v
    }

    static func summary(_ c: JSONValue) throws -> UsageSummary {
        let key = try #require(c["summary"]?.stringValue)
        return try patched(#require(data[key]), c).decode(UsageSummary.self)
    }

    static func records(_ c: JSONValue) throws -> [UsageRecord] {
        let key = try #require(c["records"]?.stringValue)
        return try patched(#require(data[key]?["records"]), c).decode([UsageRecord].self)
    }

    static func metric(_ c: JSONValue) throws -> UsageModel.Metric {
        try #require(c["metric"]?.stringValue.flatMap(UsageModel.Metric.init(rawValue:)))
    }

    static func cases(_ section: String) throws -> [JSONValue] {
        guard case .array(let all)? = format[section], !all.isEmpty else {
            Issue.record("no cases of \(section)")
            return []
        }
        return all
    }

    static func s(_ v: String?) -> JSONValue { v.map { .string($0) } ?? .null }
    static func strings(_ v: [String]) -> JSONValue { .array(v.map { .string($0) }) }

    static func ink(_ i: UsageTip.Ink?) -> JSONValue {
        switch i {
        case .series(let n)?: .string("series \(n)")
        case .other?: "other"
        case .warning?: "warning"
        case nil: .null
        }
    }

    static func tip(_ t: UsageTip) -> JSONValue {
        [
            "head": s(t.head),
            "lines": .array(
                t.lines.map { ["ink": ink($0.ink), "value": s($0.value), "name": s($0.name)] }),
        ]
    }

    /// Each output of a case is what the Mac words say.
    static func check(_ section: String, _ c: JSONValue, _ got: [String: JSONValue]) {
        let name = c["case"]?.stringValue ?? "?"
        for (k, v) in got {
            #expect(c[k] == v, "\(section): \(name) › \(k)")
        }
    }

    @Test("the tiles: value, note, metric and spoken value")
    func tiles() throws {
        for c in try Self.cases("tiles") {
            let reprice = c["reprice"]?.boolValue ?? false
            let tiles = UsageTile.tiles(try Self.summary(c), reprice: reprice)
            Self.check(
                "tiles", c,
                [
                    "tiles": .array(
                        tiles.map {
                            [
                                "label": Self.s($0.label), "value": Self.s($0.value),
                                "note": Self.s($0.note), "note2": Self.s($0.note2),
                                "metric": Self.s($0.metric?.rawValue),
                                "spoken": Self.s($0.spoken),
                            ]
                        })
                ])
        }
    }

    @Test("Speed by who pays")
    func speeds() throws {
        for c in try Self.cases("speed_lines") {
            Self.check(
                "speed_lines", c,
                ["lines": Self.strings(UsageWords.speedLines(try Self.summary(c)))])
        }
        let w = try #require(Self.format["words"])
        #expect(w["speed_title"]?.stringValue == UsageWords.speedTitle)
        #expect(w["no_speeds"]?.stringValue == UsageWords.noSpeeds)
        #expect(w["not_measured"]?.stringValue == UsageWords.notMeasured)
        #expect(w["unknown_miss"]?.stringValue == UsageWords.unknownMiss)
    }

    @Test("Where it went: words, share, text and spoken value")
    func whereRows() throws {
        for c in try Self.cases("where_rows") {
            let rows = UsageWhereRow.rows(
                try Self.summary(c), metric: try Self.metric(c),
                reprice: c["reprice"]?.boolValue ?? false)
            Self.check(
                "where_rows", c,
                [
                    "rows": .array(
                        rows.map {
                            [
                                "key": Self.s($0.row.key), "label": Self.s($0.label),
                                "words": Self.s($0.words),
                                "share": $0.share.map { .number(Double($0)) } ?? .null,
                                "text": Self.s($0.text), "spoken": Self.s($0.spoken),
                            ]
                        })
                ])
        }
    }

    @Test("Cache health: the line, the bar's parts, what was expected, the misses")
    func cacheHealth() throws {
        for c in try Self.cases("cache_health") {
            let h = UsageCacheHealth(try Self.summary(c))
            let health: JSONValue =
                h.map { h in
                    [
                        "line": Self.s(h.line), "spoken": Self.s(h.spoken),
                        "expected": Self.s(h.expected), "saved": Self.s(h.saved),
                        "unknown": .bool(h.alarm),
                        "misses": .array(
                            h.misses.map { ["name": Self.s($0.name), "detail": Self.s($0.detail)] }
                        ),
                        "parts": .array(
                            h.parts.map {
                                [
                                    "label": Self.s($0.label),
                                    "value": Self.s(UsageWords.count($0.tokens)),
                                ]
                            }),
                    ]
                } ?? .null
            Self.check("cache_health", c, ["health": health])
        }
        #expect(Self.format["cache_help"] == Self.strings(UsageWords.cacheExplainer))
    }

    @Test("When you work: its spoken value and the busiest day")
    func calendar() throws {
        for c in try Self.cases("calendar_spoken") {
            let s = try Self.summary(c)
            let cal = UsageCalendar(
                s.series, metric: try Self.metric(c), today: s.to,
                now: c["reprice"]?.boolValue ?? false)
            Self.check(
                "calendar_spoken", c,
                ["spoken": Self.s(cal.spoken), "busiest": Self.s(cal.busiest.map(cal.day))])
        }
    }

    @Test("the chart's name")
    func chartName() throws {
        for c in try Self.cases("chart_name") {
            let s = try Self.summary(c)
            let m = try Self.metric(c)
            let now = c["reprice"]?.boolValue ?? false
            let values = s.series.map { UsageSeries.value($0.totals, m, now: now) }
            let top = values.max() ?? 0
            let highest = top > 0 ? values.firstIndex(of: top).map { (s.series[$0].key, top) } : nil
            let name = UsageWords.chartName(
                metric: m, unit: s.seriesUnit, from: s.from, to: s.to,
                highest: highest.map { (key: $0.0, value: $0.1) })
            Self.check("chart_name", c, ["name": Self.s(name)])
        }
    }

    @Test("a bucket's tooltip and its spoken line")
    func bucketTip() throws {
        for c in try Self.cases("bucket_tip") {
            let s = try Self.summary(c)
            let stacked = c["stacked"]?.boolValue ?? false
            var hidden: Set<String> = []
            if case .array(let keys)? = c["hidden"] { hidden = Set(keys.compactMap(\.stringValue)) }
            let p = s.series[try #require(c["bucket"]?.intValue)]
            let tip = UsageTip.bucket(
                p, unit: s.seriesUnit, metric: try Self.metric(c),
                now: c["reprice"]?.boolValue ?? false,
                groups: stacked ? s.seriesGroups : [], hidden: hidden)
            Self.check("bucket_tip", c, ["tip": Self.tip(tip), "spoken": Self.s(tip.spoken)])
        }
    }

    @Test("a total's exact figures")
    func totalDetails() throws {
        for c in try Self.cases("total_details") {
            let s = try Self.summary(c)
            let row = c["row"]?.intValue.map { s.rows[$0] }
            let details = UsageWords.totalDetails(
                row?.totals ?? s.total, billing: row?.billing,
                now: c["reprice"]?.boolValue ?? false)
            Self.check(
                "total_details", c,
                ["details": .array(details.map { Self.strings([$0.label, $0.value]) })])
        }
    }

    @Test("a row's cells, its spoken value and the drill-down's totals line")
    func rowCells() throws {
        for c in try Self.cases("row_cells") {
            let s = try Self.summary(c)
            let r = s.rows[try #require(c["row"]?.intValue)]
            let reprice = c["reprice"]?.boolValue ?? false
            let cells = UsageWords.rowCells(
                r.totals, billing: r.billing, reprice: reprice,
                merged: c["merged"]?.boolValue ?? false)
            Self.check(
                "row_cells", c,
                [
                    "cells": .array(
                        cells.map {
                            [
                                "column": Self.s($0.column), "text": Self.s($0.text),
                                "recorded": Self.s($0.recorded),
                            ]
                        }),
                    "spoken": Self.s(
                        UsageWords.rowSpoken(r.totals, billing: r.billing, reprice: reprice)),
                    "session_totals": Self.s(
                        UsageWords.sessionTotals(r.totals, billing: r.billing)),
                ])
        }
    }

    @Test("a request's name, cells and spoken value")
    func requestCells() throws {
        for c in try Self.cases("request_cells") {
            let r = try Self.records(c)[try #require(c["index"]?.intValue)]
            let offset = try #require(c["utc_offset"]?.intValue)
            Self.check(
                "request_cells", c,
                [
                    "name": Self.s(UsageRequestWords.name(r)),
                    "cells": Self.strings(UsageRequestWords.cells(r, utcOffset: offset)),
                    "spoken": Self.s(UsageRequestWords.spoken(r, utcOffset: offset)),
                ])
        }
    }

    @Test("the waterfall: its spoken value, its title and each request's tooltip")
    func waterfall() throws {
        for c in try Self.cases("waterfall_spoken") {
            let rs = try Self.records(c)
            let tips = UsageWaterfall.shown(rs).enumerated().map {
                Self.tip(UsageTip.request($1, number: $0 + 1, utcOffset: 0))
            }
            Self.check(
                "waterfall_spoken", c,
                [
                    "spoken": Self.s(UsageWaterfall.spoken(rs)),
                    "title": Self.s(UsageWords.waterfallTitle(rs.count)), "tips": .array(tips),
                ])
        }
        if case .array(let titles)? = Self.format["words"]?["waterfall_title"] {
            for t in titles {
                #expect(
                    t[safe: 1] == Self.s(UsageWords.waterfallTitle(t[safe: 0]?.intValue ?? 0)))
            }
        }
    }

    @Test("the class lines under the tiles")
    func classLines() throws {
        for c in try Self.cases("class_lines") {
            let lines = UsageWords.classLines(try Self.summary(c))
            Self.check(
                "class_lines", c,
                [
                    "lines": .array(
                        lines.map { ["name": Self.s($0.label), "detail": Self.s($0.detail)] })
                ])
        }
    }

    @Test("the columns, their help, the kinds, the bar parts and the numbers")
    func fixed() throws {
        let f = Self.format
        let cols = try #require(f["columns"])
        #expect(cols["table"] == Self.strings(UsageWords.tableColumns))
        #expect(cols["tokens"]?.stringValue == UsageWords.tokensColumn)
        #expect(cols["requests"] == Self.strings(UsageWords.requestColumns))
        #expect(UsageModel.Column.allCases.map(\.label) == UsageWords.tableColumns)
        let help = try #require(cols["help"]?.objectValue)
        for label in UsageWords.tableColumns + [UsageWords.tokensColumn] {
            #expect(help[label]?.stringValue == UsageWords.columnHelp(label), "\(label)")
        }
        let kinds = try #require(f["kind_names"]?.objectValue)
        for k in [UsageKind.turn, .subAgent, .compaction, .prewarm, .bench, .unknown] {
            #expect(kinds[k.rawValue]?.stringValue == UsageWords.kindName(k), "\(k)")
        }
        #expect(
            f["words"]?["bar_parts"]
                == Self.strings(
                    UsageSeries.tokenParts.map(\.label) + [UsageSeries.cacheParts[1].label]))
        if case .array(let toks)? = f["numbers"]?["tokens"] {
            for t in toks {
                let n = try #require(t[safe: 0]?.intValue)
                #expect(t[safe: 1]?.stringValue == UsageWords.compact(n), "\(n)")
            }
        }
        if case .array(let durs)? = f["numbers"]?["duration"] {
            for d in durs {
                let ms = try #require(d[safe: 0]?.intValue)
                #expect(d[safe: 1]?.stringValue == UsageWords.duration(ms: ms), "\(ms)")
            }
        }
    }
}

extension JSONValue {
    fileprivate subscript(safe i: Int) -> JSONValue? {
        if case .array(let a) = self, a.indices.contains(i) { return a[i] }
        return nil
    }
}
