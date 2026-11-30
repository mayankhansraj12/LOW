import Foundation
import LowProtocol

/// How a session's cost reads (`low_view::usage::CostWords`).
public struct CostWords: Equatable, Sendable {
    /// The status line's right side; `nil`: the speeds, as for a local model.
    public var status: String?
    /// The inspector's "This session › Cost"; `nil`: no cost row.
    public var inspector: String?

    public init(status: String?, inspector: String?) {
        self.status = status
        self.inspector = inspector
    }
}

/// The words of cost and usage (ui-spec 7.9 and 6.13), as `low_view::usage` words them,
/// checked against `tests/fixtures/ui/usage-format.json`. Dates are the history's local
/// `YYYY-MM-DD` days, worked out without a calendar or a time zone.
public enum UsageWords {
    /// The plan's long form.
    public static let plan = "Included in your ChatGPT plan"
    /// The plan in a status line or a table cell.
    public static let planShort = "ChatGPT plan"
    /// A model on this computer or a local server.
    public static let local = "Local"
    /// A metered request without a price, in a cell or the status line.
    public static let noPrice = "no price"
    /// The strip under the tiles that holds what the total leaves out (D2-06).
    public static let notInTheTotal = "Not in the total"

    /// The chart's title, which names its metric (D2-06): "Cost by day", "Tokens by week".
    public static func chartTitle(_ metric: UsageModel.Metric, unit: SeriesUnit) -> String {
        let by =
            switch unit {
            case .hour: "hour"
            case .week: "week"
            case .month: "month"
            default: "day"
            }
        return "\(metric.label) by \(by)"
    }
    /// The inspector's words when the model has no price.
    public static let noPriceModel = "No price for this model"
    /// "Check for latest prices" while this build has no prices address.
    public static let notConfigured = "Price updates are not set up in this build."

    public static let title = "Usage"
    public static let empty = "No usage yet"
    public static let emptyMessage = "The tokens and cost of every request appear here."
    public static let failed = "Could not read the usage history."
    public static let tryAgain = "Try again"
    public static let loading = "Loading"
    public static let estimate = "estimate"
    public static let approximate = "Approximate"
    public static let approximateTip =
        "From sessions saved before LOW kept each request. Totals per turn; the day is the session's."
    public static let notReported = "not reported"
    public static let addPrice = "Add a price…"
    public static let seeLimits = "See your limits"
    public static let currentPrices = "Current prices"
    public static let refresh = "Refresh"
    public static let export = "Export…"
    public static let prices = "Prices…"
    public static let openFolder = "Open folder"
    public static let back = "‹ Usage"
    public static let openSession = "Open session"
    public static let logGone = "This session's log is no longer on this computer."
    public static let copyResume = "Copy resume command"
    public static let showEarlier = "Show earlier"
    public static let checkPrices = "Check for latest prices"
    public static let copy = "Copy"
    public static let openConfig = "Open config.toml"
    public static let cancel = "Cancel"
    public static let close = "Close"
    public static let whatIsThis = "What is this?"
    /// Beside an `unknown` miss in Cache health.
    public static let unknownMiss = "nothing LOW did explains it"
    /// "What is this?" in Cache health: docs/caching.md in short
    /// (`low_view::usage::CACHE_HELP`).
    public static let cacheExplainer = [
        "Providers keep the start of a conversation for a few minutes, and charge a fraction "
            + "of the price to use it again. LOW keeps that start the same from one request to "
            + "the next, so most of each request's input is cached.",
        "A miss is a request that got less than 80 % of what the one before it sent from the "
            + "cache. LOW names why: the cache expired, the effort, model, tools or system "
            + "prompt changed, a new context began, or a rewind cut the conversation.",
        "An unknown cause is the alarm: nothing LOW did explains it. low doctor lists the last "
            + "ten. Local models keep their own cache and report none of it, so their input "
            + "counts as uncached.",
    ]
    /// The head of the Speed tile's popover.
    public static let speedTitle = "Speed by who pays"
    /// The popover without a measured speed.
    public static let noSpeeds = "No speeds were measured in this range."
    /// The Speed tile's value without a measured speed.
    public static let notMeasured = "Not measured"

    /// The waterfall's title for a page of `n` requests: "Requests", or "The latest 78 of
    /// 140 requests".
    public static func waterfallTitle(_ n: Int) -> String {
        n > UsageWaterfall.maxBars
            ? "The latest \(UsageWaterfall.maxBars) of \(requests(n))" : "Requests"
    }

    // MARK: Money

    /// Money (7.9): `$0.042` below one dollar, `$1.37` from one.
    public static func money(_ usd: Double) -> String { StatusFormat.money(usd) }

    /// "1 request has no price", "12 requests have no price".
    public static func haveNoPrice(_ n: Int) -> String {
        n == 1 ? "1 request has no price" : "\(StatusFormat.count(n)) requests have no price"
    }

    /// "Included in your ChatGPT plan · about $0.548 at API prices".
    public static func planLong(apiEquiv: Double?) -> String {
        apiEquiv.map { "\(plan) · about \(money($0)) at API prices" } ?? plan
    }

    /// "Plan · ~$0.548", or "ChatGPT plan" without an API price.
    public static func planCell(apiEquiv: Double?) -> String {
        apiEquiv.map { "Plan · ~\(money($0))" } ?? planShort
    }

    /// A session's cost by who pays (`low_view::usage::session_cost`): `billing` is `nil`
    /// from an older host, which words it as before.
    public static func sessionCost(_ stats: SessionStats, billing: Billing?, price: Rate?)
        -> CostWords
    {
        let cost = stats.costUsd
        let unpriced = stats.unpriced ?? 0
        switch billing {
        case nil, .unknown:
            return CostWords(status: cost > 0 ? money(cost) : nil, inspector: money(cost))
        case .local:
            return CostWords(status: nil, inspector: local)
        case .plan:
            return CostWords(status: planShort, inspector: plan)
        case .metered:
            if cost > 0 {
                guard unpriced > 0 else {
                    return CostWords(status: money(cost), inspector: money(cost))
                }
                return CostWords(
                    status: money(cost) + " +",
                    inspector: money(cost) + " · " + haveNoPrice(unpriced))
            }
            if unpriced > 0 || price == nil {
                return CostWords(status: noPrice, inspector: noPriceModel)
            }
            return CostWords(status: nil, inspector: money(cost))
        }
    }

    /// The Cost cell of a table row (`cell`) and its long form (`long`, a tooltip and the
    /// drill-down). `billing` is `nil` for a row that mixes classes (a day, a project).
    public static func costCell(
        billing: Billing?, cost: Double?, unpriced: Int?, apiEquiv: Double?, requests: Int = 1
    ) -> (cell: String, long: String) {
        let unpriced = unpriced ?? 0
        func metered() -> (cell: String, long: String)? {
            if let cost {
                guard unpriced > 0 else { return (money(cost), money(cost)) }
                return (money(cost) + " +", money(cost) + " · " + haveNoPrice(unpriced))
            }
            return unpriced > 0 ? (noPrice, noPriceModel) : nil
        }
        switch billing {
        case .local: return (local, local)
        case .plan: return (planCell(apiEquiv: apiEquiv), planLong(apiEquiv: apiEquiv))
        case .metered: return metered() ?? (money(0), money(0))
        case nil, .unknown:
            if let m = metered() { return m }
            if apiEquiv != nil {
                return (planCell(apiEquiv: apiEquiv), planLong(apiEquiv: apiEquiv))
            }
            return requests > 0 ? (local, local) : (money(0), money(0))
        }
    }

    /// A row's or a total's Cost cell.
    public static func costCell(_ totals: UsageTotals, billing: Billing?, now: Bool = false)
        -> (cell: String, long: String)
    {
        let t = totals
        // At today's prices when the summary has them, else as recorded.
        if now, t.costNowUsd != nil || t.unpricedNow != nil || t.apiEquivNowUsd != nil {
            return costCell(
                billing: billing, cost: t.costNowUsd, unpriced: t.unpricedNow,
                apiEquiv: t.apiEquivNowUsd, requests: t.requests)
        }
        return costCell(
            billing: billing, cost: t.costUsd, unpriced: t.unpriced, apiEquiv: t.apiEquivUsd,
            requests: t.requests)
    }

    /// A price per million tokens: `$4`, `$0.20`, `$0.125`.
    public static func perMillion(_ usd: Double) -> String {
        let mills = StatusFormat.round(usd * 1000)
        if mills % 1000 == 0 { return "$\(mills / 1000)" }
        if mills % 10 == 0 {
            let cents = mills / 10
            return "$\(cents / 100)." + pad(cents % 100, 2)
        }
        return "$\(mills / 1000)." + pad(mills % 1000, 3)
    }

    /// The inspector's Price row: "$4 in / $20 out per million tokens · as of 29 Nov 2026".
    public static func price(_ rate: Rate) -> String {
        var text =
            "\(perMillion(rate.input)) in / \(perMillion(rate.output)) out per million tokens"
        if let asOf = rate.asOf, let date = date(asOf) { text += " · as of \(date)" }
        return text
    }

    // MARK: Tokens and time

    public static func tokens(_ n: Int) -> String { StatusFormat.tokens(n) }

    /// Tokens for a tile or a chart: as `tokens` below a million, then millions with one
    /// decimal (`5.9M`), without one from 100 million (`128M`).
    public static func compact(_ n: Int) -> String {
        let n = max(0, n)
        guard n >= 1_000_000 else { return tokens(n) }
        let tenths = (n + 50_000) / 100_000
        if tenths < 1000 { return StatusFormat.tenths(tenths, keepZero: false) + "M" }
        return "\((n + 500_000) / 1_000_000)M"
    }

    /// "1 request", "412 requests".
    public static func requests(_ n: Int) -> String {
        n == 1 ? "1 request" : "\(count(n)) requests"
    }

    /// The share of the input read from the cache, whole percent rounded down (as a turn's
    /// `cached_pct`); `nil` with no input.
    public static func cachedPercent(_ u: Usage) -> Int? {
        let total = read(u)
        guard total > 0 else { return nil }
        return min(100, u.cacheRead * 100 / total)
    }

    /// What was expected from the cache and read fresh: `cache_expect` less `cache_read`.
    public static func missed(_ t: UsageTotals) -> Int {
        max(0, (t.cacheExpect ?? 0) - t.usage.cacheRead)
    }

    /// Why a request missed the cache, in the Cache health card: "expired", "effort
    /// changed" (`low_view::usage::miss_reason`).
    public static func missReason(_ m: CacheMiss) -> String {
        switch m {
        case .expired: "expired"
        case .effort: "effort changed"
        case .model: "model changed"
        case .tools: "tools changed"
        case .system: "system prompt changed"
        case .epoch: "new context"
        case .rewind: "rewound"
        case .unknown: "unknown cause"
        }
    }

    /// The cache-hit share of a total's input: "95 %"; "–" without input.
    public static func cachedShare(_ t: UsageTotals) -> String {
        cachedPercent(t.usage).map { "\($0) %" } ?? "\u{2013}"
    }

    /// "1.4 s to first token".
    public static func firstToken(ms: Int) -> String {
        "\(InspectorWords.took(ms: ms)) to first token"
    }

    /// A speed: "27 tok/s", "18.4 tok/s".
    public static func speed(_ tps: Double) -> String { StatusFormat.speed(tps) }

    /// A value as the chart labels it: "$0.534", "1.3M", "90"; its max label adds " max".
    public static func chartValue(_ v: Double, _ metric: UsageModel.Metric) -> String {
        let n = Int(max(0, v).rounded())
        switch metric {
        case .cost: return money(v)
        case .tokens, .cache: return compact(n)
        case .requests: return count(n)
        }
    }

    /// A value as a sentence or a row says it: "$0.534", "1.3M tokens", "803K cached", "90
    /// requests" (`low_view::usage::value_words`).
    public static func valueWords(_ v: Double, _ metric: UsageModel.Metric) -> String {
        let n = Int(max(0, v).rounded())
        switch metric {
        case .cost: return money(v)
        case .tokens: return "\(compact(n)) tokens"
        case .cache: return "\(compact(n)) cached"
        case .requests: return requests(n)
        }
    }

    /// A value exactly, for a tooltip: "$0.534", "803,883", "90".
    public static func exactValue(_ v: Double, _ metric: UsageModel.Metric) -> String {
        metric == .cost ? money(v) : count(Int(max(0, v).rounded()))
    }

    // MARK: The tables (low_view::usage::TABLE_COLUMNS and REQUEST_COLUMNS)

    /// The grouped table's columns, in order. Narrow, Time goes, then Requests, then Input
    /// and Output become one column, `tokensColumn`.
    public static let tableColumns = [
        "Name", "Requests", "Input", "Cached", "Output", "Time", "Cost",
    ]
    /// Input and Output in one column, on a narrow page.
    public static let tokensColumn = "Tokens"
    /// The drill-down's request columns, in order. Narrow, Retries goes, then Reasoning,
    /// Speed, First token and Took.
    public static let requestColumns = [
        "Time", "Kind", "Model", "Input", "Cached", "Output", "Reasoning", "Took",
        "First token", "Speed", "Retries", "Cost",
    ]

    /// What a column of the grouped table counts, for its header's tooltip.
    public static func columnHelp(_ label: String) -> String? {
        switch label {
        case "Input": "Input tokens: uncached, cached and cache writes"
        case "Cached": "The share of the input that was cached"
        case "Output": "Output tokens, reasoning included"
        case "Tokens": "Input and output tokens"
        case "Time": "Time spent on requests"
        default: nil
        }
    }

    /// A row's cell of the grouped table: its column, its words, and with "Current
    /// prices" the recorded cost when it differs.
    public struct RowCell: Equatable, Sendable {
        public var column: String
        public var text: String
        public var recorded: String?
    }

    /// A row's number cells, in `tableColumns` order (`merged`: Input and Output as one
    /// Tokens cell, "5,921,000 / 185,000"). "not reported" for tokens where every request
    /// of the row is partial.
    public static func rowCells(
        _ t: UsageTotals, billing: Billing?, reprice: Bool, merged: Bool
    ) -> [RowCell] {
        let partial = t.requests > 0 && (t.partial ?? 0) >= t.requests
        func tok(_ n: Int) -> String { partial ? notReported : count(n) }
        let input = tok(read(t.usage))
        let output = tok(t.usage.output)
        var cost = costCell(t, billing: billing).cell
        var recorded: String?
        if reprice {
            let now = costCell(t, billing: billing, now: true).cell
            recorded = now == cost ? nil : cost
            cost = now
        }
        var out = [RowCell(column: "Requests", text: count(t.requests))]
        if merged {
            let text = partial ? notReported : "\(input) / \(output)"
            out.append(RowCell(column: tokensColumn, text: text))
            out.append(RowCell(column: "Cached", text: cachedShare(t)))
        } else {
            out.append(RowCell(column: "Input", text: input))
            out.append(RowCell(column: "Cached", text: cachedShare(t)))
            out.append(RowCell(column: "Output", text: output))
        }
        out.append(RowCell(column: "Time", text: duration(ms: t.wallMs)))
        out.append(RowCell(column: "Cost", text: cost, recorded: recorded))
        return out
    }

    /// A row's accessible value: every figure, the columns a narrow window drops too,
    /// "Requests 412, Input 5,921,000, Cached 62 %, Output 185,000, Time 1 h 27 min, Cost
    /// $2.45".
    public static func rowSpoken(_ t: UsageTotals, billing: Billing?, reprice: Bool) -> String {
        rowCells(t, billing: billing, reprice: reprice, merged: false)
            .map { "\($0.column) \($0.text)" }.joined(separator: ", ")
    }

    /// The drill-down's line under the session's title: "24 requests · 586K input · 62 %
    /// cached · 9.1K output · 3 min · $0.743", then "· 3 web searches" when the provider ran
    /// any.
    public static func sessionTotals(_ t: UsageTotals, billing: Billing?) -> String {
        var parts = [
            requests(t.requests), "\(compact(read(t.usage))) input",
            "\(cachedShare(t)) cached", "\(compact(t.usage.output)) output",
            duration(ms: t.wallMs), costCell(t, billing: billing).long,
        ]
        if let searches = webSearches(t.usage.webSearches ?? 0) { parts.append(searches) }
        return parts.joined(separator: " · ")
    }

    /// The web searches the provider ran: "1 web search", "3 web searches"; nil for 0
    /// (`low_view::usage::web_searches_words`).
    public static func webSearches(_ n: Int) -> String? {
        switch n {
        case ...0: nil
        case 1: "1 web search"
        default: "\(n) web searches"
        }
    }

    /// A total's figures in full, as its hover lists them (`low_view::usage::total_details`):
    /// input (and the cached part of it), cache writes and reasoning where reported, output,
    /// then the speeds and the cost.
    public static func totalDetails(_ t: UsageTotals, billing: Billing?, now: Bool)
        -> [(label: String, value: String)]
    {
        let u = t.usage
        var out: [(label: String, value: String)] = [
            ("Input tokens", count(read(u))),
            (
                "Cached tokens",
                cachedPercent(u).map { "\(count(u.cacheRead)) · \($0) %" } ?? count(u.cacheRead)
            ),
        ]
        if u.cacheWrite > 0 {
            out.append(("Cache writes", count(u.cacheWrite)))
        } else if u.cacheWriteReported == false {
            // The route does not report its cache writes: unknown, not none.
            out.append(("Cache writes", "—"))
        }
        out.append(("Output tokens", count(u.output)))
        if let r = u.reasoning, r > 0 { out.append(("Reasoning tokens", count(r))) }
        out.append(("Requests", count(t.requests)))
        if let ms = t.ttftMs { out.append(("First token", InspectorWords.took(ms: ms))) }
        if let v = t.outTps, v > 0 { out.append(("Output speed", speed(v))) }
        if let v = t.savedUsd, v > 0 { out.append(("Saved by the cache", money(v))) }
        out.append(("Cost", costCell(t, billing: billing, now: now).long))
        return out
    }

    /// The same as a tooltip's lines: "Input tokens 5,921,000".
    public static func detailLines(_ t: UsageTotals, billing: Billing?, now: Bool) -> String {
        totalDetails(t, billing: billing, now: now).map { "\($0.label) \($0.value)" }
            .joined(separator: "\n")
    }

    // MARK: Who pays

    /// Who pays, as the speeds name it: "Metered", "ChatGPT plan", "Local".
    public static func billingName(_ b: Billing) -> String {
        switch b {
        case .metered: "Metered"
        case .plan: planShort
        case .local: local
        case .unknown: "Other"
        }
    }

    /// The Speed tile's popover: a line for each who-pays with a measured speed, "Metered
    /// · 39 tok/s · 1.4 s to first token".
    public static func speedLines(_ s: UsageSummary) -> [String] {
        s.billing.filter { $0.totals.requests > 0 }.compactMap { b in
            var parts = [billingName(b.billing)]
            if let v = b.totals.outTps, v > 0 { parts.append(speed(v)) }
            if let ms = b.totals.ttftMs { parts.append(firstToken(ms: ms)) }
            return parts.count > 1 ? parts.joined(separator: " · ") : nil
        }
    }

    /// Under Spend when a ChatGPT plan was used: "ChatGPT plan: about $0.548 at API
    /// prices".
    public static func planAPILine(_ s: UsageSummary, reprice: Bool) -> String? {
        guard let t = s.billing.first(where: { $0.billing == .plan })?.totals else { return nil }
        let api = reprice ? (t.apiEquivNowUsd ?? t.apiEquivUsd) : t.apiEquivUsd
        return api.map { "\(planShort): about \(money($0)) at API prices" }
    }

    /// A line under the tiles for each class that has usage (`low_view::usage::class_lines`).
    public struct ClassLine: Equatable, Sendable, Identifiable {
        public enum Kind: Sendable { case local, plan, noPrice }
        public var kind: Kind
        /// "Local", "Included in your ChatGPT plan", "12 requests have no price".
        public var label: String
        /// "1.9M input, 88K output", "124K tokens"; may be empty.
        public var detail: String
        public var id: String { label }
    }

    /// Local, the plan, then the requests without a price.
    public static func classLines(_ s: UsageSummary) -> [ClassLine] {
        var out: [ClassLine] = []
        for (billing, kind, name) in [
            (Billing.local, ClassLine.Kind.local, local), (.plan, .plan, plan),
        ] {
            if let b = s.billing.first(where: { $0.billing == billing && $0.totals.requests > 0 }) {
                let u = b.totals.usage
                out.append(
                    ClassLine(
                        kind: kind, label: name,
                        detail: "\(compact(read(u))) input, \(compact(u.output)) output"))
            }
        }
        let unpriced = s.total.unpriced ?? 0
        if unpriced > 0 {
            // The tokens are known when the rows that hold only unpriced requests hold all.
            let whole = s.rows.map(\.totals).filter {
                ($0.unpriced ?? 0) == $0.requests && $0.requests > 0
            }
            var detail = ""
            if whole.reduce(0, { $0 + $1.requests }) == unpriced {
                let n = whole.reduce(0) { $0 + read($1.usage) + $1.usage.output }
                detail = "\(compact(n)) tokens"
            }
            out.append(ClassLine(kind: .noPrice, label: haveNoPrice(unpriced), detail: detail))
        }
        return out
    }

    public static func count(_ n: Int) -> String { StatusFormat.count(n) }

    /// The tokens a request read: fresh, from the cache and written to it.
    public static func read(_ usage: Usage) -> Int {
        usage.input + usage.cacheRead + usage.cacheWrite
    }

    /// Time spent on requests (`low_view::usage::duration`): "45 s", "58 min", "1 h 27
    /// min", "2 h".
    public static func duration(ms: Int) -> String {
        let secs = (max(0, ms) + 500) / 1000
        if secs < 60 { return "\(secs) s" }
        let minutes = (secs + 30) / 60
        switch (minutes / 60, minutes % 60) {
        case (0, let m): return "\(m) min"
        case (let h, 0): return "\(h) h"
        case (let h, let m): return "\(h) h \(m) min"
        }
    }

    /// A local time of day, "14:05", of a Unix time in milliseconds, `utcOffset` seconds
    /// east of UTC (`low_view::usage::clock_time`).
    public static func clock(atMs: Int, utcOffset: Int) -> String {
        let secs = Int((Double(atMs) / 1000).rounded(.down)) + utcOffset
        let ofDay = ((secs % 86_400) + 86_400) % 86_400
        return pad(ofDay / 3600, 2) + ":" + pad(ofDay / 60 % 60, 2)
    }

    // MARK: Dates

    static let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    static let weekdays = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]

    /// A `YYYY-MM-DD` day as (year, month, day).
    public static func parts(_ day: String) -> (year: Int, month: Int, day: Int)? {
        let p = day.split(separator: "-")
        guard p.count == 3, let y = Int(p[0]), let m = Int(p[1]), let d = Int(p[2]),
            (1...12).contains(m), (1...31).contains(d)
        else { return nil }
        return (y, m, d)
    }

    /// Days since 1970-01-01 of a civil date.
    public static func ordinal(_ year: Int, _ month: Int, _ day: Int) -> Int {
        let y = month <= 2 ? year - 1 : year
        let era = (y >= 0 ? y : y - 399) / 400
        let yoe = y - era * 400
        let mp = (month + 9) % 12
        let doy = (153 * mp + 2) / 5 + day - 1
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
        return era * 146_097 + doe - 719_468
    }

    public static func ordinal(_ day: String) -> Int? {
        parts(day).map { ordinal($0.year, $0.month, $0.day) }
    }

    /// The civil date of a day count since 1970-01-01.
    public static func civil(_ days: Int) -> (year: Int, month: Int, day: Int) {
        let z = days + 719_468
        let era = (z >= 0 ? z : z - 146_096) / 146_097
        let doe = z - era * 146_097
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
        let mp = (5 * doy + 2) / 153
        let d = doy - (153 * mp + 2) / 5 + 1
        let m = mp < 10 ? mp + 3 : mp - 9
        return (yoe + era * 400 + (m <= 2 ? 1 : 0), m, d)
    }

    /// A day count as `YYYY-MM-DD`.
    public static func dayKey(_ days: Int) -> String {
        let c = civil(days)
        return "\(c.year)-" + pad(c.month, 2) + "-" + pad(c.day, 2)
    }

    /// "29 Nov 2026".
    public static func date(_ day: String) -> String? {
        parts(day).map { "\($0.day) \(months[$0.month - 1]) \($0.year)" }
    }

    /// "23 Nov".
    public static func shortDate(_ day: String) -> String? {
        parts(day).map { "\($0.day) \(months[$0.month - 1])" }
    }

    /// "Wed 25 Nov".
    public static func dayLabel(_ day: String) -> String? {
        guard let n = ordinal(day), let short = shortDate(day) else { return nil }
        return weekdays[((n % 7) + 11) % 7] + " " + short
    }

    /// "23 to 29 Nov", "30 Nov to 6 Dec", "30 Dec 2025 to 5 Jan 2026"; one day alone:
    /// "25 Nov".
    public static func span(_ from: String, _ to: String) -> String {
        guard let a = parts(from), let b = parts(to) else { return "\(from) to \(to)" }
        if from == to { return "\(a.day) \(months[a.month - 1])" }
        if a.year != b.year {
            return "\(date(from) ?? from) to \(date(to) ?? to)"
        }
        if a.month == b.month { return "\(a.day) to \(b.day) \(months[b.month - 1])" }
        return "\(a.day) \(months[a.month - 1]) to \(b.day) \(months[b.month - 1])"
    }

    /// The days from `from` to `to`, both counted.
    public static func days(from: String, to: String) -> Int? {
        guard let a = ordinal(from), let b = ordinal(to) else { return nil }
        return b - a + 1
    }

    /// The chart's bucket for a range of `days` (`low_view::usage::series_unit`): days up
    /// to 92, ISO weeks up to two years, then months.
    public static func seriesUnit(days: Int) -> SeriesUnit {
        days <= 92 ? .day : days <= 730 ? .week : .month
    }

    /// The first and last day of a bucket: `2026-11-25`, `2026-W48`, `2026-11` or the
    /// hour `2026-11-29T09` (its day).
    public static func bucket(_ key: String) -> (from: String, to: String)? {
        if parts(key) != nil { return (key, key) }
        if let (day, _) = hour(key) { return (day, day) }
        let p = key.split(separator: "-")
        guard p.count == 2, let year = Int(p[0]) else { return nil }
        if p[1].hasPrefix("W"), let week = Int(p[1].dropFirst()), (1...53).contains(week) {
            // ISO week 1 holds 4 January.
            let jan4 = ordinal(year, 1, 4)
            let monday = jan4 - ((jan4 + 3) % 7 + 7) % 7 + (week - 1) * 7
            return (dayKey(monday), dayKey(monday + 6))
        }
        guard let month = Int(p[1]), (1...12).contains(month) else { return nil }
        let first = ordinal(year, month, 1)
        let next = month == 12 ? ordinal(year + 1, 1, 1) : ordinal(year, month + 1, 1)
        return (dayKey(first), dayKey(next - 1))
    }

    /// An hour's key as its day and its time: ("2026-11-29", "09:00").
    public static func hour(_ key: String) -> (day: String, time: String)? {
        let p = key.split(separator: "T")
        guard p.count == 2, parts(String(p[0])) != nil, let h = Int(p[1]), (0...23).contains(h)
        else { return nil }
        return (String(p[0]), pad(h, 2) + ":00")
    }

    /// A bucket for people: "Wed 25 Nov", "week of 23 Nov", "Nov 2026", "09:00 on Sun 29
    /// Nov".
    public static func bucketLabel(_ key: String) -> String {
        if let day = dayLabel(key) { return day }
        if let (day, time) = hour(key) { return "\(time) on \(dayLabel(day) ?? day)" }
        guard let span = bucket(key) else { return key }
        if key.contains("-W") { return "week of " + (shortDate(span.from) ?? span.from) }
        guard let p = parts(span.from) else { return key }
        return "\(months[p.month - 1]) \(p.year)"
    }

    /// A bucket's first day, for the dates under the chart: "23 Nov".
    public static func bucketStart(_ key: String) -> String {
        if let (_, time) = hour(key) { return time }
        guard let span = bucket(key) else { return key }
        if key.contains("-W") || parts(key) != nil { return shortDate(span.from) ?? key }
        return bucketLabel(key)
    }

    // MARK: Prices

    /// "Prices as of 29 Nov 2026 (shipped with LOW)", "(updated 16 Dec 2026)"; past 180
    /// days " They may have changed." is added.
    public static func pricesAsOf(asOf: String?, updated: String?, today: String) -> String {
        guard let asOf, let date = date(asOf) else { return "Prices with no date" }
        var text = "Prices as of \(date) "
        text += updated.flatMap(Self.date).map { "(updated \($0))" } ?? "(shipped with LOW)"
        if let a = ordinal(asOf), let t = ordinal(today), t - a > 180 {
            text += ". They may have changed."
        }
        return text
    }

    /// The foot of the page.
    public static func estimateFoot(asOf: String?) -> String {
        let date = asOf.flatMap(Self.date).map { " as of \($0)" } ?? ""
        return "Costs are estimates from list prices\(date). Your provider's invoice is what you "
            + "pay. Usage is kept on this computer."
    }

    /// What "Check for latest prices" changed: "3 prices changed, 2 added."
    public static func updated(_ u: PricesUpdated) -> String {
        let items = [(u.changed, "changed"), (u.added, "added"), (u.removed, "removed")]
            .filter { $0.0 > 0 }
        guard let first = items.first else { return "No prices changed." }
        var text = "\(first.0) \(first.0 == 1 ? "price" : "prices") \(first.1)"
        for item in items.dropFirst() { text += ", \(item.0) \(item.1)" }
        return text + "."
    }

    /// A price row's origin.
    public static func origin(_ o: PriceOrigin) -> String {
        switch o {
        case .user: "Yours"
        case .fetched: "Fetched"
        case .shipped: "LOW's"
        case .fixed: "Fixed"
        case .unknown: ""
        }
    }

    /// The `[[prices]]` lines for a model without a price.
    public static func priceSnippet(provider: String, model: String, today: String) -> String {
        """
        [[prices]]
        provider = "\(provider)"
        model = "\(model)"
        input = 0.00   # USD per million tokens
        output = 0.00
        as_of = "\(today)"
        """
    }

    // MARK: The page

    /// "Reading 212 older sessions · 64 %. Totals grow until it ends."
    public static func importing(done: Int, total: Int) -> String {
        guard total > 0 else { return "Reading older sessions. Totals grow until it ends." }
        let percent = StatusFormat.percent(Double(done), of: Double(total))
        return "Reading \(count(total)) older sessions · \(percent) %. Totals grow until it ends."
    }

    /// The range control's labels.
    public static func range(_ r: UsageRange) -> String {
        switch r {
        case .day: "Today"
        case .week: "7 days"
        case .month: "30 days"
        case .year: "Year"
        case .all, .unknown: "All"
        }
    }

    /// The grouping control's labels.
    public static func group(_ g: UsageGroup) -> String {
        switch g {
        case .model: "Model"
        case .project: "Project"
        case .provider: "Provider"
        case .day: "Day"
        case .week: "Week"
        case .month: "Month"
        case .kind: "Kind"
        case .session: "Session"
        case .unknown: ""
        }
    }

    /// A request's kind chip: "Turn 6", "Sub-agent", "Benchmark"
    /// (`low_view::usage::kind_chip`).
    public static func kind(_ k: UsageKind, turn: Int? = nil) -> String {
        k == .turn ? turn.map { "Turn \($0)" } ?? "Turn" : kindName(k)
    }

    /// A kind as the kinds picker and a Kind row name it: "Turns", "Sub-agent"
    /// (`low_view::usage::kind_name`).
    public static func kindName(_ k: UsageKind) -> String {
        switch k {
        case .turn: "Turns"
        case .subAgent: "Sub-agent"
        case .compaction: "Compaction"
        case .prewarm: "Pre-warm"
        case .bench: "Benchmark"
        case .unknown: "Other"
        }
    }

    /// The chart's accessible name (`low_view::usage::chart_name`): "Cost per day, 23 to 29
    /// Nov. Highest $0.534 on Wed 25 Nov"; ". No usage" when every bucket is empty.
    public static func chartName(
        metric: UsageModel.Metric, unit: SeriesUnit, from: String, to: String,
        highest: (key: String, value: Double)?
    ) -> String {
        let per: String =
            switch unit {
            case .hour: "hour"
            case .week: "week"
            case .month: "month"
            default: "day"
            }
        let head = "\(metric.label) per \(per), \(span(from, to))."
        guard let highest, highest.value > 0 else { return head + " No usage" }
        let value = valueWords(highest.value, metric)
        let label = bucketLabel(highest.key)
        let at: String =
            if hour(highest.key) != nil {
                "at "
            } else if label.hasPrefix("week") {
                "in the "
            } else if parts(highest.key) == nil {
                "in "
            } else {
                "on "
            }
        return head + " Highest \(value) " + at + label
    }

    static func pad(_ n: Int, _ width: Int) -> String {
        let s = String(n)
        return String(repeating: "0", count: max(0, width - s.count)) + s
    }
}

/// How one request of the drill-down reads (`low_view::usage::request_cells`).
public enum UsageRequestWords {
    /// "Turn 4 · claude-opus-5-5".
    public static func name(_ r: UsageRecord) -> String {
        "\(UsageWords.kind(r.kind, turn: r.turn)) · \(r.served ?? r.model)"
    }

    /// A request's cells, exactly, in `UsageWords.requestColumns` order; "not reported"
    /// where its provider gave none.
    public static func cells(_ r: UsageRecord, utcOffset: Int) -> [String] {
        let u = r.usage
        let none =
            r.partial && u.input + u.cacheRead + u.cacheWrite + u.output == 0
            && (u.reasoning ?? 0) == 0
        func n(_ v: Int) -> String { none ? UsageWords.notReported : UsageWords.count(v) }
        let cached =
            none
            ? UsageWords.notReported
            : UsageWords.cachedPercent(u).map { "\(UsageWords.count(u.cacheRead)) · \($0) %" }
                ?? UsageWords.count(u.cacheRead)
        return [
            UsageWords.clock(atMs: r.atMs, utcOffset: utcOffset),
            UsageWords.kind(r.kind, turn: r.turn),
            r.served ?? r.model,
            n(UsageWords.read(u)),
            cached,
            n(u.output),
            (u.reasoning ?? 0) > 0 ? UsageWords.count(u.reasoning ?? 0) : "",
            InspectorWords.took(ms: r.wallMs),
            r.ttftMs.map { InspectorWords.took(ms: $0) } ?? "",
            speed(r).map(UsageWords.speed) ?? "",
            r.retries > 0 ? "\(r.retries)" : "",
            cost(r),
        ]
    }

    /// The row's accessible value: every figure after the name's, "Time 09:31, Input 50,100,
    /// Cached 48,000 · 95 %, Output 412, Took 8.4 s, …, Cost $0.027".
    public static func spoken(_ r: UsageRecord, utcOffset: Int) -> String {
        zip(UsageWords.requestColumns, cells(r, utcOffset: utcOffset))
            .filter { !$0.1.isEmpty && $0.0 != "Kind" && $0.0 != "Model" }
            .map { "\($0.0) \($0.1)" }.joined(separator: ", ")
    }

    /// Output tokens a second after the first token, when it can be told.
    public static func speed(_ r: UsageRecord) -> Double? {
        guard let ttft = r.ttftMs else { return nil }
        let writing = r.wallMs - ttft
        guard r.usage.output > 0, writing > 0 else { return nil }
        return Double(r.usage.output) * 1000 / Double(writing)
    }

    public static func cost(_ r: UsageRecord) -> String {
        UsageWords.costCell(
            billing: r.billing, cost: r.costUsd, unpriced: r.unpriced ? max(1, r.requests) : nil,
            apiEquiv: r.apiEquivUsd, requests: r.requests
        ).cell
    }
}
