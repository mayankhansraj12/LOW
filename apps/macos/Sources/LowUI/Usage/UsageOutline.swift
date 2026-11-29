import LowModels
import LowProtocol

/// The Usage page as assistive technology reads it (ui-spec 6.13, 12.4), in reading order:
/// what `tests/fixtures/ui/outline-usage.txt` lists after the sidebar. The page's views
/// draw their names from the same words, so this and the page cannot drift apart.
public enum UsageOutline {
    public typealias Line = ParityOutline.Line

    /// The names the page gives its parts.
    public static let range = "Range"
    public static let totals = "Totals"
    public static let chart = A11y.chart
    public static let stackBy = A11y.stackBy
    public static let legend = A11y.legend
    public static let groupBy = "Group by"
    public static let table = "Usage"

    /// The page from its head down. `sidebar`: the shell's sidebar state, when the head
    /// has its toggle.
    @MainActor public static func lines(_ model: UsageModel, sidebar: Bool?) -> [Line] {
        var out: [Line] = []
        func add(_ depth: Int, _ role: String, _ name: String) {
            out.append(Line(depth: depth, role: role, name: name))
        }
        if sidebar != nil { add(0, "toggle", A11y.sidebar) }
        add(0, "heading", UsageWords.title)
        add(0, "radio-group", range)
        for r in UsageModel.ranges { add(1, "radio", UsageWords.range(r)) }
        if model.canExport { add(0, "button", UsageWords.export) }

        if model.session != nil { return out + drillDown(model) }
        if model.isEmpty {
            add(0, "text", UsageWords.empty)
            return out
        }
        guard model.summary != nil else {
            if case .failed = model.phase {
                add(0, "alert", UsageWords.failed)
                add(0, "button", UsageWords.tryAgain)
            }
            return out
        }
        if let words = model.importWords {
            add(0, "status", words)
            add(0, "button", UsageWords.cancel)
        }
        if let notice = model.notice { add(0, notice.isError ? "alert" : "status", notice.text) }

        // The tiles, then a line per class that has usage.
        for tile in model.tiles { add(0, "button", tile.label) }
        for line in model.classLines {
            add(0, "text", line.label)
            if line.kind == .plan { add(0, "button", UsageWords.seeLimits) }
            if line.kind == .noPrice, model.priceSnippet != nil {
                add(0, "button", UsageWords.addPrice)
            }
        }

        // The chart.
        add(0, "radio-group", chart)
        for m in UsageModel.Metric.allCases { add(1, "radio", m.label) }
        add(0, "radio-group", stackBy)
        for s in UsageModel.Stack.allCases { add(1, "radio", s.label) }
        add(0, "image", model.chartName)
        let legend = model.chartSeries.legend
        if legend.count > 1 {
            add(0, "list", Self.legend)
            for seg in legend { add(1, "toggle", seg.label) }
        }

        let rows = model.whereRows
        if !rows.isEmpty {
            add(0, "list", A11y.whereItWent)
            for row in rows { add(1, "button", row.label) }
        }
        if model.calendar != nil { add(0, "image", A11y.whenYouWork) }
        if model.cacheHealth != nil {
            add(0, "group", A11y.cacheHealth)
            add(1, "button", UsageWords.whatIsThis)
        }

        for f in UsageModel.Filter.allCases { add(0, "menu-button", model.pickerLabel(f)) }
        add(0, "toggle", UsageWords.currentPrices)
        add(0, "button", UsageWords.refresh)

        add(0, "radio-group", groupBy)
        for g in UsageModel.groups { add(1, "radio", UsageWords.group(g)) }
        add(0, "list", table)
        for row in model.visibleRows { add(1, "row", row.label) }
        if model.hiddenRows > 0 { add(1, "button", ShowMoreRow.label(model.hiddenRows)) }

        add(0, "button", UsageWords.prices)
        add(0, "button", UsageWords.openFolder)
        return out
    }

    /// The session drill-down: the back row, the session's buttons and its requests.
    @MainActor static func drillDown(_ model: UsageModel) -> [Line] {
        var out = [Line(depth: 0, role: "button", name: UsageWords.back)]
        if let row = model.sessionRow {
            out.append(Line(depth: 0, role: "heading", name: row.label))
        }
        out.append(Line(depth: 0, role: "button", name: UsageWords.openSession))
        out.append(Line(depth: 0, role: "button", name: UsageWords.copyResume))
        if !model.records.isEmpty {
            out.append(Line(depth: 0, role: "image", name: A11y.requestsOfThisSession))
        }
        out.append(Line(depth: 0, role: "list", name: table))
        for r in model.records {
            out.append(Line(depth: 1, role: "row", name: UsageRequestWords.name(r)))
        }
        if model.hasEarlier {
            out.append(Line(depth: 1, role: "button", name: UsageWords.showEarlier))
        }
        return out
    }
}

/// How one request of the drill-down reads.
public enum UsageRequestWords {
    /// "Turn 4 · claude-opus-5-5".
    public static func name(_ r: UsageRecord) -> String {
        "\(UsageWords.kind(r.kind, turn: r.kind == .turn ? r.turn : nil)) · \(r.served ?? r.model)"
    }

    /// A request's breakdown, exactly: input, cached, hit, output, reasoning, time, time to
    /// first token, speed, cost. Tokens the provider did not report are a dash (the row's
    /// spoken value and tooltip say "not reported").
    public static func breakdown(_ r: UsageRecord) -> [String] {
        let u = r.usage
        let none = r.partial && u.input + u.cacheRead + u.cacheWrite + u.output == 0
        let input = UsageWords.read(u)
        return [
            none ? "–" : UsageWords.count(input),
            none ? "" : UsageWords.count(u.cacheRead),
            none ? "" : UsageWords.cachedPercent(u).map { "\($0) %" } ?? "",
            r.partial && u.output == 0 ? "–" : UsageWords.count(u.output),
            (u.reasoning ?? 0) > 0 ? UsageWords.count(u.reasoning ?? 0) : "",
            InspectorWords.took(ms: r.wallMs),
            r.ttftMs.map { InspectorWords.took(ms: $0) } ?? "",
            speed(r).map(StatusFormat.speed) ?? "",
            cost(r),
        ]
    }

    /// Output tokens a second after the first token, when it can be told.
    public static func speed(_ r: UsageRecord) -> Double? {
        let writing = r.wallMs - (r.ttftMs ?? 0)
        guard r.usage.output > 0, writing > 0, r.ttftMs != nil else { return nil }
        return Double(r.usage.output) / (Double(writing) / 1000)
    }

    /// A request as assistive technology reads it: "50,100 input tokens, 48,000 cached, 412
    /// output tokens, 8.4 s, first token 0.9 s, $0.027".
    public static func spoken(_ r: UsageRecord) -> String {
        let u = r.usage
        if r.partial, u.output == 0 {
            return "tokens not reported, \(InspectorWords.took(ms: r.wallMs)), \(cost(r))"
        }
        var parts = ["\(UsageWords.count(UsageWords.read(u))) input tokens"]
        if u.cacheRead > 0 { parts.append("\(UsageWords.count(u.cacheRead)) cached") }
        parts.append("\(UsageWords.count(u.output)) output tokens")
        if let reasoning = u.reasoning, reasoning > 0 {
            parts.append("\(UsageWords.count(reasoning)) reasoning")
        }
        parts.append(InspectorWords.took(ms: r.wallMs))
        if let ttft = r.ttftMs { parts.append("first token \(InspectorWords.took(ms: ttft))") }
        if let miss = r.cacheMiss {
            parts.append("missed the cache: \(UsageWords.missReason(miss))")
        }
        parts.append(cost(r))
        return parts.joined(separator: ", ")
    }

    /// "1.2K · 48K cached · 900 to cache", or "not reported".
    public static func read(_ r: UsageRecord) -> String {
        let u = r.usage
        if r.partial, u.input + u.cacheRead + u.cacheWrite + u.output == 0 {
            return UsageWords.notReported
        }
        var parts = [UsageWords.tokens(u.input)]
        if u.cacheRead > 0 { parts.append("\(UsageWords.tokens(u.cacheRead)) cached") }
        if u.cacheWrite > 0 { parts.append("\(UsageWords.tokens(u.cacheWrite)) to cache") }
        return parts.joined(separator: " · ")
    }

    /// "412", "1.2K (300 reasoning)".
    public static func written(_ r: UsageRecord) -> String {
        if r.partial, r.usage.output == 0 { return UsageWords.notReported }
        var text = UsageWords.tokens(r.usage.output)
        if let reasoning = r.usage.reasoning, reasoning > 0 {
            text += " (\(UsageWords.tokens(reasoning)) reasoning)"
        }
        return text
    }

    /// "8.4 s · first token 0.9 s".
    public static func took(_ r: UsageRecord) -> String {
        var text = InspectorWords.took(ms: r.wallMs)
        if let ttft = r.ttftMs { text += " · first token \(InspectorWords.took(ms: ttft))" }
        return text
    }

    public static func cost(_ r: UsageRecord) -> String {
        UsageWords.costCell(
            billing: r.billing, cost: r.costUsd, unpriced: r.unpriced ? 1 : nil,
            apiEquiv: r.apiEquivUsd
        ).cell
    }
}
