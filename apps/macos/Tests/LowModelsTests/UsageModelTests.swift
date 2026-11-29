import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// The Usage page's model (ui-spec 6.13): what it asks and when, the row clicks, the
/// drill-down, the import banner, export and the prices sheet; on `FakeHost` with the
/// data of `usage-summary.json` and the replies of `bridge/usage.jsonl`.
@MainActor
@Suite("The Usage page's model")
struct UsageModelTests {
    static let sid: SessionID = "20261129-0915-k3f9aq"

    nonisolated static func data(_ key: String) throws -> JSONValue {
        let url = UsageFormatTests.ui.appendingPathComponent("usage-summary.json")
        let all = try JSONDecoder().decode([String: JSONValue].self, from: Data(contentsOf: url))
        return try #require(all[key])
    }

    nonisolated static func hello() -> Hello? {
        let line = #"""
            {"protocol":1,"version":"0.4.0","has_config":true,"auto_allowed":false,"low_memory":false,"total_ram_mb":32768,"paths":{"config":"/cfg/low","data":"/data/low","state":"/state/low","cache":"/cache/low"},"theme":{"name":"low-dark","dark":true,"terminal_default":false,"colors":{"background":"#000000","surface":"#000000","border":"#000000","text":"#000000","text_muted":"#000000","accent":"#000000","user":"#000000","assistant":"#000000","thinking":"#000000","tool":"#000000","success":"#000000","warning":"#000000","error":"#000000","selection":"#000000","code":"#000000","diff_add":"#000000","diff_del":"#000000","meter_ok":"#000000","meter_warn":"#000000","meter_crit":"#000000"}},"show_thinking":false,"commands":[],"keymap":[]}
            """#
        return try? JSONDecoder().decode(Hello.self, from: Data(line.utf8))
    }

    /// A host answering `usage.summary` with `by_model` (or `by_day_reprice` when grouped
    /// by day), and the model on it.
    static func make(
        imported: Bool = true, ticker: any Ticker = SystemTicker()
    ) throws -> (FakeHost, UsageModel) {
        let host = FakeHost()
        let byModel = try data("by_model").decode(UsageSummary.self)
        let byDay = try data("by_day_reprice").decode(UsageSummary.self)
        host.on(RPC.UsageSummary.self) { q in
            var s = q.group == .day ? byDay : byModel
            s.group = q.group
            s.imported = imported
            return s
        }
        let env = AppEnvironment.testing(hello: hello(), ticker: ticker)
        return (host, UsageModel(client: host, env: env))
    }

    static func queries(_ host: FakeHost) throws -> [UsageQuery] {
        try host.params(of: "usage.summary").map { try $0.decode(UsageQuery.self) }
    }

    @Test("opening asks once for the week by model, and the page shows its totals")
    func opens() async throws {
        let (host, model) = try Self.make()
        model.open(nil, current: nil)
        model.appeared()
        await model.settled()
        #expect(try Self.queries(host) == [UsageQuery(range: .week, group: .model)])
        #expect(model.phase == .loaded && model.version == 1)
        #expect(
            model.rows.map(\.label) == [
                "claude-opus-5-5", "gpt-6.2-sol", "bonsai-2.5-27b", "gpt-x",
            ])
        #expect(
            model.tiles.map { "\($0.label): \($0.value) (\($0.note))" } == [
                "Spend: $2.45 (ChatGPT plan: about $0.548 at API prices)",
                "Tokens: 6.1M (5.9M input · 185K output)", "Cache: 62 % cached (saved $13.95)",
                "Speed: 27 tok/s (1.4 s to first token)",
                "Work: 412 requests (1 h 27 min · 3 retried)",
            ])
        #expect(model.classLines.first?.detail == "1.9M input, 88K output")
        #expect(model.canExport && model.cacheHealth != nil && model.calendar == nil)
        #expect(model.whereRows.count == 4)
        #expect(
            model.classLines.map(\.label) == [
                "Local", "Included in your ChatGPT plan", "12 requests have no price",
            ])
        #expect(model.classLines.last?.detail == "124K tokens")
        #expect(model.chartName == "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25 Nov")
        #expect(model.foot.hasPrefix("Costs are estimates from list prices as of 29 Nov 2026."))
        #expect(model.priceSnippet?.contains(#"provider = "openai""#) == true)
        #expect(model.priceSnippet?.contains(#"model = "gpt-x""#) == true)
        // Coming on screen again asks nothing more.
        model.appeared()
        await model.settled()
        #expect(try Self.queries(host).count == 1)
        #expect(host.params(of: "jobs.start").isEmpty)
    }

    @Test("Add a price… names a model with no priced request before a partly priced one")
    func unpricedRule() async throws {
        let all = try Self.data("by_model").decode(UsageSummary.self)
        // Claude's row becomes partly priced: 4 of its requests have no price.
        var partly = all
        partly.rows[0].totals.unpriced = 4
        var onlyPartly = partly
        onlyPartly.rows.removeAll { $0.key == "openai/gpt-x" }
        for (summary, expected) in [
            (all, "openai/gpt-x"), (partly, "openai/gpt-x"),
            (onlyPartly, "anthropic/claude-opus-5-5"),
        ] {
            let host = FakeHost()
            host.reply(RPC.UsageSummary.self, with: summary)
            let model = UsageModel(client: host, env: .testing(hello: Self.hello()))
            model.open(nil, current: nil)
            model.appeared()
            await model.settled()
            let named = try #require(model.unpricedModel)
            #expect("\(named.provider)/\(named.model)" == expected)
        }
        // A day's rows name no model.
        var byDay = all
        byDay.group = .day
        let host = FakeHost()
        host.reply(RPC.UsageSummary.self, with: byDay)
        let model = UsageModel(client: host, env: .testing(hello: Self.hello()))
        model.open(nil, current: nil)
        model.appeared()
        await model.settled()
        #expect(model.unpricedModel == nil)
    }

    @Test("`/usage day`, `all` and an unknown range open on their ranges")
    func ranges() async throws {
        let (host, model) = try Self.make()
        for arg in ["day", "all", "fortnight", "unknown"] {
            model.open(arg, current: nil)
            await model.settled()
        }
        // `all` also asks the calendar for its 53 weeks of days; `day` asks for hours.
        let q = try Self.queries(host)
        let page = q.filter { $0.unit != .day }
        #expect(page.map(\.range) == [.day, .all, .week, .week])
        #expect(page.map(\.unit) == [.hour, nil, nil, nil])
        let calendar = try #require(q.first { $0.unit == .day })
        #expect(calendar.group == .day && calendar.range == nil && calendar.limit == 1)
        #expect(calendar.to == model.today)
        #expect(UsageWords.dayLabel(calendar.from ?? "")?.hasPrefix("Mon") == true)
        #expect(
            UsageWords.days(from: calendar.from ?? "", to: model.today).map { $0 > 364 } == true)
    }

    @Test(
        "a change of range, filter, grouping or prices asks again, once a turn; the same one does not"
    )
    func changes() async throws {
        let (host, model) = try Self.make()
        model.open(nil, current: nil)
        await model.settled()
        model.setRange(.month)
        model.setRange(.month)
        model.setGroup(.project)
        model.setGroup(.project)
        model.setReprice(true)
        model.setFilter(.provider, "anthropic")
        model.setFilter(.provider, "anthropic")
        await model.settled()
        // Changes in one turn ask once, with all of them.
        let q = try Self.queries(host)
        #expect(q.count == 2)
        let last = try #require(q.last)
        #expect(last.range == .month && last.group == .project && last.reprice)
        #expect(last.provider == "anthropic")
        #expect(model.pickerLabel(.provider) == "anthropic")
        #expect(model.pickerLabel(.project) == "All projects")
        model.refresh()
        await model.settled()
        #expect(try Self.queries(host).count == 3)
        model.setRange(.month)
        await model.settled()
        #expect(try Self.queries(host).count == 3)
    }

    @Test("only the last answer is shown when questions overlap")
    func lastAnswerWins() async throws {
        let host = FakeHost()
        let byModel = try Self.data("by_model").decode(UsageSummary.self)
        host.on(RPC.UsageSummary.self) { q in
            var s = byModel
            if q.range == .day {
                try? await Task.sleep(for: .milliseconds(100))
                s.from = "slow"
            }
            return s
        }
        let model = UsageModel(client: host, env: .testing())
        model.open("day", current: nil)
        // The slow question is under way when the next one is asked.
        while host.params(of: "usage.summary").isEmpty { await Task.yield() }
        model.setRange(.week)
        await model.settled()
        try? await Task.sleep(for: .milliseconds(150))
        #expect(host.params(of: "usage.summary").count == 2)
        #expect(model.summary?.from == "2026-11-23")
        #expect(model.version == 1)
    }

    @Test("a Model, Project or Provider row sets its filter, a Day row narrows the range")
    func rowClicks() async throws {
        let (host, model) = try Self.make()
        model.open(nil, current: nil)
        await model.settled()
        model.choose(model.rows[0])
        await model.settled()
        #expect(try Self.queries(host).last?.model == "anthropic/claude-opus-5-5")
        #expect(model.pickerLabel(.model) == "claude-opus-5-5")
        #expect(model.choices(.model).map(\.label).contains("gpt-6.2-sol"))
        #expect(
            model.choices(.provider).map(\.value) == ["anthropic", "chatgpt", "local", "openai"])

        model.setGroup(.day)
        await model.settled()
        #expect(model.rows.first?.label == "Mon 23 Nov")
        model.choose(model.rows[2])
        await model.settled()
        let narrowed = try #require(try Self.queries(host).last)
        #expect(
            narrowed.range == nil && narrowed.from == "2026-11-25" && narrowed.to == "2026-11-25")
        #expect(model.rangeShown == nil)
        // A bar of an ISO week narrows to its Monday to Sunday; a range clears it.
        model.narrow(to: "2026-W48")
        await model.settled()
        #expect(try Self.queries(host).last?.from == "2026-11-23")
        #expect(try Self.queries(host).last?.to == "2026-11-29")
        model.setRange(.week)
        await model.settled()
        #expect(try Self.queries(host).last?.range == .week)
        #expect(model.rangeShown == .week)
    }

    @Test("a header click sorts, again reverses; the table shows 200 rows, then more")
    func sorting() async throws {
        let (_, model) = try Self.make()
        model.open(nil, current: nil)
        await model.settled()
        model.sort(by: .requests)
        #expect(model.rows.map(\.totals.requests) == [289, 64, 47, 12])
        model.sort(by: .requests)
        #expect(model.rows.map(\.totals.requests) == [12, 47, 64, 289])
        model.sort(by: .name)
        #expect(model.rows.first?.label == "bonsai-2.5-27b")
        model.sort(by: .cost)
        #expect(model.rows.first?.label == "claude-opus-5-5")
        #expect(model.hiddenRows == 0 && model.visibleRows.count == 4)
        // From the mills, as `low_view::format::money` rounds: 2.445 is $2.45.
        #expect(model.cost(model.rows[0]).cell == "$2.45")
    }

    @Test("Current prices shows today's figure with the recorded one beside it")
    func reprice() async throws {
        let (_, model) = try Self.make()
        model.open(nil, current: nil)
        model.setGroup(.day)
        model.setReprice(true)
        await model.settled()
        let first = model.cost(model.rows[0])
        #expect(first.cell == "$0.242 +" && first.recorded == "$0.237 +")
        #expect(model.tiles[0].value == "$2.49")
        // The plan's worth at API prices wins Spend's note, as low_view::usage::tiles says.
        #expect(model.tiles[0].note == "ChatGPT plan: about $0.548 at API prices")
    }

    @Test("stacking asks with series_by; the legend hides a series but never the last")
    func stacking() async throws {
        let (host, model) = try Self.make()
        let stacked = try Self.data("by_model_stacked").decode(UsageSummary.self)
        model.open(nil, current: nil)
        await model.settled()
        host.reply(RPC.UsageSummary.self, with: stacked)
        model.setStack(.model)
        model.metric = .requests
        await model.settled()
        let q = try #require(try Self.queries(host).last)
        let wanted = try Self.data("by_model_stacked_query").decode(UsageQuery.self)
        #expect(q == wanted)
        #expect(model.chartSeries.legend.count == 4)
        let keys = model.chartSeries.legend.map(\.key)
        for key in keys { model.toggleSeries(key) }
        #expect(model.hidden.count == 3 && !model.hidden.contains(keys[3]))
        #expect(model.chartSeries.segments.map(\.key) == [keys[3]])
        model.toggleSeries(keys[0])
        #expect(model.hidden.count == 2)
        // A new stacking shows every series again.
        model.setStack(.kind)
        #expect(model.hidden.isEmpty)
        await model.settled()
        #expect(try Self.queries(host).last?.seriesBy == .kind)
    }

    @Test("a drag narrows to its buckets, a day asks for hours, Esc goes back one at a time")
    func narrowing() async throws {
        let (host, model) = try Self.make()
        model.open(nil, current: nil)
        await model.settled()
        model.narrow(from: "2026-11-27", to: "2026-11-24")
        await model.settled()
        var last = try #require(try Self.queries(host).last)
        #expect(last.from == "2026-11-24" && last.to == "2026-11-27" && last.unit == nil)
        model.narrow(to: "2026-11-25")
        await model.settled()
        last = try #require(try Self.queries(host).last)
        #expect(last.from == "2026-11-25" && last.to == "2026-11-25" && last.unit == .hour)
        // An hour's bar narrows to its day, which is already shown: nothing is asked.
        let count = try Self.queries(host).count
        model.narrow(to: "2026-11-25T09")
        await model.settled()
        #expect(try Self.queries(host).count == count)
        #expect(model.undoNarrow())
        await model.settled()
        #expect(try Self.queries(host).last?.from == "2026-11-24")
        #expect(model.undoNarrow())
        await model.settled()
        #expect(try Self.queries(host).last?.range == .week && model.rangeShown == .week)
        #expect(!model.undoNarrow())
    }

    @Test("the drill-down asks for the session's requests, a page of 100, then earlier ones")
    func drillDown() async throws {
        let (host, model) = try Self.make()
        let first = try Self.data("records").decode(UsagePage.self)
        let earlier = try Self.data("records_earlier").decode(UsagePage.self)
        host.on(RPC.UsageRecords.self) { q in q.before == nil ? first : earlier }
        var opened: [SessionID] = []
        model.onOpenSession = { opened.append($0) }
        model.open("session", current: Self.sid)
        await model.settled()
        #expect(model.session == Self.sid)
        let asked = try host.params(of: "usage.records").map {
            try $0.decode(UsageRecordsQuery.self)
        }
        #expect(asked == [UsageRecordsQuery(session: Self.sid, limit: 100)])
        #expect(model.records.count == 5 && model.hasEarlier)
        #expect(model.sessionRow?.label == "Why does the parser reject 007?")
        model.showEarlier()
        await model.settled()
        #expect(
            try host.params(of: "usage.records").last?.decode(UsageRecordsQuery.self).before
                == "c1795944290000-202611-1180418")
        #expect(model.records.count == 7 && !model.hasEarlier)
        #expect(model.canOpenSession)
        model.openLoggedSession()
        #expect(opened == [Self.sid])
        model.copyResumeCommand()
        #expect(
            (model.env.clipboard as? MemoryClipboard)?.contents
                == "low --resume \(Self.sid.rawValue)")
        // A Session row opens the drill-down too; ‹ Usage closes it.
        model.closeDrillDown()
        #expect(model.session == nil && model.records.isEmpty)
        model.setGroup(.session)
        await model.settled()
        model.choose(UsageRow(key: Self.sid.rawValue, label: "x"))
        #expect(model.session == Self.sid)
    }

    @Test("the first summary of a never-imported history starts the import and its banner")
    func importBanner() async throws {
        let fixture = try Fixture.named("usage")
        let (host, model) = try Self.make(imported: false)
        FixturePlayer.install(fixture, on: host)
        host.on(RPC.UsageSummary.self) { _ in
            var s = try Self.data("by_model").decode(UsageSummary.self)
            s.imported = false
            return s
        }
        host.start { events in events.forEach(model.apply) }
        model.open(nil, current: nil)
        model.appeared()
        await model.settled()
        await host.settle()
        let started = try #require(host.params(of: "jobs.start").first)
        #expect(started["spec"]?["kind"]?.stringValue == "usage_import")
        // The fixture's progress, then done: the banner goes and the page asks again.
        #expect(model.importJob == nil)
        await model.settled()
        #expect(try Self.queries(host).count == 2)
        #expect(host.params(of: "jobs.start").count == 1)

        let job = Job(
            id: JobID(8), spec: .usageImport, title: "Read older sessions' usage",
            state: .running, done: 136, total: 212, started: 0, updated: 0)
        model.apply(.job(job))
        #expect(
            model.importWords == "Reading 212 older sessions · 64 %. Totals grow until it ends.")
        #expect(model.importProgress > 0.64 && model.importProgress < 0.65)
        #expect(!model.isEmpty)
        model.cancelImport()
        #expect(model.importJob == nil)
    }

    @Test("a session that stops running asks again while on screen, at most every 5 s")
    func idleRefresh() async throws {
        let ticker = ManualTicker()
        let (host, model) = try Self.make(ticker: ticker)
        model.open(nil, current: nil)
        model.appeared()
        await model.settled()
        let other: SessionID = "20261129-1000-aaaaaa"
        model.apply(.app(.status(id: other, status: .running)))
        model.apply(.app(.status(id: other, status: .idle)))
        await model.settled()
        #expect(try Self.queries(host).count == 2)
        // Again within 5 s: one question, when the 5 s are up.
        ticker.advance(by: .seconds(1))
        model.apply(.app(.status(id: other, status: .running)))
        model.apply(.app(.status(id: other, status: .finished)))
        model.apply(.app(.status(id: other, status: .running)))
        model.apply(.app(.status(id: other, status: .idle)))
        await model.settled()
        #expect(try Self.queries(host).count == 2)
        ticker.advance(by: .seconds(4))
        for _ in 0..<100 where try Self.queries(host).count < 3 {
            try await Task.sleep(for: .milliseconds(2))
        }
        await model.settled()
        #expect(try Self.queries(host).count == 3)
        // Off screen, nothing is asked.
        model.disappeared()
        ticker.advance(by: .seconds(10))
        model.apply(.app(.status(id: other, status: .running)))
        model.apply(.app(.status(id: other, status: .idle)))
        await model.settled()
        #expect(try Self.queries(host).count == 3)
    }

    @Test("Export… sends the query and says where the rows went, or why not")
    func export() async throws {
        let fixture = try Fixture.named("usage")
        let (host, model) = try Self.make()
        FixturePlayer.install(fixture, on: host)
        host.on(RPC.UsageSummary.self) { _ in try Self.data("by_model").decode(UsageSummary.self) }
        model.open("month", current: nil)
        await model.settled()
        await model.export(to: "/Users/demo/Desktop/usage-november.csv")
        let sent = try #require(
            try host.params(of: "usage.export").first?.decode(UsageExportParams.self))
        #expect(sent.what == .rows && sent.format == .csv && sent.query.range == .month)
        #expect(
            model.notice
                == UsageModel.Notice(text: "Saved 4 rows to usage-november.csv.", isError: false))
        await model.export(to: "/Volumes/gone/usage.json")
        #expect(model.notice?.isError == true)
        #expect(model.notice?.text.hasPrefix("cannot write /Volumes/gone/usage.json") == true)
        #expect(
            try host.params(of: "usage.export").last?.decode(UsageExportParams.self).format == .json
        )
    }

    @Test("Prices… lists the book; Check for latest prices says what changed or why not")
    func prices() async throws {
        let fixture = try Fixture.named("usage")
        let (host, model) = try Self.make()
        FixturePlayer.install(fixture, on: host)
        host.on(RPC.UsageSummary.self) { _ in try Self.data("by_model").decode(UsageSummary.self) }
        model.open(nil, current: nil)
        await model.settled()
        model.openPrices()
        await model.settled()
        #expect(model.pricesOpen && model.prices?.prices.first?.model == "gpt-x")
        #expect(!model.canCheckPrices)
        #expect(model.pricesHead == "Prices as of 29 Nov 2026 (shipped with LOW)")
        await model.checkPrices()
        #expect(model.pricesNote == UsageWords.notConfigured)
        await model.checkPrices()
        await model.settled()
        #expect(model.pricesNote == "3 prices changed, 2 added.")
        #expect(try Self.queries(host).count == 2)
        await model.checkPrices()
        #expect(model.pricesNote == "could not reach the prices page: operation timed out")
    }

    @Test("an empty history shows the empty state; a failure says so")
    func states() async throws {
        let host = FakeHost()
        host.reply(
            RPC.UsageSummary.self,
            with: UsageSummary(
                from: "2026-11-23", to: "2026-11-29", prices: PricesInfo(version: "x")))
        let model = UsageModel(client: host, env: .testing())
        model.open(nil, current: nil)
        await model.settled()
        #expect(model.isEmpty)
        host.fail("usage.summary", .io, "the disk is gone")
        model.refresh()
        await model.settled()
        #expect(model.phase == .failed("the disk is gone"))
    }

    @Test("Open folder, See your limits and Open config.toml open their places")
    func links() async throws {
        let (_, model) = try Self.make()
        model.openFolder()
        model.openLimits()
        model.openConfig()
        let urls = try #require(model.env.urls as? RecordingURLOpener).opened
        #expect(
            urls.map(\.path) == ["/state/low/usage", "/settings/usage", "/cfg/low/config.toml"])
    }
}
