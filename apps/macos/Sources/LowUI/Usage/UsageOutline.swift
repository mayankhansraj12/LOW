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
    /// The drill-down's list of requests.
    public static let requests = "Requests"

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

        // The tiles, the one selector of the chart's metric; then "Not in the total", a
        // line per class that has usage.
        for tile in model.tiles { add(0, "button", tile.label) }
        let lines = model.classLines
        if !lines.isEmpty { add(0, "group", UsageWords.notInTheTotal) }
        for line in lines {
            add(1, "text", line.label)
            if line.kind == .plan { add(1, "button", UsageWords.seeLimits) }
            if line.kind == .noPrice, model.priceSnippet != nil {
                add(1, "button", UsageWords.addPrice)
            }
        }

        // The chart.
        add(0, "radio-group", stackBy)
        for s in UsageModel.Stack.allCases { add(1, "radio", s.label) }
        add(0, "image", model.chartName)
        let legend = model.legendShown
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
        out.append(Line(depth: 0, role: "list", name: requests))
        for r in model.records {
            out.append(Line(depth: 1, role: "row", name: UsageRequestWords.name(r)))
        }
        if model.hasEarlier {
            out.append(Line(depth: 1, role: "button", name: UsageWords.showEarlier))
        }
        return out
    }
}
