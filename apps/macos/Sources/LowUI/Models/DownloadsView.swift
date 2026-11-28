import LowModels
import LowProtocol
import SwiftUI

/// Downloads (6.5): a card of download rows, newest first; finished rows stay until LOW
/// quits or "Clear finished" is pressed. Empty: "No downloads".
struct DownloadsView: View {
    let model: ModelsModel
    let onStartSession: ((String) -> Void)?

    var body: some View {
        let downloads = model.downloads
        if downloads.isEmpty {
            EmptyState(
                ModelsWords.noDownloads, message: ModelsWords.noDownloadsText, icon: .download
            )
            .padding(.vertical, Tokens.Space.sp64)
        } else {
            DownloadList(downloads: downloads, jobs: model.jobs, onStartSession: onStartSession)
            if downloads.contains(where: { $0.state == .finished }) {
                LowButton(ModelsWords.clearFinished, variant: .ghost, size: .small) {
                    model.jobs.clearFinished()
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }
}

/// Download rows in a card, separated by `border_subtle` lines.
struct DownloadList: View {
    let downloads: [JobsModel.Download]
    let jobs: JobsModel
    let onStartSession: ((String) -> Void)?

    var body: some View {
        Card {
            ForEach(Array(downloads.enumerated()), id: \.element.id) { index, download in
                if index > 0 { CardDivider() }
                DownloadRow(
                    download: download, isBusy: jobs.busy.contains(download.id),
                    canStartSession: onStartSession != nil
                ) { action in
                    if action == .startSession, let model = download.model {
                        onStartSession?(model)
                    } else {
                        Task { await jobs.perform(action, on: download.id) }
                    }
                }
            }
        }
    }
}

/// A download row (6.5), padding 12: at the left the file in `code_small` at weight 500
/// with the percentage at the right, the progress bar 8 below and the line of facts 6
/// below it; at the right a column 128 wide with small buttons. 74 high with a bar, 60
/// without (the facts then sit 4 under the file).
struct DownloadRow: View {
    let download: JobsModel.Download
    let isBusy: Bool
    let canStartSession: Bool
    let perform: (JobsModel.Download.Action) -> Void
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp16) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp12) {
                    Text(download.file)
                        .lowFont(.codeSmall, weight: .medium)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .help(download.file)
                    if let percent = download.percent {
                        Text(percent)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                    }
                }
                .lineBox(.small)
                .accessibilityHidden(true)
                if let fraction = download.fraction {
                    ProgressBar(
                        ModelsOutline.progressName(download), value: fraction,
                        state: progressState
                    )
                    .padding(.top, Tokens.Space.sp8)
                    .padding(.bottom, Tokens.Space.sp6)
                }
                facts
                    .padding(.top, download.fraction == nil ? Tokens.Space.sp4 : 0)
                    .accessibilityHidden(true)
            }
            .accessibility(ModelsOutline.downloadRow(download), grouping: .contain)
            HStack(spacing: Tokens.Space.sp6) {
                ForEach(actions, id: \.self) { action in
                    button(action)
                }
            }
            .frame(width: ModelsLayout.downloadActions, alignment: .trailing)
        }
        .padding(Tokens.Space.sp12)
    }

    private var actions: [JobsModel.Download.Action] {
        download.actions.filter { $0 != .startSession || canStartSession }
    }

    private var progressState: ProgressState {
        switch download.state {
        case .paused: .paused
        case .failed: .failed
        case .starting, .downloading, .verifying, .finished: .running
        }
    }

    /// The line of facts, with the state's mark: the spinner glyph while the size is not
    /// known and while checking, the `error` icon when failed, `check` when finished.
    private var facts: some View {
        HStack(spacing: Tokens.Space.sp6) {
            switch download.state {
            case .starting, .verifying:
                LowGlyph(.spinner).foregroundStyle(look.color(.accent))
            case .failed:
                LowIcon(.error, size: .small)
            case .finished:
                LowGlyph(.check).foregroundStyle(look.color(.success))
            case .downloading, .paused:
                EmptyView()
            }
            Text(download.facts)
                .lowFont(.small, tabular: true)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(look.color(download.state == .failed ? .error : .textMuted))
        .frame(minHeight: look.lineHeight(.small))
    }

    @ViewBuilder private func button(_ action: JobsModel.Download.Action) -> some View {
        switch action {
        case .pause, .resume, .retry:
            LowButton(action.label, size: .small, isLoading: isBusy) { perform(action) }
        case .cancel, .remove, .startSession:
            LowButton(action.label, variant: .ghost, size: .small) { perform(action) }
                .disabled(isBusy)
        }
    }
}
