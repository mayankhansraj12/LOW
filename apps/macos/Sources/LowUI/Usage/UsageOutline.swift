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
    public static let chart = "Chart"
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

        add(0, "group", totals)
        for cell in model.cells { add(1, "text", cell.label) }
        let lines = model.classLines
        for line in lines { add(1, "text", line.label) }
        if lines.contains(where: { $0.kind == .noPrice }), model.priceSnippet != nil {
            add(1, "button", UsageWords.addPrice)
        }
        if lines.contains(where: { $0.kind == .plan }) { add(1, "link", UsageWords.seeLimits) }

        add(0, "radio-group", chart)
        for m in UsageModel.Metric.allCases { add(1, "radio", m.label) }
        add(0, "image", model.chartName)

        for f in UsageModel.Filter.allCases { add(0, "menu-button", model.pickerLabel(f)) }
        add(0, "toggle", UsageWords.currentPrices)
        add(0, "button", UsageWords.refresh)
        add(0, "button", UsageWords.export)

        add(0, "radio-group", groupBy)
        for g in UsageModel.groups { add(1, "radio", UsageWords.group(g)) }
        add(0, "table", table)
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
        out.append(Line(depth: 0, role: "table", name: table))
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
