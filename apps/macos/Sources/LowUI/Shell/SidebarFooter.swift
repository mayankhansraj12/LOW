import LowModels
import LowProtocol
import SwiftUI

/// The sidebar's foot (ui-spec 6.1.1): a `border_subtle` line above, padding 8, 2 between
/// rows. The local model row, shown while a server runs or loads or when the default model
/// is local, opens the model manager on Running, and has a Stop button while the model runs
/// or loads; a row for each of the first two downloads under way (then "1 more download")
/// opens it on Downloads; then the navigation rows "Local models", "Usage" and "Settings",
/// their chords in their tooltips rather than in keycaps at rest.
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

    public var body: some View {
        let foot = jobs.foot
        VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
            if let local = foot.local {
                LocalModelRow(local: local, stop: stop(local)) { open(.running) }
            }
            ForEach(foot.downloads) { download in
                FootDownloadRow(download: download) { open(.downloads) }
            }
            if let more = foot.moreLine {
                FootTextRow(text: more) { open(.downloads) }
            }
            NavRow(A11y.localModels, icon: .chip, isSelected: app?.route == .models) {
                open(nil)
            }
            // No keycaps at rest in the sidebar: the chords are in the tooltips (2.2, 5.8).
            NavRow(A11y.usage, icon: .usage, isSelected: app?.route == .usage) {
                app?.openUsage()
            }
            .lowHelp(A11y.usage, shortcut: .usage)
            NavRow(A11y.settings, icon: .settings) {
                openSettings()
            }
            .lowHelp(A11y.settings, shortcut: .settings)
        }
        .padding(Tokens.Space.sp8)
        .frame(maxWidth: .infinity, alignment: .leading)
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

/// The local model row: the `chip` icon, the model's name in `ui_medium` and a second line
/// in `small`: `text_muted`, or `warning` when llama.cpp is missing.
struct LocalModelRow: View {
    let local: JobsModel.Foot.Local
    /// The Stop button at the right, while the model runs or loads.
    var stop: (() -> Void)?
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
                        Text(local.line)
                            .lowFont(.small)
                            .foregroundStyle(look.color(tone))
                            .lineLimit(1)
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

/// "1 more download", in `small` `text_muted`, indented like a download row.
struct FootTextRow: View {
    let text: String
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                Text(text)
                    .lowFont(.small)
                    .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.leading, FootDownloadRow.indent(look))
                    .padding(.trailing, Tokens.Space.sp8)
                    .frame(height: look.size.row)
                    .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(A11yDescriptor(.button, text))
    }
}
