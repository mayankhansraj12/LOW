import Foundation

// The usage history and the price book: docs/bridge-protocol.md 7.7 and section 13.
// `tests/fixtures/bridge/usage.jsonl` is the reference conversation.

/// Who pays for a request, and how.
public enum Billing: String, WireEnum {
    /// Per token, at a price that may be unknown ("no price").
    case metered
    /// Included in a ChatGPT plan.
    case plan
    /// A model on this computer, a local server, the mock: no money.
    case local
    case unknown
}

/// What a usage record was spent on.
public enum UsageKind: String, WireEnum {
    case turn
    case compaction
    case subAgent = "sub_agent"
    case prewarm
    case bench
    case unknown
}

/// Why a request read less than 80 % of what it was expected to from the provider's cache
/// (`UsageRecord.cacheMiss`). `unknown` is the alarm: something LOW did not plan for.
public enum CacheMiss: String, WireEnum {
    case expired
    case effort
    case model
    case tools
    case system
    case epoch
    case rewind
    case unknown
}

/// A range that rolls back from today.
public enum UsageRange: String, WireEnum {
    case day
    case week
    case month
    case year
    case all
    case unknown
}

/// What a row of `usage.summary` groups by.
public enum UsageGroup: String, WireEnum {
    case day
    /// ISO weeks, keyed `2026-W48`.
    case week
    /// Calendar months, keyed `2026-11`.
    case month
    case project
    case model
    case provider
    case kind
    /// The root session (a sub-agent's requests count under its parent).
    case session
    case unknown
}

/// One bar of the chart: days up to 92 days, ISO weeks up to two years, then months,
/// unless `UsageQuery.unit` asks for one.
public enum SeriesUnit: String, WireEnum {
    /// Local hours, keyed `2026-11-29T09`: only when asked for, over at most 2 days.
    case hour
    case day
    case week
    case month
    case unknown
}

/// What the chart's bars are stacked by (`UsageQuery.seriesBy`): the five largest groups
/// of the range and the rest (`UsageSummary.seriesGroups`).
public enum SeriesBy: String, WireEnum {
    /// Keyed `provider/model`.
    case model
    /// Keyed by the project's folder.
    case project
    case kind
    case unknown
}

public enum ExportWhat: String, WireEnum {
    case rows
    case records
    case unknown
}

public enum ExportFormat: String, WireEnum {
    case csv
    case json
    case unknown
}

/// Where a price row comes from.
public enum PriceOrigin: String, WireEnum {
    case fixed
    /// `[[prices]]` in config.toml.
    case user
    /// "Check for latest prices".
    case fetched
    /// The table LOW was built with.
    case shipped
    case unknown
}

/// A price for prompts above `above` tokens.
public struct RateTier: Codable, Hashable, Sendable {
    public var above: Int
    public var input: Double
    public var output: Double
    public var cacheRead: Double?
    public var cacheWrite: Double?
    public var cacheWriteLong: Double?
    public var reasoning: Double?

    public init(above: Int, input: Double, output: Double) {
        self.above = above
        self.input = input
        self.output = output
    }

    enum CodingKeys: String, CodingKey {
        case above
        case input
        case output
        case cacheRead = "cache_read"
        case cacheWrite = "cache_write"
        case cacheWriteLong = "cache_write_long"
        case reasoning
    }
}

/// The price that applies to one model, in USD per million tokens.
public struct Rate: Codable, Hashable, Sendable {
    /// `<origin>:<as_of>:<8 hex>`.
    public var id: String
    public var input: Double
    public var output: Double
    /// `nil`: cache reads bill as input.
    public var cacheRead: Double?
    /// Cache writes at the default lifetime; `nil`: billed as input.
    public var cacheWrite: Double?
    /// Cache writes at the longer lifetime; `nil`: billed as `cacheWrite`.
    public var cacheWriteLong: Double?
    /// `nil`: reasoning bills inside output.
    public var reasoning: Double?
    public var asOf: String?
    /// Above this many prompt tokens a request has no price.
    public var maxPrompt: Int?
    public var tiers: [RateTier]

    public init(id: String, input: Double, output: Double) {
        self.id = id
        self.input = input
        self.output = output
        tiers = []
    }

    enum CodingKeys: String, CodingKey {
        case id
        case input
        case output
        case cacheRead = "cache_read"
        case cacheWrite = "cache_write"
        case cacheWriteLong = "cache_write_long"
        case reasoning
        case asOf = "as_of"
        case maxPrompt = "max_prompt"
        case tiers
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        input = try c.decode(Double.self, forKey: .input)
        output = try c.decode(Double.self, forKey: .output)
        cacheRead = try c.decodeIfPresent(Double.self, forKey: .cacheRead)
        cacheWrite = try c.decodeIfPresent(Double.self, forKey: .cacheWrite)
        cacheWriteLong = try c.decodeIfPresent(Double.self, forKey: .cacheWriteLong)
        reasoning = try c.decodeIfPresent(Double.self, forKey: .reasoning)
        asOf = try c.decodeIfPresent(String.self, forKey: .asOf)
        maxPrompt = try c.decodeIfPresent(Int.self, forKey: .maxPrompt)
        tiers = try c.decodeIfPresent([RateTier].self, forKey: .tiers) ?? []
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(input, forKey: .input)
        try c.encode(output, forKey: .output)
        try c.encodeIfPresent(cacheRead, forKey: .cacheRead)
        try c.encodeIfPresent(cacheWrite, forKey: .cacheWrite)
        try c.encodeIfPresent(cacheWriteLong, forKey: .cacheWriteLong)
        try c.encodeIfPresent(reasoning, forKey: .reasoning)
        try c.encodeIfPresent(asOf, forKey: .asOf)
        try c.encodeIfPresent(maxPrompt, forKey: .maxPrompt)
        if !tiers.isEmpty { try c.encode(tiers, forKey: .tiers) }
    }
}

/// One model request (or, with `approx`, one turn of an older session).
public struct UsageRecord: Codable, Hashable, Sendable {
    public var atMs: Int
    /// The local date then, `YYYY-MM-DD`.
    public var day: String
    public var session: SessionID?
    /// The request's number in its session, from 1; 0 when there is none.
    public var seq: Int
    public var turn: Int?
    /// A sub-agent's requests: the session that ran `task`.
    public var parent: SessionID?
    public var project: String
    public var provider: String
    public var model: String
    /// The model that answered, when it differs from `model`.
    public var served: String?
    public var kind: UsageKind
    public var billing: Billing
    public var usage: Usage
    public var costUsd: Double?
    /// `plan` records: what it would have cost at OpenAI's API price.
    public var apiEquivUsd: Double?
    /// The `Rate.id` applied, or `legacy`.
    public var price: String?
    public var wallMs: Int
    public var ttftMs: Int?
    public var retries: Int
    /// 1; an `approx` record's request count.
    public var requests: Int
    public var approx: Bool
    public var partial: Bool
    /// The prompt tokens it was expected to read from the cache: the previous request's
    /// prompt in the same epoch and model; 0 when there was none.
    public var cacheExpect: Int
    /// It read less than 80 % of `cacheExpect` from the cache, and why; `nil` otherwise.
    public var cacheMiss: CacheMiss?

    public init(
        atMs: Int, day: String, provider: String, model: String, kind: UsageKind,
        billing: Billing, usage: Usage = Usage(), wallMs: Int = 0
    ) {
        self.atMs = atMs
        self.day = day
        seq = 0
        project = ""
        self.provider = provider
        self.model = model
        self.kind = kind
        self.billing = billing
        self.usage = usage
        self.wallMs = wallMs
        retries = 0
        requests = 1
        approx = false
        partial = false
        cacheExpect = 0
    }

    enum CodingKeys: String, CodingKey {
        case atMs = "at_ms"
        case day
        case session
        case seq
        case turn
        case parent
        case project
        case provider
        case model
        case served
        case kind
        case billing
        case usage
        case costUsd = "cost_usd"
        case apiEquivUsd = "api_equiv_usd"
        case price
        case wallMs = "wall_ms"
        case ttftMs = "ttft_ms"
        case retries
        case requests
        case approx
        case partial
        case cacheExpect = "cache_expect"
        case cacheMiss = "cache_miss"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        atMs = try c.decode(Int.self, forKey: .atMs)
        day = try c.decode(String.self, forKey: .day)
        session = try c.decodeIfPresent(SessionID.self, forKey: .session)
        seq = try c.decodeIfPresent(Int.self, forKey: .seq) ?? 0
        turn = try c.decodeIfPresent(Int.self, forKey: .turn)
        parent = try c.decodeIfPresent(SessionID.self, forKey: .parent)
        project = try c.decodeIfPresent(String.self, forKey: .project) ?? ""
        provider = try c.decode(String.self, forKey: .provider)
        model = try c.decode(String.self, forKey: .model)
        served = try c.decodeIfPresent(String.self, forKey: .served)
        kind = try c.decode(UsageKind.self, forKey: .kind)
        billing = try c.decode(Billing.self, forKey: .billing)
        usage = try c.decode(Usage.self, forKey: .usage)
        costUsd = try c.decodeIfPresent(Double.self, forKey: .costUsd)
        apiEquivUsd = try c.decodeIfPresent(Double.self, forKey: .apiEquivUsd)
        price = try c.decodeIfPresent(String.self, forKey: .price)
        wallMs = try c.decode(Int.self, forKey: .wallMs)
        ttftMs = try c.decodeIfPresent(Int.self, forKey: .ttftMs)
        retries = try c.decodeIfPresent(Int.self, forKey: .retries) ?? 0
        requests = try c.decodeIfPresent(Int.self, forKey: .requests) ?? 1
        approx = try c.decodeIfPresent(Bool.self, forKey: .approx) ?? false
        partial = try c.decodeIfPresent(Bool.self, forKey: .partial) ?? false
        cacheExpect = try c.decodeIfPresent(Int.self, forKey: .cacheExpect) ?? 0
        cacheMiss = try c.decodeIfPresent(CacheMiss.self, forKey: .cacheMiss)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(atMs, forKey: .atMs)
        try c.encode(day, forKey: .day)
        try c.encodeIfPresent(session, forKey: .session)
        if seq != 0 { try c.encode(seq, forKey: .seq) }
        try c.encodeIfPresent(turn, forKey: .turn)
        try c.encodeIfPresent(parent, forKey: .parent)
        if !project.isEmpty { try c.encode(project, forKey: .project) }
        try c.encode(provider, forKey: .provider)
        try c.encode(model, forKey: .model)
        try c.encodeIfPresent(served, forKey: .served)
        try c.encode(kind, forKey: .kind)
        try c.encode(billing, forKey: .billing)
        try c.encode(usage, forKey: .usage)
        try c.encodeIfPresent(costUsd, forKey: .costUsd)
        try c.encodeIfPresent(apiEquivUsd, forKey: .apiEquivUsd)
        try c.encodeIfPresent(price, forKey: .price)
        try c.encode(wallMs, forKey: .wallMs)
        try c.encodeIfPresent(ttftMs, forKey: .ttftMs)
        if retries != 0 { try c.encode(retries, forKey: .retries) }
        if requests != 1 { try c.encode(requests, forKey: .requests) }
        if approx { try c.encode(true, forKey: .approx) }
        if partial { try c.encode(true, forKey: .partial) }
        if cacheExpect != 0 { try c.encode(cacheExpect, forKey: .cacheExpect) }
        try c.encodeIfPresent(cacheMiss, forKey: .cacheMiss)
    }

    /// A metered request that had no price.
    public var unpriced: Bool { billing == .metered && costUsd == nil }
}

/// `usage.summary`'s params. With neither `range` nor `from`, the range is `week`.
public struct UsageQuery: Codable, Hashable, Sendable {
    public var range: UsageRange?
    public var from: String?
    public var to: String?
    /// A project folder's path.
    public var project: String?
    public var provider: String?
    /// `provider/model`.
    public var model: String?
    public var kind: UsageKind?
    /// A root session: its sub-agents' requests are included.
    public var session: SessionID?
    public var group: UsageGroup
    /// Also price every record with today's prices.
    public var reprice: Bool
    public var limit: Int?
    /// Stack the chart by this; `nil`: not stacked.
    public var seriesBy: SeriesBy?
    /// The size of a bar instead of the one the range picks: `hour` over at most 2 days,
    /// `day` over at most 731.
    public var unit: SeriesUnit?

    public init(range: UsageRange? = nil, group: UsageGroup = .model, reprice: Bool = false) {
        self.range = range
        self.group = group
        self.reprice = reprice
    }

    enum CodingKeys: String, CodingKey {
        case range
        case from
        case to
        case project
        case provider
        case model
        case kind
        case session
        case group
        case reprice
        case limit
        case seriesBy = "series_by"
        case unit
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        range = try c.decodeIfPresent(UsageRange.self, forKey: .range)
        from = try c.decodeIfPresent(String.self, forKey: .from)
        to = try c.decodeIfPresent(String.self, forKey: .to)
        project = try c.decodeIfPresent(String.self, forKey: .project)
        provider = try c.decodeIfPresent(String.self, forKey: .provider)
        model = try c.decodeIfPresent(String.self, forKey: .model)
        kind = try c.decodeIfPresent(UsageKind.self, forKey: .kind)
        session = try c.decodeIfPresent(SessionID.self, forKey: .session)
        group = try c.decodeIfPresent(UsageGroup.self, forKey: .group) ?? .model
        reprice = try c.decodeIfPresent(Bool.self, forKey: .reprice) ?? false
        limit = try c.decodeIfPresent(Int.self, forKey: .limit)
        seriesBy = try c.decodeIfPresent(SeriesBy.self, forKey: .seriesBy)
        unit = try c.decodeIfPresent(SeriesUnit.self, forKey: .unit)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encodeIfPresent(range, forKey: .range)
        try c.encodeIfPresent(from, forKey: .from)
        try c.encodeIfPresent(to, forKey: .to)
        try c.encodeIfPresent(project, forKey: .project)
        try c.encodeIfPresent(provider, forKey: .provider)
        try c.encodeIfPresent(model, forKey: .model)
        try c.encodeIfPresent(kind, forKey: .kind)
        try c.encodeIfPresent(session, forKey: .session)
        try c.encode(group, forKey: .group)
        if reprice { try c.encode(true, forKey: .reprice) }
        try c.encodeIfPresent(limit, forKey: .limit)
        try c.encodeIfPresent(seriesBy, forKey: .seriesBy)
        try c.encodeIfPresent(unit, forKey: .unit)
    }
}

/// Sums over a set of records. A figure nobody had, or a count of 0, is `nil`.
public struct UsageTotals: Codable, Hashable, Sendable {
    public var requests = 0
    public var retries = 0
    public var usage = Usage()
    public var wallMs = 0
    /// What the priced metered records cost.
    public var costUsd: Double?
    /// ChatGPT plan records at API prices; never part of `costUsd`.
    public var apiEquivUsd: Double?
    public var unpriced: Int?
    public var approx: Int?
    public var partial: Int?
    public var costNowUsd: Double?
    public var apiEquivNowUsd: Double?
    public var unpricedNow: Int?
    /// The prompt tokens the records expected to read from the cache.
    public var cacheExpect: Int?
    /// What reading from the cache saved, for the priced metered records.
    public var savedUsd: Double?
    /// The mean time to the first token.
    public var ttftMs: Int?
    /// Output tokens per second of writing.
    public var outTps: Double?
    /// Turns, counted where a session's turn number changes; the base of "per turn".
    public var turns: Int?
    /// Requests whose route does not report cache writes: their cache writes are unknown.
    public var cacheWriteUnreported: Int?

    public init() {}

    enum CodingKeys: String, CodingKey {
        case requests
        case retries
        case usage
        case wallMs = "wall_ms"
        case costUsd = "cost_usd"
        case apiEquivUsd = "api_equiv_usd"
        case unpriced
        case approx
        case partial
        case costNowUsd = "cost_now_usd"
        case apiEquivNowUsd = "api_equiv_now_usd"
        case unpricedNow = "unpriced_now"
        case cacheExpect = "cache_expect"
        case savedUsd = "saved_usd"
        case ttftMs = "ttft_ms"
        case outTps = "out_tps"
        case turns
        case cacheWriteUnreported = "cache_write_unreported"
    }
}

/// A group the chart is stacked by: one of the five largest of the range, or the rest
/// (`key` `other`).
public struct SeriesGroup: Codable, Hashable, Sendable {
    /// `provider/model`, a project's folder, a kind; `other` for the rest.
    public var key: String
    /// For people: the model id, the project's name, `Sub-agent`; `Other`.
    public var label: String
    /// Over the whole range.
    public var totals: UsageTotals

    public init(key: String, label: String, totals: UsageTotals = UsageTotals()) {
        self.key = key
        self.label = label
        self.totals = totals
    }

    enum CodingKeys: String, CodingKey { case key, label }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(String.self, forKey: .key)
        label = try c.decode(String.self, forKey: .label)
        totals = try UsageTotals(from: decoder)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(key, forKey: .key)
        try c.encode(label, forKey: .label)
        try totals.encode(to: encoder)
    }
}

/// The requests of a range that missed the cache for one reason (the Cache health card).
public struct CacheMissRow: Codable, Hashable, Sendable {
    public var reason: CacheMiss
    public var requests: Int
    /// The prompt tokens read again at the full price.
    public var tokens: Int
    /// What reading them again cost, for the priced metered records.
    public var costUsd: Double?

    public init(reason: CacheMiss, requests: Int, tokens: Int, costUsd: Double? = nil) {
        self.reason = reason
        self.requests = requests
        self.tokens = tokens
        self.costUsd = costUsd
    }

    enum CodingKeys: String, CodingKey {
        case reason, requests, tokens
        case costUsd = "cost_usd"
    }
}

/// The totals of one billing class.
public struct BillingTotals: Codable, Hashable, Sendable {
    public var billing: Billing
    public var totals: UsageTotals

    public init(billing: Billing, totals: UsageTotals = UsageTotals()) {
        self.billing = billing
        self.totals = totals
    }

    enum CodingKeys: String, CodingKey { case billing }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        billing = try c.decode(Billing.self, forKey: .billing)
        totals = try UsageTotals(from: decoder)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(billing, forKey: .billing)
        try totals.encode(to: encoder)
    }
}

/// One row of `usage.summary`'s table.
public struct UsageRow: Codable, Hashable, Sendable {
    public var key: String
    /// For people: a model id, a project's name, `Mon 23 Nov`, a session's title.
    public var label: String
    public var provider: String?
    public var billing: Billing?
    public var project: String?
    public var projectId: ProjectID?
    public var models: [String]?
    public var lastMs: Int?
    /// `session` rows: whether "Open session" works.
    public var hasLog: Bool?
    public var totals: UsageTotals

    public init(key: String, label: String, totals: UsageTotals = UsageTotals()) {
        self.key = key
        self.label = label
        self.totals = totals
    }

    enum CodingKeys: String, CodingKey {
        case key
        case label
        case provider
        case billing
        case project
        case projectId = "project_id"
        case models
        case lastMs = "last_ms"
        case hasLog = "has_log"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(String.self, forKey: .key)
        label = try c.decode(String.self, forKey: .label)
        provider = try c.decodeIfPresent(String.self, forKey: .provider)
        billing = try c.decodeIfPresent(Billing.self, forKey: .billing)
        project = try c.decodeIfPresent(String.self, forKey: .project)
        projectId = try c.decodeIfPresent(ProjectID.self, forKey: .projectId)
        models = try c.decodeIfPresent([String].self, forKey: .models)
        lastMs = try c.decodeIfPresent(Int.self, forKey: .lastMs)
        hasLog = try c.decodeIfPresent(Bool.self, forKey: .hasLog)
        totals = try UsageTotals(from: decoder)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(key, forKey: .key)
        try c.encode(label, forKey: .label)
        try c.encodeIfPresent(provider, forKey: .provider)
        try c.encodeIfPresent(billing, forKey: .billing)
        try c.encodeIfPresent(project, forKey: .project)
        try c.encodeIfPresent(projectId, forKey: .projectId)
        try c.encodeIfPresent(models, forKey: .models)
        try c.encodeIfPresent(lastMs, forKey: .lastMs)
        try c.encodeIfPresent(hasLog, forKey: .hasLog)
        try totals.encode(to: encoder)
    }
}

/// One bar of the chart.
public struct UsagePoint: Codable, Hashable, Sendable {
    /// `2026-11-29T09`, `2026-11-23`, `2026-W48` or `2026-11`.
    public var key: String
    public var totals: UsageTotals
    /// When stacked: the bar's totals split by `UsageSummary.seriesGroups`, in that order.
    public var groups: [UsageTotals]

    public init(key: String, totals: UsageTotals = UsageTotals(), groups: [UsageTotals] = []) {
        self.key = key
        self.totals = totals
        self.groups = groups
    }

    enum CodingKeys: String, CodingKey { case key, groups }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        key = try c.decode(String.self, forKey: .key)
        groups = try c.decodeIfPresent([UsageTotals].self, forKey: .groups) ?? []
        totals = try UsageTotals(from: decoder)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(key, forKey: .key)
        if !groups.isEmpty { try c.encode(groups, forKey: .groups) }
        try totals.encode(to: encoder)
    }
}

/// The price book's own facts, for "prices as of <date>".
public struct PricesInfo: Codable, Hashable, Sendable {
    public var version: String
    public var currency: String
    public var asOf: String?
    /// The day a fetched table was saved; `nil` while the shipped one is in use.
    public var updated: String?

    public init(version: String, currency: String = "USD", asOf: String? = nil) {
        self.version = version
        self.currency = currency
        self.asOf = asOf
    }

    enum CodingKeys: String, CodingKey {
        case version
        case currency
        case asOf = "as_of"
        case updated
    }
}

/// `usage.summary`'s result.
public struct UsageSummary: Codable, Hashable, Sendable {
    public var from: String
    public var to: String
    public var group: UsageGroup
    public var seriesUnit: SeriesUnit
    /// Older sessions were read in; until then they are not counted.
    public var imported: Bool
    public var prices: PricesInfo
    public var total: UsageTotals
    public var billing: [BillingTotals]
    public var rows: [UsageRow]
    public var moreRows: Int?
    public var series: [UsagePoint]
    public var skipped: Int?
    /// When stacked: the groups each point's `groups` follows, largest first, `other` last.
    public var seriesGroups: [SeriesGroup]
    /// The range's cache misses by reason, most tokens first.
    public var cacheMisses: [CacheMissRow]

    public init(from: String, to: String, prices: PricesInfo) {
        self.from = from
        self.to = to
        group = .model
        seriesUnit = .day
        imported = false
        self.prices = prices
        total = UsageTotals()
        billing = []
        rows = []
        series = []
        seriesGroups = []
        cacheMisses = []
    }

    enum CodingKeys: String, CodingKey {
        case from
        case to
        case group
        case seriesUnit = "series_unit"
        case imported
        case prices
        case total
        case billing
        case rows
        case moreRows = "more_rows"
        case series
        case skipped
        case seriesGroups = "series_groups"
        case cacheMisses = "cache_misses"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        from = try c.decode(String.self, forKey: .from)
        to = try c.decode(String.self, forKey: .to)
        group = try c.decode(UsageGroup.self, forKey: .group)
        seriesUnit = try c.decode(SeriesUnit.self, forKey: .seriesUnit)
        imported = try c.decode(Bool.self, forKey: .imported)
        prices = try c.decode(PricesInfo.self, forKey: .prices)
        total = try c.decode(UsageTotals.self, forKey: .total)
        billing = try c.decode([BillingTotals].self, forKey: .billing)
        rows = try c.decode([UsageRow].self, forKey: .rows)
        moreRows = try c.decodeIfPresent(Int.self, forKey: .moreRows)
        series = try c.decode([UsagePoint].self, forKey: .series)
        skipped = try c.decodeIfPresent(Int.self, forKey: .skipped)
        seriesGroups = try c.decodeIfPresent([SeriesGroup].self, forKey: .seriesGroups) ?? []
        cacheMisses = try c.decodeIfPresent([CacheMissRow].self, forKey: .cacheMisses) ?? []
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(from, forKey: .from)
        try c.encode(to, forKey: .to)
        try c.encode(group, forKey: .group)
        try c.encode(seriesUnit, forKey: .seriesUnit)
        try c.encode(imported, forKey: .imported)
        try c.encode(prices, forKey: .prices)
        try c.encode(total, forKey: .total)
        try c.encode(billing, forKey: .billing)
        try c.encode(rows, forKey: .rows)
        try c.encodeIfPresent(moreRows, forKey: .moreRows)
        try c.encode(series, forKey: .series)
        try c.encodeIfPresent(skipped, forKey: .skipped)
        if !seriesGroups.isEmpty { try c.encode(seriesGroups, forKey: .seriesGroups) }
        if !cacheMisses.isEmpty { try c.encode(cacheMisses, forKey: .cacheMisses) }
    }
}

/// `usage.records`' params: one session's requests (or a range's), newest first.
public struct UsageRecordsQuery: Codable, Hashable, Sendable {
    public var session: SessionID?
    public var from: String?
    public var to: String?
    public var project: String?
    public var provider: String?
    public var model: String?
    public var kind: UsageKind?
    /// The `next` of the page before.
    public var before: String?
    public var limit: Int

    public init(session: SessionID? = nil, before: String? = nil, limit: Int = 100) {
        self.session = session
        self.before = before
        self.limit = limit
    }
}

/// `usage.records`' result.
public struct UsagePage: Codable, Hashable, Sendable {
    public var records: [UsageRecord]
    /// There are older records.
    public var more: Bool
    public var next: String?
    /// With a `session` filter: that session's row.
    public var session: UsageRow?

    public init(records: [UsageRecord] = [], more: Bool = false) {
        self.records = records
        self.more = more
    }
}

/// `usage.export`'s params.
public struct UsageExportParams: Codable, Hashable, Sendable {
    public var query: UsageQuery
    public var what: ExportWhat
    public var format: ExportFormat
    public var path: String

    public init(query: UsageQuery, what: ExportWhat, format: ExportFormat, path: String) {
        self.query = query
        self.what = what
        self.format = format
        self.path = path
    }
}

/// `usage.export`'s result.
public struct UsageExported: Codable, Hashable, Sendable {
    public var path: String
    public var rows: Int
    public var bytes: Int

    public init(path: String, rows: Int, bytes: Int) {
        self.path = path
        self.rows = rows
        self.bytes = bytes
    }
}

/// One row of the price book.
public struct PriceRow: Codable, Hashable, Sendable {
    /// A provider type, or in config.toml a provider's own name.
    public var provider: String
    /// An exact id, or a prefix ending in `*`.
    public var model: String
    public var origin: PriceOrigin
    /// The price page.
    public var source: String?
    public var rate: Rate

    public init(provider: String, model: String, origin: PriceOrigin, rate: Rate) {
        self.provider = provider
        self.model = model
        self.origin = origin
        self.rate = rate
    }
}

/// `usage.prices`' result.
public struct PriceList: Codable, Hashable, Sendable {
    public var version: String
    public var currency: String
    public var asOf: String?
    public var updated: String?
    /// In lookup order: the user's, fetched, shipped.
    public var prices: [PriceRow]
    /// Why each ignored user row is ignored.
    public var problems: [String]
    /// "Check for latest prices" can run (the build has a prices address).
    public var canUpdate: Bool

    public init(version: String, currency: String = "USD") {
        self.version = version
        self.currency = currency
        prices = []
        problems = []
        canUpdate = false
    }

    enum CodingKeys: String, CodingKey {
        case version
        case currency
        case asOf = "as_of"
        case updated
        case prices
        case problems
        case canUpdate = "can_update"
    }
}

/// `usage.update_prices`' result: what the newer table changed.
public struct PricesUpdated: Codable, Hashable, Sendable {
    public var asOf: String
    public var changed: Int
    public var added: Int
    public var removed: Int

    public init(asOf: String, changed: Int = 0, added: Int = 0, removed: Int = 0) {
        self.asOf = asOf
        self.changed = changed
        self.added = added
        self.removed = removed
    }

    enum CodingKeys: String, CodingKey {
        case asOf = "as_of"
        case changed
        case added
        case removed
    }
}

/// What a `usage_import` job read.
public struct UsageImportResult: Codable, Hashable, Sendable {
    public var logs: Int
    public var records: Int
    /// Of `records`, how many were rebuilt from turn totals.
    public var approx: Int

    public init(logs: Int = 0, records: Int = 0, approx: Int = 0) {
        self.logs = logs
        self.records = records
        self.approx = approx
    }
}
