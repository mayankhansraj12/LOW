import AppKit
import LowModels
import LowProtocol
import SwiftUI

private struct OpenUsageKey: EnvironmentKey {
    static let defaultValue: (@MainActor (String?) -> Void)? = nil
}

extension EnvironmentValues {
    /// Opens the Usage page with `/usage`'s argument (`session`: the drill-down of the
    /// session on screen). The window sets it; the inspector's "Open in Usage" uses it.
    public var openUsage: (@MainActor (String?) -> Void)? {
        get { self[OpenUsageKey.self] }
        set { self[OpenUsageKey.self] = newValue }
    }
}

/// The Usage screen, the `usage` route (ui-spec 6.13): a column of at most 880 with the
/// import banner, the tiles, the chart, Where it went (and When you work for Year and All),
/// Cache health, the filters, the table and the foot; or a session's drill-down in place.
/// Its head is the window's toolbar (D13): the shell's sidebar toggle, "Usage"
/// (`PageTitle`), and at the trailing edge the range and "Export…" (`UsageHeadControls`).
/// Esc closes the drill-down, then undoes a narrowing, then leaves the page through
/// `onExit`.
///
/// Cheap by rule: no timers, no implicit animation; each chart is one `Canvas` whose
/// geometry is kept until what it shows or its width changes. The bars' entrance is the
/// one animation, and it ends.
struct UsageView: View {
    let model: UsageModel
    let onExit: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        @Bindable var model = model
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(look.color(.background))
            .accessibilityElement(children: .contain)
            .accessibilityLabel(A11y.usage)
            .onAppear { model.appeared() }
            .onDisappear { model.disappeared() }
            .onExitCommand {
                if model.session != nil {
                    model.closeDrillDown()
                } else if !model.undoNarrow() {
                    onExit()
                }
            }
            .lowSheet(isPresented: $model.pricesOpen) { UsagePricesSheet(model: model) }
            .transaction { if !$0[UsageGrowKey.self] { $0.animation = nil } }
    }

    @ViewBuilder private var content: some View {
        if model.session != nil {
            ScrollView {
                UsageDrillDown(model: model)
                    .padding(Tokens.Space.sp24)
                    .frame(maxWidth: Tokens.Layout.pageColumn, alignment: .leading)
                    .frame(maxWidth: .infinity)
            }
        } else if model.isEmpty {
            EmptyState(UsageWords.empty, message: UsageWords.emptyMessage, icon: .usage)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if model.summary == nil {
            UsageWaiting(model: model)
        } else {
            ScrollView {
                UsagePage(model: model)
                    .padding(Tokens.Space.sp24)
                    .frame(maxWidth: Tokens.Layout.pageColumn, alignment: .leading)
                    .frame(maxWidth: .infinity)
            }
        }
    }
}

/// Before the first summary: skeleton rows after 150 ms ("Loading" in low-memory mode),
/// or what went wrong with "Try again".
struct UsageWaiting: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            if case .failed = model.phase {
                Spacer()
                HStack {
                    Spacer()
                    VStack(spacing: Tokens.Space.sp8) {
                        Text(UsageWords.failed)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.text))
                            .accessibilityAddTraits(.isStaticText)
                        LowButton(UsageWords.tryAgain) { model.refresh() }
                    }
                    Spacer()
                }
                Spacer()
            } else if look.lowMemory {
                Text(UsageWords.loading)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .padding(Tokens.Space.sp24)
                Spacer()
            } else {
                Card(padded: true) { Skeleton(lines: 3) }
                    .padding(Tokens.Space.sp24)
                    .frame(maxWidth: Tokens.Layout.pageColumn, alignment: .leading)
                    .frame(maxWidth: .infinity)
                Spacer()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

/// The page's head on its own, `header` high: the sidebar toggle when given, "Usage" in
/// `subheading`, and the range and "Export…" at the right. In the window the toolbar holds
/// these parts instead (`HeaderLead`, `HeaderTrail`).
struct UsageHead: View {
    let model: UsageModel
    var sidebar: Binding<Bool>?
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            if let sidebar { SidebarToggle(isOn: sidebar) }
            PageTitle(text: UsageWords.title)
            Spacer(minLength: Tokens.Space.sp12)
            UsageHeadControls(model: model)
        }
        .padding(.horizontal, Tokens.Space.sp16)
        .frame(height: look.size.header)
        .overlay(alignment: .bottom) { CardDivider() }
    }
}

/// The range and "Export…": the trailing part of the page's head.
struct UsageHeadControls: View {
    let model: UsageModel

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            Segmented(
                UsageOutline.range,
                selection: Binding(
                    get: { model.rangeShown ?? .unknown }, set: { model.setRange($0) }),
                segments: UsageModel.ranges.map { Segment($0, UsageWords.range($0)) })
            if model.canExport {
                LowButton(UsageWords.export, size: .small) { UsageExport.run(model) }
            }
        }
    }
}

/// The page's column, top to bottom.
struct UsagePage: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp16) {
            if let words = model.importWords {
                VStack(alignment: .leading, spacing: 0) {
                    Banner(
                        words, kind: .neutral,
                        actions: [BannerAction(UsageWords.cancel) { model.cancelImport() }])
                    ProgressBar(words, value: model.importProgress, thin: true)
                }
                .clipShape(RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous))
            }
            if case .failed(let why) = model.phase {
                Banner(
                    "\(UsageWords.failed) \(why)", kind: .error,
                    actions: [BannerAction(UsageWords.tryAgain) { model.refresh() }]
                )
                .clipShape(
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous))
            }
            if let notice = model.notice {
                Banner(
                    notice.text, kind: notice.isError ? .error : .neutral,
                    onClose: { model.dismissNotice() }
                )
                .clipShape(
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous))
            }
            UsageTotalsCard(model: model)
            UsageChartCard(model: model)
            UsageInsights(model: model)
            if let health = model.cacheHealth { UsageCacheCard(health: health) }
            UsageFilters(model: model)
            UsageTable(model: model)
            UsageFoot(model: model)
        }
    }
}

/// The foot: the words on estimates, "Prices…" and "Open folder".
struct UsageFoot: View {
    let model: UsageModel
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp12) {
            Text(model.foot)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: Tokens.Space.sp8)
            LowButton(UsageWords.prices, variant: .ghost, size: .small) { model.openPrices() }
            LowButton(UsageWords.openFolder, variant: .ghost, size: .small) {
                model.openFolder()
            }
        }
    }
}

/// "Export…": the save dialog, then `usage.export`.
@MainActor enum UsageExport {
    static func run(_ model: UsageModel) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = model.exportName
        panel.allowedContentTypes = [.commaSeparatedText, .json]
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        Task { await model.export(to: url.path) }
    }
}
