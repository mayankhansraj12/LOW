import LowModels
import LowProtocol
import SwiftUI

/// The four pickers (5.5), "Current prices", Refresh and "Export…".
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
            LowButton(UsageWords.export, size: .small) { UsageExport.run(model) }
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

/// The table: the grouping, a sortable head and one row a group, 200 at a time. Columns
/// go as the page narrows: Time, then Requests, then Read and Written become Tokens.
struct UsageTable: View {
    let model: UsageModel
    @State private var width: CGFloat = 880
    @Environment(\.look) private var look

    struct Columns {
        var requests = true
        var time = true
        var merged = false

        init(width: CGFloat) {
            time = width >= 620
            requests = width >= 540
            merged = width < 460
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
        HStack(spacing: Tokens.Space.sp12) {
            sortButton("Name", .name).frame(maxWidth: .infinity, alignment: .leading)
            if c.requests {
                sortButton("Requests", .requests).frame(width: 72, alignment: .trailing)
            }
            if c.merged {
                sortButton("Tokens", .read).frame(width: 96, alignment: .trailing)
            } else {
                sortButton("Read", .read).frame(width: 64, alignment: .trailing)
                sortButton("Written", .written).frame(width: 64, alignment: .trailing)
            }
            if c.time { sortButton("Time", .time).frame(width: 72, alignment: .trailing) }
            sortButton("Cost", .cost).frame(width: 120, alignment: .trailing)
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
                Text(title)
                if on { LowIcon(model.sortAscending ? .arrowUp : .arrowDown, size: .small) }
            }
            .lowFont(.smallStrong)
            .foregroundStyle(look.color(on ? .text : .textMuted))
        }
        .buttonStyle(.plain)
        .accessibilityHidden(true)
    }
}

/// One row: the class icon, the name with "Approximate" when it holds rebuilt records,
/// then the numbers. A click sets the filter, the range or opens the drill-down.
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
        Button {
            model.choose(row)
        } label: {
            HStack(spacing: Tokens.Space.sp12) {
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
                if columns.requests { number(UsageWords.count(t.requests), 72) }
                if columns.merged {
                    number(
                        unreported
                            ? UsageWords.notReported
                            : UsageWords.tokens(UsageWords.read(t.usage) + t.usage.output), 96)
                } else {
                    number(
                        unreported
                            ? UsageWords.notReported : UsageWords.tokens(UsageWords.read(t.usage)),
                        64)
                    number(
                        unreported ? UsageWords.notReported : UsageWords.tokens(t.usage.output), 64)
                }
                if columns.time { number(UsageWords.time(ms: t.wallMs), 72) }
                HStack(spacing: Tokens.Space.sp4) {
                    Spacer(minLength: 0)
                    Text(cost.cell).foregroundStyle(look.color(.text))
                    if let recorded = cost.recorded {
                        Text(recorded).foregroundStyle(look.color(.textMuted))
                    }
                }
                .lowFont(.small, tabular: true)
                .lineLimit(1)
                .frame(width: 120, alignment: .trailing)
                .help(cost.long)
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .frame(height: look.size.row)
            .background(hovered ? look.layer(.hover) : .clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(row.label))
        .accessibilityValue(
            Text(
                "\(UsageWords.count(t.requests)) requests, \(UsageWords.tokens(UsageWords.read(t.usage))) read, "
                    + "\(UsageWords.tokens(t.usage.output)) written, \(cost.long)")
        )
        .accessibilityAddTraits(.isButton)
    }

    private func number(_ text: String, _ width: CGFloat) -> some View {
        Text(text)
            .lowFont(.small, tabular: true)
            .foregroundStyle(look.color(.text))
            .lineLimit(1)
            .frame(width: width, alignment: .trailing)
    }
}

/// A session's drill-down, in place: "‹ Usage", the session, its totals and buttons, then
/// one row a request, 100 a page with "Show earlier".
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
            if case .failed(let why) = model.recordsPhase {
                Banner(
                    why, kind: .error,
                    actions: [BannerAction(UsageWords.tryAgain) { model.refresh() }])
            }
            Card {
                LazyVStack(alignment: .leading, spacing: 0) {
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
            "\(UsageWords.count(t.requests)) requests",
            "\(UsageWords.tokens(UsageWords.read(t.usage))) read",
            "\(UsageWords.tokens(t.usage.output)) written",
            UsageWords.time(ms: t.wallMs),
            UsageWords.costCell(t, billing: billing).long,
        ].joined(separator: " · ")
    }

    private func request(_ r: UsageRecord) -> some View {
        HStack(spacing: Tokens.Space.sp12) {
            Text(UsageRequestWords.clock(r.atMs))
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .frame(width: 44, alignment: .leading)
            Chip(
                UsageWords.kind(r.kind, turn: r.kind == .turn ? r.turn : nil),
                variant: r.kind == .turn ? .neutral : .quiet)
            Text(r.served ?? r.model)
                .lowFont(.small)
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)
            if r.approx {
                Chip(UsageWords.approximate, variant: .quiet).help(UsageWords.approximateTip)
            }
            Text(UsageRequestWords.read(r)).frame(width: 180, alignment: .trailing)
            Text(UsageRequestWords.written(r)).frame(width: 110, alignment: .trailing)
            Text(UsageRequestWords.took(r)).frame(width: 140, alignment: .trailing)
            Text(r.retries > 0 ? "\(r.retries) retried" : "").frame(width: 56, alignment: .trailing)
            Text(UsageRequestWords.cost(r)).frame(width: 80, alignment: .trailing)
        }
        .lowFont(.small, tabular: true)
        .foregroundStyle(look.color(.text))
        .lineLimit(1)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.size.row)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(UsageRequestWords.name(r)))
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
