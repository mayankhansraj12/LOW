import LowModels
import LowProtocol
import SwiftUI

/// The four pickers (5.5), "Current prices" and Refresh ("Export…" is in the page head).
struct UsageFilters: View {
    let model: UsageModel

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            ForEach(UsageModel.Filter.allCases, id: \.self) { f in
                LowPicker(
                    model.pickerLabel(f), name: model.pickerLabel(f), kind: .inline,
                    menu: menu(f))
            }
            Spacer(minLength: Tokens.Space.sp8)
            LowToggle(
                UsageWords.currentPrices,
                isOn: Binding(get: { model.reprice }, set: { model.setReprice($0) }))
            IconButton(.refresh, name: UsageWords.refresh) { model.refresh() }
        }
    }

    private func menu(_ f: UsageModel.Filter) -> [MenuEntry] {
        let current = model.filters[f]
        var out: [MenuEntry] = [
            .item(MenuItem(f.all, isCurrent: current == nil) { model.setFilter(f, nil) })
        ]
        let choices = model.choices(f)
        if !choices.isEmpty { out.append(.separator) }
        for c in choices {
            out.append(
                .item(
                    MenuItem(c.label, isCurrent: current == c.value, id: c.value) {
                        model.setFilter(f, c.value)
                    }))
        }
        return out
    }
}

/// The table: the grouping, a sortable head and one row a group, 200 at a time. Numbers
/// are exact, with their thousands marked; Cached is the share of the input that was
/// cached. The columns and every cell are `UsageWords.tableColumns` and `rowCells`
/// (`low_view::usage`). Columns go as the page narrows: Time, then Requests, then Input and
/// Output become Tokens.
struct UsageTable: View {
    let model: UsageModel
    @State private var width: CGFloat = 880
    @Environment(\.look) private var look

    struct Columns {
        var requests = true
        var time = true
        var merged = false

        init(width: CGFloat) {
            time = width >= 700
            requests = width >= 600
            merged = width < 520
        }

        static let requestsW: CGFloat = 64
        static let tokensW: CGFloat = 88
        static let mergedW: CGFloat = 150
        static let cachedW: CGFloat = 56
        static let timeW: CGFloat = 80
        static let costW: CGFloat = 112

        /// The number columns shown, with their sort and width.
        var shown: [(column: UsageModel.Column, title: String, width: CGFloat)] {
            var out: [(UsageModel.Column, String, CGFloat)] = []
            if requests { out.append((.requests, "Requests", Self.requestsW)) }
            if merged {
                out.append((.input, UsageWords.tokensColumn, Self.mergedW))
                out.append((.cached, "Cached", Self.cachedW))
            } else {
                out.append((.input, "Input", Self.tokensW))
                out.append((.cached, "Cached", Self.cachedW))
                out.append((.output, "Output", Self.tokensW))
            }
            if time { out.append((.time, "Time", Self.timeW)) }
            out.append((.cost, "Cost", Self.costW))
            return out
        }
    }

    var body: some View {
        let columns = Columns(width: width)
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            Segmented(
                UsageOutline.groupBy,
                selection: Binding(get: { model.group }, set: { model.setGroup($0) }),
                segments: UsageModel.groups.map { Segment($0, UsageWords.group($0)) })
            Card {
                LazyVStack(alignment: .leading, spacing: 0) {
                    head(columns)
                    CardDivider()
                    ForEach(Array(model.visibleRows.enumerated()), id: \.element.key) { _, row in
                        UsageRowView(model: model, row: row, columns: columns)
                    }
                    if model.hiddenRows > 0 {
                        ShowMoreRow(count: model.hiddenRows) { model.showMore() }
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel(UsageOutline.table)
            }
        }
        .onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            width = $0
        }
    }

    private func head(_ c: Columns) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            sortButton(UsageModel.Column.name.label, .name)
                .frame(maxWidth: .infinity, alignment: .leading)
            ForEach(c.shown, id: \.title) { col in
                sortButton(col.title, col.column).frame(width: col.width, alignment: .trailing)
            }
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.size.row)
    }

    private func sortButton(_ title: String, _ column: UsageModel.Column) -> some View {
        let on = model.sortColumn == column
        return Button {
            model.sort(by: column)
        } label: {
            HStack(spacing: Tokens.Space.sp2) {
                Text(title).lineLimit(1)
                if on { LowIcon(model.sortAscending ? .arrowUp : .arrowDown, size: .small) }
            }
            .lowFont(.smallStrong)
            .foregroundStyle(look.color(on ? .text : .textMuted))
        }
        .buttonStyle(.plain)
        .help(UsageWords.columnHelp(title) ?? "")
        .accessibilityHidden(true)
    }
}

/// One row: the class icon, the name with "Approximate" when it holds rebuilt records,
/// then the numbers, exactly. Its tooltip lists every figure; assistive technology reads
/// every figure too. A click sets the filter, the range or opens the drill-down.
struct UsageRowView: View {
    let model: UsageModel
    let row: UsageRow
    let columns: UsageTable.Columns
    @State private var hovered = false
    @Environment(\.look) private var look

    var body: some View {
        let t = row.totals
        let reprice = model.reprice
        let cells = UsageWords.rowCells(
            t, billing: row.billing, reprice: reprice, merged: columns.merged)
        Button {
            model.choose(row)
        } label: {
            HStack(spacing: Tokens.Space.sp8) {
                HStack(spacing: Tokens.Space.sp6) {
                    LowIcon(row.billing == .local ? .chip : .cloud, size: .small)
                        .foregroundStyle(look.color(.textMuted))
                    Text(row.label)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if (t.approx ?? 0) > 0 {
                        Chip(UsageWords.approximate, variant: .quiet)
                            .help(UsageWords.approximateTip)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                ForEach(columns.shown, id: \.title) { col in
                    if let cell = cells.first(where: { $0.column == col.title }) {
                        if col.column == .cost {
                            HStack(spacing: Tokens.Space.sp4) {
                                Spacer(minLength: 0)
                                Text(cell.text).foregroundStyle(look.color(.text))
                                if let recorded = cell.recorded {
                                    Text(recorded).foregroundStyle(look.color(.textMuted))
                                }
                            }
                            .lowFont(.small, tabular: true)
                            .lineLimit(1)
                            .frame(width: col.width, alignment: .trailing)
                        } else {
                            number(cell.text, col.width)
                        }
                    }
                }
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .frame(height: look.size.row)
            .background(hovered ? look.layer(.hover) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(UsageWords.detailLines(t, billing: row.billing, now: reprice))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(row.label))
        .accessibilityValue(Text(UsageWords.rowSpoken(t, billing: row.billing, reprice: reprice)))
        .accessibilityAddTraits(.isButton)
    }

    private func number(_ text: String, _ width: CGFloat) -> some View {
        Text(text)
            .lowFont(.small, tabular: true)
            .foregroundStyle(look.color(.text))
            .lineLimit(1)
            .minimumScaleFactor(0.85)
            .frame(width: width, alignment: .trailing)
    }
}

/// A session's drill-down, in place: "‹ Usage", the session, its totals and buttons, the
/// waterfall, then one row a request in `UsageWords.requestColumns` (time, kind, model,
/// input, cached, output, reasoning, took, first token, speed, retries, cost), 100 a page
/// with "Show earlier".
struct UsageDrillDown: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            LowButton(UsageWords.back, variant: .ghost, size: .small) { model.closeDrillDown() }
            if let row = model.sessionRow {
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    Text(row.label)
                        .lowFont(.heading)
                        .foregroundStyle(look.color(.textStrong))
                        .accessibilityAddTraits(.isHeader)
                    let facts = [
                        row.project.map { ($0 as NSString).lastPathComponent },
                        row.models?.joined(separator: ", "),
                    ].compactMap { $0 }
                    if !facts.isEmpty {
                        Text(facts.joined(separator: " · "))
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                    }
                    Text(totals(row.totals, billing: row.billing))
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(.text))
                        .textSelection(.enabled)
                }
            }
            HStack(spacing: Tokens.Space.sp8) {
                LowButton(UsageWords.openSession, size: .small) { model.openLoggedSession() }
                    .disabled(!model.canOpenSession)
                    .help(model.sessionRow?.hasLog == false ? UsageWords.logGone : "")
                LowButton(UsageWords.copyResume, variant: .ghost, size: .small) {
                    model.copyResumeCommand()
                }
            }
            if !model.records.isEmpty { UsageWaterfallCard(records: model.records) }
            if case .failed(let why) = model.recordsPhase {
                Banner(
                    why, kind: .error,
                    actions: [BannerAction(UsageWords.tryAgain) { model.refresh() }])
            }
            Card {
                LazyVStack(alignment: .leading, spacing: 0) {
                    requestHead
                    CardDivider()
                    ForEach(Array(model.records.enumerated()), id: \.offset) { _, r in
                        request(r)
                        CardDivider()
                    }
                    if model.hasEarlier {
                        LowButton(UsageWords.showEarlier, variant: .ghost, size: .small) {
                            model.showEarlier()
                        }
                        .padding(Tokens.Space.sp8)
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel(UsageOutline.requests)
            }
        }
    }

    private func totals(_ t: UsageTotals, billing: Billing?) -> String {
        UsageWords.sessionTotals(t, billing: billing)
    }

    /// The widths of `UsageWords.requestColumns`, in order; 0: the model, which takes what
    /// is left.
    static let widths: [CGFloat] = [40, 76, 0, 60, 96, 52, 64, 48, 64, 64, 48, 64]

    private var requestHead: some View {
        HStack(spacing: Tokens.Space.sp8) {
            ForEach(Array(zip(UsageWords.requestColumns, Self.widths).enumerated()), id: \.offset) {
                _, c in
                if c.1 == 0 {
                    Text(c.0).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    Text(c.0).lineLimit(1)
                        .frame(
                            width: c.1,
                            alignment: c.0 == "Time" || c.0 == "Kind" ? .leading : .trailing)
                }
            }
        }
        .lowFont(.smallStrong)
        .foregroundStyle(look.color(.textMuted))
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.size.row)
        .accessibilityHidden(true)
    }

    private func request(_ r: UsageRecord) -> some View {
        let offset = TimeZone.current.secondsFromGMT(
            for: Date(timeIntervalSince1970: Double(r.atMs) / 1000))
        let cells = UsageRequestWords.cells(r, utcOffset: offset)
        return HStack(spacing: Tokens.Space.sp8) {
            Text(cells[0])
                .foregroundStyle(look.color(.textMuted))
                .frame(width: Self.widths[0], alignment: .leading)
            Chip(cells[1], variant: r.kind == .turn ? .neutral : .quiet)
                .frame(width: Self.widths[1], alignment: .leading)
            HStack(spacing: Tokens.Space.sp6) {
                Text(cells[2])
                    .lineLimit(1)
                    .truncationMode(.middle)
                if r.approx {
                    Chip(UsageWords.approximate, variant: .quiet).help(UsageWords.approximateTip)
                }
                if r.missedCache {
                    LowIcon(.alert, size: .small)
                        .foregroundStyle(look.color(.warning))
                        .help("Missed the cache: \(UsageWords.missReason(r.cacheMiss ?? .unknown))")
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            ForEach(3..<cells.count, id: \.self) { i in
                Text(cells[i]).lineLimit(1).minimumScaleFactor(0.8)
                    .frame(width: Self.widths[i], alignment: .trailing)
            }
        }
        .lowFont(.small, tabular: true)
        .foregroundStyle(look.color(.text))
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.size.row)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(UsageRequestWords.name(r)))
        .accessibilityValue(Text(UsageRequestWords.spoken(r, utcOffset: offset)))
    }
}

/// "Prices…": the resolved table, the problems of your rows, and "Check for latest
/// prices" (disabled while this build has no prices address).
struct UsagePricesSheet: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        DialogShell("Prices", message: model.pricesHead) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                ForEach(model.prices?.problems ?? [], id: \.self) { problem in
                    Text(problem).lowFont(.small).foregroundStyle(look.color(.error))
                }
                if case .failed(let why) = model.pricesPhase {
                    Text(why).lowFont(.small).foregroundStyle(look.color(.error))
                }
                ScrollView {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                        ForEach(Array((model.prices?.prices ?? []).enumerated()), id: \.offset) {
                            _, row in priceRow(row)
                        }
                    }
                }
                .frame(maxHeight: 280)
                if let note = model.pricesNote {
                    Text(note).lowFont(.small).foregroundStyle(look.color(.text))
                }
                if !model.canCheckPrices, model.prices != nil {
                    Text(UsageWords.notConfigured)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                }
            }
        } actions: {
            LowButton(UsageWords.checkPrices, isLoading: model.checkingPrices) {
                Task { await model.checkPrices() }
            }
            .disabled(!model.canCheckPrices)
            .help(model.canCheckPrices ? "" : UsageWords.notConfigured)
            LowButton(UsageWords.close, variant: .primary) { model.pricesOpen = false }
                .keyboardShortcut(.defaultAction)
        }
    }

    private func priceRow(_ row: PriceRow) -> some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            HStack(spacing: Tokens.Space.sp6) {
                Text("\(row.provider)/\(row.model)").lowFont(.small).foregroundStyle(
                    look.color(.text))
                Chip(UsageWords.origin(row.origin), variant: .quiet)
                Spacer(minLength: 0)
                Text(UsageWords.price(row.rate))
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
            }
            if let source = row.source {
                Text(source).lowFont(.micro).foregroundStyle(look.color(.textMuted)).lineLimit(1)
            }
        }
    }
}
