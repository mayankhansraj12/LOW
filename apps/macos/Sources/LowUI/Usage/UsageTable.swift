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
/// are exact, with their thousands marked; the cache-hit share is a column of its own.
/// Columns go as the page narrows: Per request, Time, Hit, Cached, then Requests, then
/// Input and Output become Tokens.
struct UsageTable: View {
    let model: UsageModel
    @State private var width: CGFloat = 880
    @Environment(\.look) private var look

    struct Columns {
        var requests = true
        var time = true
        var merged = false
        var cached = true
        var hit = true
        var perRequest = true

        init(width: CGFloat) {
            perRequest = width >= 860
            time = width >= 780
            hit = width >= 640
            cached = width >= 600
            requests = width >= 540
            merged = width < 460
        }

        static let requestsW: CGFloat = 64
        static let tokensW: CGFloat = 88
        static let hitW: CGFloat = 44
        static let timeW: CGFloat = 72
        static let perW: CGFloat = 72
        static let costW: CGFloat = 112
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
            sortButton("Name", .name).frame(maxWidth: .infinity, alignment: .leading)
            if c.requests {
                sortButton("Requests", .requests).frame(
                    width: Columns.requestsW, alignment: .trailing)
            }
            if c.merged {
                sortButton("Tokens", .input).frame(width: Columns.tokensW, alignment: .trailing)
            } else {
                sortButton("Input", .input).frame(width: Columns.tokensW, alignment: .trailing)
                if c.cached {
                    sortButton("Cached", .cached).frame(
                        width: Columns.tokensW, alignment: .trailing)
                }
                sortButton("Output", .output).frame(width: Columns.tokensW, alignment: .trailing)
            }
            if c.hit { sortButton("Hit", .hit).frame(width: Columns.hitW, alignment: .trailing) }
            if c.time {
                sortButton("Time", .time).frame(width: Columns.timeW, alignment: .trailing)
            }
            if c.perRequest {
                sortButton("Per request", .perRequest).frame(
                    width: Columns.perW, alignment: .trailing)
            }
            sortButton("Cost", .cost).frame(width: Columns.costW, alignment: .trailing)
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
        .help(UsageWords.columnHelp(title))
        .accessibilityHidden(true)
    }
}

/// One row: the class icon, the name with "Approximate" when it holds rebuilt records,
/// then the numbers, exactly. Its tooltip has input and output with their parts. A click
/// sets the filter, the range or opens the drill-down.
struct UsageRowView: View {
    let model: UsageModel
    let row: UsageRow
    let columns: UsageTable.Columns
    @State private var hovered = false
    @Environment(\.look) private var look

    var body: some View {
        let t = row.totals
        let unreported = (t.partial ?? 0) > 0 && t.partial == t.requests
        let cost = model.cost(row)
        let input = UsageWords.read(t.usage)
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
                if columns.requests {
                    number(UsageWords.count(t.requests), UsageTable.Columns.requestsW)
                }
                if columns.merged {
                    number(
                        unreported
                            ? UsageWords.notReported : UsageWords.count(input + t.usage.output),
                        UsageTable.Columns.tokensW)
                } else {
                    number(
                        unreported ? UsageWords.notReported : UsageWords.count(input),
                        UsageTable.Columns.tokensW)
                    if columns.cached {
                        number(
                            unreported ? "" : UsageWords.count(t.usage.cacheRead),
                            UsageTable.Columns.tokensW)
                    }
                    number(
                        unreported ? UsageWords.notReported : UsageWords.count(t.usage.output),
                        UsageTable.Columns.tokensW)
                }
                if columns.hit {
                    number(
                        UsageWords.cachedPercent(t.usage).map { "\($0) %" } ?? "",
                        UsageTable.Columns.hitW)
                }
                if columns.time {
                    number(UsageWords.time(ms: t.wallMs), UsageTable.Columns.timeW)
                }
                if columns.perRequest {
                    number(UsageWords.perRequest(t), UsageTable.Columns.perW)
                }
                HStack(spacing: Tokens.Space.sp4) {
                    Spacer(minLength: 0)
                    Text(cost.cell).foregroundStyle(look.color(.text))
                    if let recorded = cost.recorded {
                        Text(recorded).foregroundStyle(look.color(.textMuted))
                    }
                }
                .lowFont(.small, tabular: true)
                .lineLimit(1)
                .frame(width: UsageTable.Columns.costW, alignment: .trailing)
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .frame(height: look.size.row)
            .background(hovered ? look.layer(.hover) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(UsageWords.rowDetail(t, cost: cost.long))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(row.label))
        .accessibilityValue(Text(UsageWords.rowSpoken(t, cost: cost.long)))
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
/// waterfall, then one row a request with its breakdown (input, cached, output,
/// reasoning, time, time to first token, speed, cost), 100 a page with "Show earlier".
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
                .accessibilityLabel(UsageOutline.table)
            }
        }
    }

    private func totals(_ t: UsageTotals, billing: Billing?) -> String {
        [
            UsageWords.requests(t.requests),
            UsageWords.inputDetail(t.usage),
            UsageWords.outputDetail(t.usage),
            UsageWords.time(ms: t.wallMs),
            UsageWords.costCell(t, billing: billing).long,
        ].joined(separator: " · ")
    }

    /// The breakdown's columns: their titles and widths.
    static let columns: [(title: String, width: CGFloat)] = [
        ("Input", 64), ("Cached", 64), ("Hit", 40), ("Output", 52), ("Reasoning", 64),
        ("Time", 48), ("First token", 64), ("Speed", 64), ("Cost", 64),
    ]

    private var requestHead: some View {
        HStack(spacing: Tokens.Space.sp8) {
            Text("At").frame(width: 40, alignment: .leading)
            Text("Request").frame(maxWidth: .infinity, alignment: .leading)
            ForEach(Self.columns, id: \.title) { c in
                Text(c.title).lineLimit(1).frame(width: c.width, alignment: .trailing)
            }
        }
        .lowFont(.smallStrong)
        .foregroundStyle(look.color(.textMuted))
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.size.row)
        .accessibilityHidden(true)
    }

    private func request(_ r: UsageRecord) -> some View {
        let cells = UsageRequestWords.breakdown(r)
        return HStack(spacing: Tokens.Space.sp8) {
            Text(UsageRequestWords.clock(r.atMs))
                .foregroundStyle(look.color(.textMuted))
                .frame(width: 40, alignment: .leading)
            HStack(spacing: Tokens.Space.sp6) {
                Chip(
                    UsageWords.kind(r.kind, turn: r.kind == .turn ? r.turn : nil),
                    variant: r.kind == .turn ? .neutral : .quiet)
                Text(r.served ?? r.model)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if r.approx {
                    Chip(UsageWords.approximate, variant: .quiet).help(UsageWords.approximateTip)
                }
                if let miss = r.cacheMiss {
                    LowIcon(.alert, size: .small)
                        .foregroundStyle(look.color(.warning))
                        .help("Missed the cache: \(UsageWords.missReason(miss))")
                }
                if r.retries > 0 {
                    Text("\(r.retries) retried").foregroundStyle(look.color(.textMuted))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            ForEach(Array(zip(Self.columns, cells).enumerated()), id: \.offset) { _, pair in
                Text(pair.1).lineLimit(1).minimumScaleFactor(0.8)
                    .frame(width: pair.0.width, alignment: .trailing)
            }
        }
        .lowFont(.small, tabular: true)
        .foregroundStyle(look.color(.text))
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.size.row)
        .help(UsageWaterfall.tip(r))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(UsageRequestWords.name(r)))
        .accessibilityValue(Text(UsageRequestWords.spoken(r)))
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

extension UsageRequestWords {
    /// A request's local time: "14:30".
    static func clock(_ atMs: Int) -> String {
        let date = Date(timeIntervalSince1970: Double(atMs) / 1000)
        let c = Calendar.current.dateComponents([.hour, .minute], from: date)
        let m = c.minute ?? 0
        return "\(c.hour ?? 0):" + (m < 10 ? "0\(m)" : "\(m)")
    }
}
