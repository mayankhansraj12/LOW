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
    /// "What is this?" in Cache health: docs/caching.md in short.
    public static let cacheExplainer = [
        "Providers keep the start of a prompt they have just seen for a few minutes, and read "
            + "it back at a fraction of the price. LOW keeps the start of every request the "
            + "same, so each request can read the one before it from the cache.",
        "A miss is a request that read back less than 80 % of what the cache should have "
            + "held. Expired: more time passed between requests than the cache keeps them. "
            + "Effort, model, tools or system prompt changed: the start of the prompt changed. "
            + "Unknown: nothing LOW did explains it.",
        "Local models keep their own cache and report no reads, so their input counts as "
            + "fresh. More in docs/caching.md.",
    ]

    /// The waterfall's title: "Requests", or "The latest 80 of 140 requests".
    public static func waterfallTitle(_ shown: Int, of all: Int) -> String {
        shown < all ? "The latest \(shown) of \(all) requests" : "Requests"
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
        billing: Billing?, cost: Double?, unpriced: Int?, apiEquiv: Double?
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
            return (local, local)
        }
    }

    /// A row's or a total's Cost cell.
    public static func costCell(_ totals: UsageTotals, billing: Billing?, now: Bool = false)
        -> (cell: String, long: String)
    {
        if now {
            return costCell(
                billing: billing, cost: totals.costNowUsd, unpriced: totals.unpricedNow,
                apiEquiv: totals.apiEquivNowUsd)
        }
        return costCell(
            billing: billing, cost: totals.costUsd, unpriced: totals.unpriced,
            apiEquiv: totals.apiEquivUsd)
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
    /// changed".
    public static func missReason(_ m: CacheMiss) -> String {
        switch m {
        case .expired: "expired"
        case .effort: "effort changed"
        case .model: "model changed"
        case .tools: "tools changed"
        case .system: "system prompt changed"
        case .epoch: "new epoch"
        case .rewind: "rewound"
        case .unknown: "unknown"
        }
    }

    /// Input exactly, with its parts: "Input 5,921,000 (3,680,000 cached · 61,000 written to
    /// cache)".
    public static func inputDetail(_ u: Usage) -> String {
        var parts: [String] = []
        if u.cacheRead > 0 { parts.append("\(count(u.cacheRead)) cached") }
        if u.cacheWrite > 0 { parts.append("\(count(u.cacheWrite)) written to cache") }
        let head = "Input \(count(read(u)))"
        return parts.isEmpty ? head : head + " (" + parts.joined(separator: " · ") + ")"
    }

    /// Output exactly, with its reasoning: "Output 185,000 (21,000 reasoning)".
    public static func outputDetail(_ u: Usage) -> String {
        let head = "Output \(count(u.output))"
        guard let r = u.reasoning, r > 0 else { return head }
        return head + " (\(count(r)) reasoning)"
    }

    /// A row's tooltip, exactly: "Input 5,921,000 (3,680,000 cached · 61,000 written to
    /// cache)", "Output 185,000 (21,000 reasoning)", "62 % of input cached", the cost.
    public static func rowDetail(_ t: UsageTotals, cost: String) -> String {
        var lines = [inputDetail(t.usage), outputDetail(t.usage)]
        if let pct = cachedPercent(t.usage) { lines.append("\(pct) % of input cached") }
        lines.append("\(requests(t.requests)) · \(time(ms: t.wallMs)) · \(cost)")
        return lines.joined(separator: "\n")
    }

    /// A row as assistive technology reads it: "412 requests, 5,921,000 input tokens,
    /// 3,680,000 cached, 62 percent cached, 185,000 output tokens, $2.45".
    public static func rowSpoken(_ t: UsageTotals, cost: String) -> String {
        var parts = [requests(t.requests), "\(count(read(t.usage))) input tokens"]
        if t.usage.cacheRead > 0 { parts.append("\(count(t.usage.cacheRead)) cached") }
        if let pct = cachedPercent(t.usage) { parts.append("\(pct) percent cached") }
        parts.append("\(count(t.usage.output)) output tokens")
        parts.append(cost)
        return parts.joined(separator: ", ")
    }

    /// What a column of the table counts, for its header's tooltip.
    public static func columnHelp(_ title: String) -> String {
        switch title {
        case "Input": "Input tokens: fresh, cached and written to the cache"
        case "Cached": "Cached tokens: the part of the input read from the cache"
        case "Output": "Output tokens, reasoning included"
        case "Hit": "The share of the input read from the cache"
        case "Tokens": "Input and output tokens"
        case "Per request": "The cost of one request, on average"
        default: title
        }
    }

    /// The table's Per request cell: "$0.008", "~$0.009" for the plan at API prices, ""
    /// with no money.
    public static func perRequest(_ t: UsageTotals) -> String {
        guard t.requests > 0 else { return "" }
        let n = Double(t.requests)
        if let cost = t.costUsd, cost > 0 { return money(cost / n) }
        if let plan = t.apiEquivUsd, plan > 0 { return "~" + money(plan / n) }
        return ""
    }

    /// "1.4 s to first token".
    public static func firstToken(ms: Int) -> String {
        "\(InspectorWords.took(ms: ms)) to first token"
    }

    /// The speed figures of some totals: "38.8 tok/s", "1.4 s to first token".
    public static func speedParts(_ t: UsageTotals) -> [String] {
        var out: [String] = []
        if let tps = t.outTps, tps > 0 { out.append(StatusFormat.speed(tps)) }
        if let ttft = t.ttftMs { out.append(firstToken(ms: ttft)) }
        return out
    }
    public static func count(_ n: Int) -> String { StatusFormat.count(n) }

    /// The tokens a request read: fresh, from the cache and written to it.
    public static func read(_ usage: Usage) -> Int {
        usage.input + usage.cacheRead + usage.cacheWrite
    }

    /// Time spent: "58 min", "1 h 25 min", "31 s"; "0 s" for none.
    public static func time(ms: Int) -> String {
        ms <= 0 ? "0 s" : StatusFormat.estimate(Double(ms) / 1000)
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

    /// A kind in the filter and in a request row: "Turn 6", "Sub-agent".
    public static func kind(_ k: UsageKind, turn: Int? = nil) -> String {
        switch k {
        case .turn: turn.map { "Turn \($0)" } ?? "Turn"
        case .subAgent: "Sub-agent"
        case .compaction: "Compaction"
        case .prewarm: "Pre-warm"
        case .bench: "Bench"
        case .unknown: "Other"
        }
    }

    /// The local class line: "Local · 1.9M input, 88K output".
    public static func classDetail(_ t: UsageTotals) -> String {
        "\(compact(read(t.usage))) input, \(compact(t.usage.output)) output"
    }

    /// The Cost cell's note under it in the totals card, when a plan was used.
    public static func planAtAPI(_ usd: Double) -> String {
        "ChatGPT plan: about \(money(usd)) at API prices"
    }

    /// The chart's accessible name: "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25
    /// Nov".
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
        let value: String =
            switch metric {
            case .cost: money(highest.value)
            case .tokens: "\(tokens(Int(highest.value))) tokens"
            case .cache: "\(tokens(Int(highest.value))) cached"
            case .requests: requests(Int(highest.value))
            }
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
