import LowModels
import LowProtocol
import SwiftUI

/// The sidebar's foot (ui-spec 6.1.1, D2-19, plan-frontier 5.4): a `border_subtle` line
/// above, padding 8, 2 between rows. The local model row, shown while a server runs or
/// loads or when the default model is local, opens the model manager on the Library, and
/// has a Stop button while the model runs or loads; while it loads its second line is the
/// load sequence's. While downloads are under way, one transfers row with a ring and a
/// count ("2 downloads · 62 %") opens a tray of their rows, so watching a download needs
/// no route change. Then one 32 pt row of three labelled icon buttons, Models, Usage and
/// Settings, their chords in their tooltips; below 240 pt wide, icons only.
/// (Package S7.)
///
/// The foot reads the models to choose (`models.list`) and the jobs; it never asks for the
/// model overview, which reads every model file.
///
/// Given the `AppModel`, the foot follows the model manager's jobs and servers and its rows
/// change the route. Given only a `JobsModel` it shows that model's state, and the rows
/// that would open the model manager do nothing: the shell passes the app.
public struct SidebarFooter: View {
    let jobs: JobsModel
    let app: AppModel?
    @State private var narrow = false
    @State private var trayOpen = false
    @Environment(\.look) private var look
    @Environment(\.openSettings) private var openSettings

    /// The foot of the app's sidebar.
    public init(model: AppModel) {
        jobs = model.models.jobs
        app = model
    }

    /// The foot of a `JobsModel`, without a way to the model manager.
    public init(model: JobsModel) {
        jobs = model
        app = nil
    }

    /// Below this width the navigation row shows icons only.
    public static let labelsFrom: CGFloat = 240

    public var body: some View {
        let foot = jobs.foot
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            if let local = foot.local {
                LocalModelRow(
                    local: local, stop: stop(local),
                    since: jobs.modelChoices.loadingSince[local.name]
                ) { open(.library) }
            }
            if let transfers = foot.transfers {
                TransfersRow(transfers: transfers, isOpen: $trayOpen)
                    .popover(isPresented: $trayOpen, arrowEdge: .trailing) {
                        TransfersTray(transfers: transfers, jobs: jobs) {
                            trayOpen = false
                            open(.activity)
                        }
                        .look(look)
                    }
            }
            HStack(spacing: Tokens.Space.sp2) {
                FootNavButton(
                    A11y.localModels, label: FootNavButton.modelsLabel, icon: .chip,
                    isSelected: app?.route == .models, iconOnly: narrow
                ) { open(nil) }
                // No keycaps at rest in the sidebar: the chords are in the tooltips (2.2, 5.8).
                FootNavButton(
                    A11y.usage, icon: .usage, shortcut: .usage, isSelected: app?.route == .usage,
                    iconOnly: narrow
                ) { app?.openUsage() }
                FootNavButton(
                    A11y.settings, icon: .settings, shortcut: .settings, iconOnly: narrow
                ) { openSettings() }
            }
        }
        .padding(Tokens.Space.sp8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: Bool.self) {
            $0.size.width < SidebarFooter.labelsFrom
        } action: {
            narrow = $0
        }
        .overlay(alignment: .top) { CardDivider() }
        .task { await jobs.loadJobsIfNeeded() }
    }

    private func open(_ tab: ModelsModel.Tab?) {
        if let app { SidebarFooter.open(tab, in: app) }
    }

    /// The row's Stop, with the app: it asks first when sessions use the model.
    private func stop(_ local: JobsModel.Foot.Local) -> (() -> Void)? {
        guard let app, local.canStop else { return nil }
        return { Task { await app.requestStopModel(local.name) } }
    }

    /// Opens the model manager, on `tab` or on the view it showed last.
    static func open(_ tab: ModelsModel.Tab?, in app: AppModel) {
        if let tab { app.models.tab = tab }
        app.route = .models
    }
}

/// One of the foot's navigation buttons (D2-19): 32 high, a third of the row, the icon and
/// the label in `small` at weight 500, `text_muted`; hovered `text`; the open route's on
/// the `selected` layer in `text_strong`. Its name for assistive technology is the
/// navigation row's ("Local models"), its tooltip the name and the chord.
struct FootNavButton: View {
    let name: String
    let label: String
    let icon: Icon
    let shortcut: KeyAction?
    let isSelected: Bool
    let iconOnly: Bool
    let action: () -> Void
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    /// The short label of "Local models".
    static let modelsLabel = "Models"
    /// The row's height.
    static let height: CGFloat = 32

    init(
        _ name: String, label: String? = nil, icon: Icon, shortcut: KeyAction? = nil,
        isSelected: Bool = false, iconOnly: Bool = false, action: @escaping () -> Void
    ) {
        self.name = name
        self.label = label ?? name
        self.icon = icon
        self.shortcut = shortcut
        self.isSelected = isSelected
        self.iconOnly = iconOnly
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Interactive(isSelected: isSelected) { state in
                HStack(spacing: Tokens.Space.sp6) {
                    LowIcon(icon)
                    if !iconOnly {
                        Text(label).lowFont(.small, weight: .medium).lineLimit(1)
                    }
                }
                .foregroundStyle(look.color(NavRow.foreground(state: state)))
                .frame(maxWidth: .infinity)
                .frame(height: look.scaled(FootNavButton.height))
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .help(NavRow.tooltip(name, shortcut: shortcut.map { keymap.chord($0) } ?? nil))
        .accessibility(NavRow.descriptor(name, isSelected: isSelected))
    }
}

/// The transfers row: a progress ring, "2 downloads · 62 %" in `small` `text_muted`,
/// indented like the model row's text; a click opens the tray.
struct TransfersRow: View {
    let transfers: JobsModel.Foot.Transfers
    @Binding var isOpen: Bool
    @Environment(\.look) private var look

    var body: some View {
        Button {
            isOpen.toggle()
        } label: {
            Interactive(isSelected: isOpen) { state in
                HStack(spacing: Tokens.Space.sp8) {
                    ProgressRing(transfers.count, value: transfers.fraction, diameter: 14)
                        .accessibilityHidden(true)
                    Text(transfers.line)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Tokens.Space.sp8)
                .frame(height: look.size.row)
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter { isOpen.toggle() }
        .accessibility(ModelsOutline.transfersRow(transfers))
    }
}

/// The tray of the transfers row: each download under way with its line and thin bar, then
/// "Show in Activity".
struct TransfersTray: View {
    let transfers: JobsModel.Foot.Transfers
    let jobs: JobsModel
    let showActivity: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            ForEach(transfers.downloads) { download in
                FootDownloadRow(download: download, action: showActivity)
            }
            CardDivider().padding(.vertical, Tokens.Space.sp4)
            LowButton(
                TransfersTray.showActivityWords, variant: .ghost, size: .small, action: showActivity
            )
        }
        .padding(Tokens.Space.sp8)
        .frame(width: Tokens.Layout.sidebarDefault)
        .background(look.color(.overlay))
    }

    static let showActivityWords = "Show in Activity"
}

/// The local model row: the `chip` icon, the model's name in `ui_medium` and a second line
/// in `small`: `text_muted`, or `warning` when llama.cpp is missing.
struct LocalModelRow: View {
    let local: JobsModel.Foot.Local
    /// The Stop button at the right, while the model runs or loads.
    var stop: (() -> Void)?
    /// When the load started, for the load sequence's time so far.
    var since: Date?
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        row
            .overlay(alignment: .trailing) {
                if let stop {
                    IconButton(.stop, name: A11y.stopModel, size: .small, action: stop)
                        .padding(.trailing, Tokens.Space.sp4)
                }
            }
    }

    private var row: some View {
        Button(action: action) {
            Interactive { state in
                HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                    LowIcon(.chip)
                        .foregroundStyle(look.color(.textMuted))
                        .padding(.top, Tokens.Stroke.hairline)
                    VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                        Text(local.name)
                            .lowFont(.uiMedium)
                            .foregroundStyle(look.color(.text))
                            .lineLimit(1)
                        if let load = local.load {
                            LocalLoadLine(load: load, since: since)
                        } else {
                            Text(local.line)
                                .lowFont(.small)
                                .foregroundStyle(look.color(tone))
                                .lineLimit(1)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.vertical, Tokens.Space.sp6)
                .padding(.leading, Tokens.Space.sp8)
                // Room for the Stop button.
                .padding(.trailing, stop == nil ? Tokens.Space.sp8 : Tokens.Space.sp32)
                .help("\(local.name)\n\(local.line)")
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(ModelsOutline.localModel(local))
    }

    private var tone: ColorRole {
        switch local.tone {
        case .muted: .textMuted
        case .warning: .warning
        case .error: .error
        }
    }
}

/// The local model row's second line while it loads: the time left, or the stage's word and
/// the time so far, then the stage bar (the load sequence of 5.10, without the model's
/// name, which the row has).
struct LocalLoadLine: View {
    let load: LoadProgress
    let since: Date?
    @Environment(\.look) private var look

    /// "Loading · about 9 s left", "Loading · reading the model · 3 s".
    nonisolated static func words(_ load: LoadProgress, elapsed: TimeInterval) -> String {
        let line = LoadSequence.line(
            model: "", stage: load.stage, etaMs: load.etaMs, elapsed: elapsed)
        return "Loading" + line.dropFirst("Loading ".count)
    }

    var body: some View {
        if let since {
            TimelineView(.periodic(from: since, by: 1)) { context in
                content(elapsed: context.date.timeIntervalSince(since))
            }
        } else {
            content(elapsed: 0)
        }
    }

    private func content(elapsed: TimeInterval) -> some View {
        VStack(alignment: .leading, spacing: Tokens.Size.fixed.loadLabelGap) {
            Text(LocalLoadLine.words(load, elapsed: elapsed))
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
            StageBar(fills: LoadSequence.segments(stage: load.stage, progress: load.progress))
        }
    }
}

/// A download under way: the model's name and "62 % · 4 min" in `small` `text_muted`, and
/// a thin progress bar, indented to the model row's text.
struct FootDownloadRow: View {
    let download: JobsModel.Download
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(download.name)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Text(download.footLine)
                            .lineLimit(1)
                            .layoutPriority(1)
                    }
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    if let fraction = download.fraction {
                        ProgressBar(
                            ModelsOutline.progressName(download), value: fraction, thin: true)
                    }
                }
                .padding(.top, Tokens.Space.sp4)
                .padding(.bottom, Tokens.Space.sp8)
                .padding(.trailing, Tokens.Space.sp8)
                .padding(.leading, FootDownloadRow.indent(look))
                .help("\(download.file)\n\(download.facts)")
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(ModelsOutline.footDownload(download))
    }

    /// Under the model row's name: its padding, the icon and the gap after it.
    static func indent(_ look: Look) -> CGFloat {
        Tokens.Space.sp8 + look.fixed.icon + Tokens.Space.sp8
    }
}
