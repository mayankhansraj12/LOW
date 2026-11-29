import Foundation
import LowClient
import LowProtocol
import Observation

/// The Usage screen's model (ui-spec 6.13): the range, filters and grouping it asks
/// `usage.summary` with, what came back, the session drill-down (`usage.records`), the
/// import banner, export and the prices sheet.
///
/// Cheap by rule: it asks when the page opens, on a change of range, filter or grouping,
/// on Refresh, when the import job ends, and when a session stops running while the page
/// is on screen (at most once every 5 seconds). Nothing here runs on a timer or polls; a
/// newer question cancels the one before, so only the last answer is shown.
@MainActor @Observable
public final class UsageModel: AppPart {
    /// What the chart shows (6.13): what was billed, the tokens read and written, the
    /// share of input read from the cache, the requests.
    public enum Metric: String, Sendable, CaseIterable, Hashable {
        case cost
        case tokens
        case cache
        case requests

        public var label: String {
            switch self {
            case .cost: "Cost"
            case .tokens: "Tokens"
            case .cache: "Cache"
            case .requests: "Requests"
            }
        }
    }

    /// What the chart's bars are stacked by: nothing, or the top five groups and "Other".
    public enum Stack: String, Sendable, CaseIterable, Hashable {
        case unstacked
        case model
        case project
        case kind

        public var label: String {
            switch self {
            case .unstacked: "None"
            case .model: "Model"
            case .project: "Project"
            case .kind: "Kind"
            }
        }

        public var seriesBy: SeriesBy? {
            switch self {
            case .unstacked: nil
            case .model: .model
            case .project: .project
            case .kind: .kind
            }
        }
    }

    /// Where a question to the host is.
    public enum Phase: Equatable, Sendable {
        case idle
        case loading
        case loaded
        case failed(String)
    }

    /// The four pickers.
    public enum Filter: String, Sendable, CaseIterable, Hashable {
        case project
        case model
        case provider
        case kind

        /// "All projects".
        public var all: String {
            switch self {
            case .project: "All projects"
            case .model: "All models"
            case .provider: "All providers"
            case .kind: "All kinds"
            }
        }
    }

    /// A picker's choice: the value sent and the words shown.
    public struct Choice: Hashable, Sendable, Identifiable {
        public var value: String
        public var label: String
        public var id: String { value }
    }

    /// The table's columns, for sorting.
    public enum Column: String, Sendable, CaseIterable, Hashable {
        case name
        case requests
        case input
        case cached
        case output
        case hit
        case time
        case perRequest
        case cost
    }

    /// Days narrowed to by a bar or a Day row, in place of the range.
    public struct Span: Equatable, Sendable {
        public var from: String
        public var to: String
    }

    /// A line under the totals: one per class that has usage.
    public struct ClassLine: Equatable, Sendable, Identifiable {
        public enum Kind: Sendable { case local, plan, noPrice }
        public var kind: Kind
        /// "Local", "Included in your ChatGPT plan", "12 requests have no price".
        public var label: String
        /// "1900K read, 88K written".
        public var detail: String?
        public var id: String { label }
    }

    public typealias Tile = UsageTile

    /// What the page says after an export, or why it failed.
    public struct Notice: Equatable, Sendable {
        public var text: String
        public var isError: Bool
    }

    /// The ranges, in the order of the control.
    public static let ranges: [UsageRange] = [.day, .week, .month, .year, .all]
    /// The groupings, in the order of the control.
    public static let groups: [UsageGroup] = [.model, .project, .provider, .day, .session]
    /// The kinds the kind picker offers.
    public static let kinds: [UsageKind] = [.turn, .subAgent, .compaction, .prewarm, .bench]
    /// Rows drawn before "Show more".
    public static let window = 200
    /// Requests a drill-down page holds.
    public static let pageSize = 100
    /// A session that stops running asks again at most this often.
    public static let idleGap: Duration = .seconds(5)

    /// What `/usage` or the palette asked for: `day`, `week`, `month`, `year` or `all`.
    public private(set) var range: UsageRange = .week
    /// Days narrowed to by a bar or a Day row; the range control then shows none on.
    public private(set) var span: Span?
    public private(set) var filters: [Filter: String] = [:]
    public private(set) var group: UsageGroup = .model
    /// "Current prices": each record priced again with today's book.
    public private(set) var reprice = false
    public var metric: Metric = .cost
    /// What the chart is stacked by.
    public private(set) var stack: Stack = .unstacked
    /// The series the legend turned off, by key.
    public private(set) var hidden: Set<String> = []
    /// The ranges and spans a bar, a drag or a day narrowed from, the last on top: Esc
    /// goes back one.
    public private(set) var narrowed: [Span?] = []
    /// The calendar's days ("When you work"), for Year and All.
    public private(set) var calendarDays: [UsagePoint]?
    /// The last summary, once one came.
    public private(set) var summary: UsageSummary?
    /// Grows with each summary; the chart's geometry is kept by it.
    public private(set) var version = 0
    public private(set) var phase: Phase = .idle
    /// The table's rows in the order shown.
    public private(set) var rows: [UsageRow] = []
    public private(set) var shown = UsageModel.window
    public private(set) var sortColumn: Column?
    public private(set) var sortAscending = false

    /// The session whose drill-down is open, if any.
    public private(set) var session: SessionID?
    /// Its requests, newest first, and its row.
    public private(set) var records: [UsageRecord] = []
    public private(set) var sessionRow: UsageRow?
    public private(set) var recordsPhase: Phase = .idle
    @ObservationIgnored private var recordsNext: String?
    public var hasEarlier: Bool { recordsNext != nil }

    /// The `usage_import` job while it runs.
    public private(set) var importJob: Job?
    public private(set) var notice: Notice?

    /// The prices sheet.
    public var pricesOpen = false
    public private(set) var prices: PriceList?
    public private(set) var pricesPhase: Phase = .idle
    /// What "Check for latest prices" found, or why it could not.
    public private(set) var pricesNote: String?
    public private(set) var checkingPrices = false
    /// The values each picker has seen, by value.
    public private(set) var known: [Filter: [String: String]] = [:]
    /// The page is on screen.
    public private(set) var isShown = false

    /// "Open session" in the drill-down: the app opens it (and leaves the page).
    @ObservationIgnored public var onOpenSession: (@MainActor (SessionID) -> Void)?

    @ObservationIgnored let client: any LowClient
    @ObservationIgnored let env: AppEnvironment
    @ObservationIgnored private var asking: Task<Void, Never>?
    @ObservationIgnored private var askingCalendar: Task<Void, Never>?
    @ObservationIgnored private var calendarAsked: UsageQuery?
    @ObservationIgnored private var calendarGeneration = 0
    @ObservationIgnored private var askingRecords: Task<Void, Never>?
    @ObservationIgnored private var other: Task<Void, Never>?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var recordsGeneration = 0
    @ObservationIgnored private var importAsked = false
    /// Import jobs whose end was heard, maybe before `jobs.start` answered.
    @ObservationIgnored private var importsEnded: Set<JobID> = []
    @ObservationIgnored private var running: Set<SessionID> = []
    @ObservationIgnored private var lastIdleAsk: Duration?
    @ObservationIgnored private var idleAsk: Task<Void, Never>?

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    /// Without the app's environment: copies and links go to fakes.
    public convenience init(client: any LowClient) {
        self.init(client: client, env: .testing(now: Date()))
    }

    // MARK: Opening

    /// Open on `arg`, as `session.send` handed it back (`week` when empty or unknown);
    /// `session` opens the drill-down of `current`.
    public func open(_ arg: String?, current: SessionID?) {
        notice = nil
        if arg == "session", let current {
            openSession(current)
            if summary == nil { ask() }
            return
        }
        closeDrillDown()
        span = nil
        range =
            arg.flatMap(UsageRange.init(rawValue:)).flatMap { $0 == .unknown ? nil : $0 } ?? .week
        ask()
    }

    /// The page came on screen: ask if nothing was asked yet.
    public func appeared() {
        isShown = true
        if summary == nil, phase != .loading { ask() }
    }

    public func disappeared() {
        isShown = false
        idleAsk?.cancel()
        idleAsk = nil
    }

    // MARK: The question

    /// What `usage.summary` is asked.
    public var query: UsageQuery {
        var q = UsageQuery(range: span == nil ? range : nil, group: group, reprice: reprice)
        q.from = span?.from
        q.to = span?.to
        q.project = filters[.project]
        q.provider = filters[.provider]
        q.model = filters[.model]
        q.kind = filters[.kind].flatMap(UsageKind.init(rawValue:))
        q.seriesBy = stack.seriesBy
        if hourly { q.unit = .hour }
        return q
    }

    /// Today, or one day narrowed to: the chart's bars are hours.
    public var hourly: Bool {
        if let span { return span.from == span.to }
        return range == .day
    }

    /// The calendar is shown: Year or All, not narrowed.
    public var calendarShown: Bool { span == nil && (range == .year || range == .all) }

    /// What the calendar asks: the 53 weeks to today by day, with the page's filters.
    public var calendarQuery: UsageQuery {
        var q = UsageQuery(range: nil, group: .day, reprice: reprice)
        let end = UsageWords.ordinal(today) ?? 0
        q.from = UsageWords.dayKey(UsageCalendar.firstDay(today: end))
        q.to = today
        q.project = filters[.project]
        q.provider = filters[.provider]
        q.model = filters[.model]
        q.kind = filters[.kind].flatMap(UsageKind.init(rawValue:))
        q.unit = .day
        q.limit = 1
        return q
    }

    /// Ask again, now; the answer before it, if one is still coming, is dropped.
    public func ask() {
        generation += 1
        let g = generation
        let q = query
        asking?.cancel()
        phase = .loading
        asking = Task { [weak self, client] in
            // A change after this one in the same turn asks instead.
            guard !Task.isCancelled else { return }
            do {
                let s = try await client.usageSummary(q)
                guard let self, g == self.generation else { return }
                self.took(s)
            } catch {
                guard let self, g == self.generation, !Task.isCancelled else { return }
                self.phase = .failed(Self.words(error))
            }
        }
        if calendarShown { askCalendar(force: false) } else { calendarDays = nil }
    }

    /// The calendar's question, unless the same one was answered.
    private func askCalendar(force: Bool) {
        let q = calendarQuery
        guard force || q != calendarAsked || calendarDays == nil else { return }
        calendarAsked = q
        calendarGeneration += 1
        let g = calendarGeneration
        askingCalendar?.cancel()
        askingCalendar = Task { [weak self, client] in
            guard !Task.isCancelled else { return }
            let s = try? await client.usageSummary(q)
            guard let self, g == self.calendarGeneration, let s else { return }
            self.calendarDays = s.series
        }
    }

    /// Refresh.
    public func refresh() {
        ask()
        if calendarShown { askCalendar(force: true) }
        if session != nil { reloadRecords() }
    }

    /// Wait for the questions under way (tests, the self-test).
    public func settled() async {
        var seen: [Task<Void, Never>] = []
        while true {
            let now = [asking, askingRecords, other, askingCalendar].compactMap { $0 }
            if now == seen { return }
            for t in now { await t.value }
            seen = now
        }
    }

    private func took(_ s: UsageSummary) {
        summary = s
        version += 1
        phase = .loaded
        shown = Self.window
        learn(s)
        sortRows()
        if !s.imported, !importAsked, importJob == nil { startImport() }
    }

    /// The values the pickers can offer, from every summary seen.
    private func learn(_ s: UsageSummary) {
        for row in s.rows {
            switch s.group {
            case .model:
                known[.model, default: [:]][row.key] = row.label
                if let p = row.provider { known[.provider, default: [:]][p] = p }
            case .project:
                known[.project, default: [:]][row.project ?? row.key] = row.label
            case .provider:
                known[.provider, default: [:]][row.key] = row.label
            default:
                if let p = row.provider { known[.provider, default: [:]][p] = p }
            }
        }
    }

    // MARK: Range, filters, grouping

    public func setRange(_ r: UsageRange) {
        guard r != range || span != nil else { return }
        range = r
        span = nil
        narrowed = []
        ask()
    }

    /// The range control's value: `nil` while narrowed to days.
    public var rangeShown: UsageRange? { span == nil ? range : nil }

    public func setGroup(_ g: UsageGroup) {
        guard g != group else { return }
        group = g
        sortColumn = nil
        ask()
    }

    /// The chart's stacking: asks again; the legend shows every series.
    public func setStack(_ s: Stack) {
        guard s != stack else { return }
        stack = s
        hidden = []
        ask()
    }

    /// A tile or the metric control.
    public func setMetric(_ m: Metric) {
        guard m != metric else { return }
        metric = m
    }

    /// A legend entry: hide or show its series. The last one shown stays.
    public func toggleSeries(_ key: String) {
        if hidden.contains(key) {
            hidden.remove(key)
        } else {
            let all = summary?.seriesGroups.map(\.key) ?? []
            let count = all.isEmpty ? UsageSeries.tokenParts.count : all.count
            guard hidden.count + 1 < count else { return }
            hidden.insert(key)
        }
    }

    public func setReprice(_ on: Bool) {
        guard on != reprice else { return }
        reprice = on
        ask()
    }

    public func setFilter(_ f: Filter, _ value: String?) {
        guard filters[f] != value else { return }
        filters[f] = value
        ask()
    }

    /// The choices of a picker, by label.
    public func choices(_ f: Filter) -> [Choice] {
        if f == .kind {
            return Self.kinds.map { Choice(value: $0.rawValue, label: UsageWords.kind($0)) }
        }
        var all = known[f] ?? [:]
        if let current = filters[f], all[current] == nil { all[current] = Self.label(f, current) }
        return all.map { Choice(value: $0.key, label: $0.value) }
            .sorted { $0.label.localizedStandardCompare($1.label) == .orderedAscending }
    }

    /// A picker's label: "All models", or the one chosen.
    public func pickerLabel(_ f: Filter) -> String {
        guard let value = filters[f] else { return f.all }
        if f == .kind { return UsageKind(rawValue: value).map { UsageWords.kind($0) } ?? value }
        return known[f]?[value] ?? Self.label(f, value)
    }

    private static func label(_ f: Filter, _ value: String) -> String {
        switch f {
        case .project: (value as NSString).lastPathComponent
        case .model: value.split(separator: "/", maxSplits: 1).last.map(String.init) ?? value
        default: value
        }
    }

    /// A row was clicked: a Model, Project or Provider row sets that filter, a Day row the
    /// range, a Session row opens the drill-down.
    public func choose(_ row: UsageRow) {
        switch summary?.group ?? group {
        case .model: setFilter(.model, row.key)
        case .project: setFilter(.project, row.project ?? row.key)
        case .provider: setFilter(.provider, row.key)
        case .kind: setFilter(.kind, row.key)
        case .day, .week, .month: narrow(to: row.key)
        case .session: openSession(SessionID(row.key))
        case .unknown: break
        }
    }

    /// A bar or a Day row: the range becomes its days.
    public func narrow(to key: String) {
        guard let b = UsageWords.bucket(key) else { return }
        narrow(Span(from: b.from, to: b.to))
    }

    /// A drag over the chart: the range becomes the days from the first bucket to the
    /// last.
    public func narrow(from first: String, to last: String) {
        guard let a = UsageWords.bucket(first), let b = UsageWords.bucket(last) else { return }
        let s = a.from <= b.from ? Span(from: a.from, to: b.to) : Span(from: b.from, to: a.to)
        narrow(s)
    }

    private func narrow(_ s: Span) {
        guard s != span else { return }
        narrowed.append(span)
        span = s
        ask()
    }

    /// Esc after narrowing: back to the range or span before it. False when there is
    /// nothing to undo.
    @discardableResult public func undoNarrow() -> Bool {
        guard let before = narrowed.popLast() else { return false }
        span = before
        ask()
        return true
    }

    // MARK: The table

    public func sort(by c: Column) {
        if sortColumn == c {
            sortAscending.toggle()
        } else {
            sortColumn = c
            sortAscending = c == .name
        }
        sortRows()
    }

    /// "Show more".
    public func showMore() { shown += Self.window }

    /// The rows drawn now.
    public var visibleRows: ArraySlice<UsageRow> { rows.prefix(shown) }
    public var hiddenRows: Int { max(0, rows.count - shown) + (summary?.moreRows ?? 0) }

    private func sortRows() {
        let base = summary?.rows ?? []
        guard let c = sortColumn else {
            rows = base
            return
        }
        let up = sortAscending
        func key(_ r: UsageRow) -> Double {
            switch c {
            case .name: 0
            case .requests: Double(r.totals.requests)
            case .input: Double(UsageWords.read(r.totals.usage))
            case .output: Double(r.totals.usage.output)
            case .hit: Double(UsageWords.cachedPercent(r.totals.usage) ?? -1)
            case .time: Double(r.totals.wallMs)
            case .cached: Double(r.totals.usage.cacheRead)
            case .perRequest:
                r.totals.requests > 0
                    ? ((r.totals.costUsd ?? r.totals.apiEquivUsd ?? 0) / Double(r.totals.requests))
                    : 0
            case .cost:
                (reprice ? r.totals.costNowUsd : r.totals.costUsd) ?? r.totals.apiEquivUsd ?? 0
            }
        }
        rows = base.sorted { a, b in
            if c == .name {
                let o = a.label.localizedStandardCompare(b.label)
                return up ? o == .orderedAscending : o == .orderedDescending
            }
            return up ? key(a) < key(b) : key(a) > key(b)
        }
    }

    /// The Cost cell of a row: with "Current prices", today's figure and the recorded one.
    public func cost(_ row: UsageRow) -> (cell: String, long: String, recorded: String?) {
        let recorded = UsageWords.costCell(row.totals, billing: row.billing)
        guard reprice, summary?.total.costNowUsd != nil || summary?.total.unpricedNow != nil
        else { return (recorded.cell, recorded.long, nil) }
        let now = UsageWords.costCell(row.totals, billing: row.billing, now: true)
        return (now.cell, now.long, now.cell == recorded.cell ? nil : recorded.cell)
    }

    // MARK: Totals

    /// Nothing was ever recorded in this range, with no filter on.
    public var isEmpty: Bool {
        guard let summary else { return false }
        return summary.total.requests == 0 && filters.isEmpty && span == nil && importJob == nil
            && session == nil
    }

    /// The five tiles (6.13): Spend, Tokens, Cache, Speed and Work.
    public var tiles: [Tile] {
        UsageTile.tiles(summary, reprice: reprice, planNote: planAtAPI)
    }

    /// "ChatGPT plan: about $0.548 at API prices", under Cost.
    public var planAtAPI: String? {
        let t = summary?.total
        let usd = reprice ? (t?.apiEquivNowUsd ?? t?.apiEquivUsd) : t?.apiEquivUsd
        return usd.map(UsageWords.planAtAPI)
    }

    /// One line per class that has usage: Local, the plan, and no price.
    public var classLines: [ClassLine] {
        guard let summary else { return [] }
        var out: [ClassLine] = []
        func totals(_ b: Billing) -> UsageTotals? {
            summary.billing.first { $0.billing == b && $0.totals.requests > 0 }?.totals
        }
        if let local = totals(.local) {
            out.append(
                ClassLine(
                    kind: .local, label: UsageWords.local, detail: UsageWords.classDetail(local)))
        }
        if let plan = totals(.plan) {
            out.append(
                ClassLine(kind: .plan, label: UsageWords.plan, detail: UsageWords.classDetail(plan))
            )
        }
        let unpriced = (reprice ? summary.total.unpricedNow : nil) ?? summary.total.unpriced ?? 0
        if unpriced > 0 {
            let none =
                summary.group == .model
                ? summary.rows.filter { $0.totals.costUsd == nil && ($0.totals.unpriced ?? 0) > 0 }
                : []
            let tokens = none.reduce(0) {
                $0 + UsageWords.read($1.totals.usage) + $1.totals.usage.output
            }
            out.append(
                ClassLine(
                    kind: .noPrice, label: UsageWords.haveNoPrice(unpriced),
                    detail: tokens > 0 ? "\(UsageWords.tokens(tokens)) tokens" : nil))
        }
        return out
    }

    /// The model "Add a price…" names (6.13): its provider and id. The first none of whose
    /// requests has a price, else the first with an unpriced request.
    public var unpricedModel: (provider: String, model: String)? {
        guard let summary else { return nil }
        let rows = summary.group == .model ? summary.rows : []
        let unpriced = rows.filter { ($0.totals.unpriced ?? 0) > 0 }
        guard let row = unpriced.first(where: { $0.totals.costUsd == nil }) ?? unpriced.first
        else { return nil }
        let parts = row.key.split(separator: "/", maxSplits: 1).map(String.init)
        if parts.count == 2 { return (row.provider ?? parts[0], parts[1]) }
        return (row.provider ?? "", row.label)
    }

    /// The `[[prices]]` lines "Add a price…" shows.
    public var priceSnippet: String? {
        guard let m = unpricedModel else { return nil }
        return UsageWords.priceSnippet(provider: m.provider, model: m.model, today: today)
    }

    /// The page's foot.
    public var foot: String { UsageWords.estimateFoot(asOf: summary?.prices.asOf) }

    /// The chart's buckets.
    public var series: [UsagePoint] { summary?.series ?? [] }

    /// The groups the chart is stacked by, when it is.
    public var seriesGroups: [SeriesGroup] {
        stack == .unstacked ? [] : summary?.seriesGroups ?? []
    }

    /// What the chart plots now, without its size.
    public var chartSeries: UsageSeries {
        UsageSeries.make(
            series, groups: seriesGroups, metric: metric, hidden: hidden, now: reprice)
    }

    /// The highest bucket of the chart by its metric (with Cache, its cached input), `nil`
    /// when every bucket is 0.
    public var highest: (key: String, value: Double)? {
        let values = series.map { UsageSeries.value($0.totals, metric, now: reprice) }
        guard let top = values.max(), top > 0, let i = values.firstIndex(of: top) else {
            return nil
        }
        return (series[i].key, top)
    }

    /// The chart's accessible name: "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25
    /// Nov".
    public var chartName: String {
        UsageWords.chartName(
            metric: metric, unit: summary?.seriesUnit ?? .day, from: summary?.from ?? today,
            to: summary?.to ?? today, highest: highest)
    }

    /// "Where it went": the table's groups by the chart's metric, largest first.
    public var whereRows: [UsageWhereRow] {
        UsageWhereRow.rows(
            summary?.rows ?? [], metric: metric, reprice: reprice, legend: chartSeries.legend)
    }

    /// The Cache health card, when any input was read.
    public var cacheHealth: UsageCacheHealth? {
        summary.flatMap { UsageCacheHealth($0) }
    }

    /// "When you work", for Year and All once its days came.
    public var calendar: UsageCalendar? {
        guard calendarShown, let days = calendarDays else { return nil }
        return UsageCalendar(days, metric: metric, today: today, now: reprice)
    }

    /// The speeds by who pays, for the Speed tile's popover: "Metered · 38.8 tok/s · 1.4 s
    /// to the first token".
    public var speedLines: [String] {
        guard let summary else { return [] }
        return summary.billing.compactMap { b in
            guard b.totals.requests > 0, b.totals.outTps != nil || b.totals.ttftMs != nil
            else { return nil }
            let who: String =
                switch b.billing {
                case .metered: "Metered"
                case .plan: UsageWords.planShort
                case .local: UsageWords.local
                case .unknown: "Other"
                }
            return ([who] + UsageWords.speedParts(b.totals)).joined(separator: " · ")
        }
    }

    /// Today, as the history keeps days.
    public var today: String {
        let d = Calendar.current.dateComponents([.year, .month, .day], from: env.clock.now())
        return UsageWords.dayKey(UsageWords.ordinal(d.year ?? 1970, d.month ?? 1, d.day ?? 1))
    }

    // MARK: The drill-down

    public func openSession(_ id: SessionID) {
        session = id
        records = []
        sessionRow = nil
        recordsNext = nil
        askRecords(before: nil)
    }

    /// "‹ Usage".
    public func closeDrillDown() {
        guard session != nil else { return }
        session = nil
        records = []
        sessionRow = nil
        recordsNext = nil
        recordsGeneration += 1
        askingRecords?.cancel()
        recordsPhase = .idle
        if summary == nil { ask() }
    }

    /// "Show earlier".
    public func showEarlier() {
        guard let next = recordsNext else { return }
        askRecords(before: next)
    }

    private func reloadRecords() {
        records = []
        recordsNext = nil
        askRecords(before: nil)
    }

    private func askRecords(before: String?) {
        guard let session else { return }
        recordsGeneration += 1
        let g = recordsGeneration
        let q = UsageRecordsQuery(session: session, before: before, limit: Self.pageSize)
        askingRecords?.cancel()
        recordsPhase = .loading
        askingRecords = Task { [weak self, client] in
            guard !Task.isCancelled else { return }
            do {
                let page = try await client.usageRecords(q)
                guard let self, g == self.recordsGeneration else { return }
                self.records += page.records
                self.recordsNext = page.more ? page.next : nil
                if let row = page.session { self.sessionRow = row }
                self.recordsPhase = .loaded
            } catch {
                guard let self, g == self.recordsGeneration, !Task.isCancelled else { return }
                self.recordsPhase = .failed(Self.words(error))
            }
        }
    }

    /// "Open session": possible while its log is on this computer.
    public var canOpenSession: Bool {
        session != nil && onOpenSession != nil && (sessionRow?.hasLog ?? true)
    }

    public func openLoggedSession() {
        guard let session, canOpenSession else { return }
        onOpenSession?(session)
    }

    public func copyResumeCommand() {
        guard let session else { return }
        env.clipboard.copy(ModelFacts.resumeCommand(session))
    }

    // MARK: Import

    private func startImport() {
        importAsked = true
        other = Task { [weak self, client] in
            do {
                let job = try await client.importUsage()
                guard let self else { return }
                if !job.state.isFinished, !self.importsEnded.contains(job.id),
                    self.importJob == nil || self.importJob?.id == job.id
                {
                    self.importJob = job
                }
            } catch {
                // An older host without the job: the page shows what it has.
            }
        }
    }

    /// Cancel on the import banner.
    public func cancelImport() {
        guard let job = importJob else { return }
        importJob = nil
        Task { [client] in try? await client.cancelJob(job.id) }
    }

    /// The banner's words while the import runs.
    public var importWords: String? {
        importJob.map { UsageWords.importing(done: $0.done, total: $0.total) }
    }

    public var importProgress: Double {
        guard let j = importJob, j.total > 0 else { return 0 }
        return min(1, Double(j.done) / Double(j.total))
    }

    // MARK: Events

    public func apply(_ event: HostEvent) {
        switch event {
        case .job(let job) where job.spec == .usageImport:
            if job.state.isFinished {
                importsEnded.insert(job.id)
                let was = importJob != nil || importAsked
                importJob = nil
                if was, job.state == .done { ask() }
            } else if !importsEnded.contains(job.id) {
                importJob = job
            }
        case .app(.status(let id, let status, _)):
            if status == .running || status == .starting {
                running.insert(id)
            } else if running.remove(id) != nil, isShown {
                askAfterIdle()
            }
        case .reconnected:
            if isShown { ask() }
        default:
            break
        }
    }

    /// A session stopped running while the page is on screen: ask now, or once the 5
    /// seconds since the last such question are up.
    private func askAfterIdle() {
        let now = env.ticker.now()
        if let last = lastIdleAsk, now - last < Self.idleGap {
            guard idleAsk == nil else { return }
            let at = last + Self.idleGap
            idleAsk = Task { [weak self, ticker = env.ticker] in
                await ticker.sleep(until: at)
                guard let self, !Task.isCancelled else { return }
                self.idleAsk = nil
                self.lastIdleAsk = at
                if self.isShown { self.ask() }
            }
            return
        }
        lastIdleAsk = now
        ask()
    }

    // MARK: Export

    /// "Export…" after the save dialog: the table's rows (or, in the drill-down, the
    /// session's requests) to `path`, CSV or JSON by its extension.
    public func export(to path: String) async {
        let format: ExportFormat = path.lowercased().hasSuffix(".json") ? .json : .csv
        var q = query
        var what = ExportWhat.rows
        if let session {
            q.session = session
            what = .records
        }
        do {
            let done = try await client.exportUsage(q, what: what, format: format, to: path)
            let name = (done.path as NSString).lastPathComponent
            let things = what == .rows ? "row" : "request"
            notice = Notice(
                text:
                    "Saved \(UsageWords.count(done.rows)) \(things)\(done.rows == 1 ? "" : "s") to \(name).",
                isError: false)
        } catch {
            notice = Notice(text: Self.words(error), isError: true)
        }
    }

    /// "Export…" is offered: a summary came and has rows, or the drill-down is open.
    public var canExport: Bool {
        session != nil || (summary != nil && !isEmpty)
    }

    /// The name the save dialog suggests.
    public var exportName: String {
        if let session { return "usage-\(session.rawValue).csv" }
        if let span { return "usage-\(span.from)-to-\(span.to).csv" }
        return
            "usage-\(UsageWords.range(range).lowercased().replacingOccurrences(of: " ", with: "-")).csv"
    }

    public func dismissNotice() { notice = nil }

    // MARK: Prices

    /// "Prices…".
    public func openPrices() {
        pricesOpen = true
        pricesNote = nil
        loadPrices()
    }

    private func loadPrices() {
        pricesPhase = .loading
        other = Task { [weak self, client] in
            do {
                let list = try await client.usagePrices()
                self?.prices = list
                self?.pricesPhase = .loaded
            } catch {
                self?.pricesPhase = .failed(Self.words(error))
            }
        }
    }

    /// "Check for latest prices" can run: this build has a prices address.
    public var canCheckPrices: Bool { prices?.canUpdate ?? false }

    /// "Check for latest prices": one question to LOW's own price table.
    public func checkPrices() async {
        guard !checkingPrices else { return }
        checkingPrices = true
        defer { checkingPrices = false }
        do {
            let u = try await client.updatePrices()
            pricesNote = UsageWords.updated(u)
            loadPrices()
            ask()
        } catch let e as LowError where e.kind == .notConfigured {
            pricesNote = UsageWords.notConfigured
        } catch {
            pricesNote = Self.words(error)
        }
    }

    /// The sheet's head: "Prices as of 29 Nov 2026 (shipped with LOW)".
    public var pricesHead: String {
        let asOf = prices?.asOf ?? summary?.prices.asOf
        let updated = prices?.updated ?? summary?.prices.updated
        return UsageWords.pricesAsOf(asOf: asOf, updated: updated, today: today)
    }

    // MARK: Links

    /// "See your limits": ChatGPT's usage page.
    public func openLimits() { env.urls.open(SignIn.usageURL) }

    /// "Open folder": where the history is kept.
    public func openFolder() {
        guard let state = env.info.hello?.paths.state else { return }
        env.urls.open(
            URL(fileURLWithPath: state, isDirectory: true).appendingPathComponent("usage"))
    }

    /// "Open config.toml" in "Add a price…".
    public func openConfig() {
        guard let config = env.info.hello?.paths.config else { return }
        env.urls.open(
            URL(fileURLWithPath: (config as NSString).appendingPathComponent("config.toml")))
    }

    /// "Copy" in "Add a price…".
    public func copySnippet() {
        if let s = priceSnippet { env.clipboard.copy(s) }
    }

    static func words(_ error: any Error) -> String {
        if let e = error as? LowError, case .rpc(let rpc) = e { return rpc.message }
        return "\(error)"
    }
}
