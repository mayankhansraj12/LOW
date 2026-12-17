import LowModels
import LowProtocol
import SwiftUI

/// Activity (plan-frontier 5.4): a card of rows in time order, newest first: the models
/// loading now (the load sequence and Cancel; a failed start with Try again), downloads
/// (6.5's rows) and Benchmarks. Finished downloads stay until LOW quits or "Clear finished"
/// is pressed. Empty: "No activity yet".
struct ActivityView: View {
    let model: ModelsModel
    let onStartSession: ((String) -> Void)?

    var body: some View {
        let items = model.activity
        if items.isEmpty {
            EmptyState(
                ModelsWords.noActivity, message: ModelsWords.noActivityText, icon: .download
            )
            .padding(.vertical, Tokens.Space.sp64)
        } else {
            Card {
                ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                    if index > 0 { CardDivider() }
                    row(item)
                }
            }
            if model.downloads.contains(where: { $0.state == .finished }) {
                LowButton(ModelsWords.clearFinished, variant: .ghost, size: .small) {
                    model.jobs.clearFinished()
                }
                .frame(maxWidth: .infinity, alignment: .trailing)
            }
        }
    }

    @ViewBuilder private func row(_ item: ModelsModel.ActivityItem) -> some View {
        switch item {
        case .load(let load):
            LoadActivityRow(
                load: load, since: model.jobs.modelChoices.loadingSince[load.id],
                isBusy: model.busy.contains(load.id)
            ) {
                Task {
                    if load.failure == nil {
                        await model.stop(load.id)
                    } else {
                        await model.run(load.id)
                    }
                }
            }
        case .download(let download):
            DownloadRow(
                download: download, isBusy: model.jobs.busy.contains(download.id),
                canStartSession: onStartSession != nil
            ) { action in
                if action == .startSession, let added = download.model {
                    onStartSession?(added)
                } else {
                    Task { await model.jobs.perform(action, on: download.id) }
                }
            }
        case .benchmark(let bench):
            BenchActivityRow(bench: bench)
        }
    }
}

/// A model loading, padding 12: the load sequence, and Cancel in the button column; a
/// failed start: the `error` icon, "Could not load" and the reason, and Try again.
struct LoadActivityRow: View {
    let load: ModelsModel.LoadRow
    let since: Date?
    let isBusy: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp16) {
            Group {
                if let failure = load.failure {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                        Text(load.id)
                            .lowFont(.codeSmall, weight: .medium)
                            .foregroundStyle(look.color(.text))
                        HStack(spacing: Tokens.Space.sp6) {
                            LowIcon(.error, size: .small)
                            Text("\(ModelsWords.couldNotLoad) · \(ModelsFormat.sentence(failure))")
                                .lowFont(.small)
                                .lineLimit(2)
                        }
                        .foregroundStyle(look.color(.error))
                    }
                    .accessibility(ModelsOutline.load(load)[0], grouping: .combine)
                } else {
                    LoadSequence(
                        model: load.id, stage: load.progress.stage,
                        progress: load.progress.progress, etaMs: load.progress.etaMs,
                        started: since)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: Tokens.Space.sp6) {
                LowButton(
                    load.failure == nil
                        ? ModelsModel.Card.Action.cancel.label
                        : ModelsModel.Card.Action.tryAgain.label,
                    variant: load.failure == nil ? .ghost : .secondary, size: .small,
                    isLoading: isBusy, action: action)
            }
            .frame(width: ModelsLayout.downloadActions, alignment: .trailing)
        }
        .padding(Tokens.Space.sp12)
    }
}

/// A Benchmark: the spinner glyph while it measures, `check` when done, the `error` icon
/// when it failed; "Benchmark {model}" in `code_small` at weight 500 and its words.
struct BenchActivityRow: View {
    let bench: ModelsModel.BenchRow
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
            Group {
                switch bench.state {
                case .running: LowGlyph(.spinner).foregroundStyle(look.color(.accent))
                case .done: LowGlyph(.check).foregroundStyle(look.color(.success))
                case .failed: LowIcon(.error, size: .small)
                }
            }
            VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                Text(ModelsWords.benchmark(bench.model))
                    .lowFont(.codeSmall, weight: .medium)
                    .foregroundStyle(look.color(.text))
                Text(bench.words)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(bench.state == .failed ? .error : .textMuted))
                    .lineLimit(2)
            }
            Spacer(minLength: 0)
        }
        .padding(Tokens.Space.sp12)
        .accessibility(ModelsOutline.benchmark(bench), grouping: .combine)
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
/// with the percentage at the right, the progress bar 8 below with the transfer rate as an
/// area behind it (plan-frontier 5.4: the last 60 samples), and the line of facts 6 below
/// it; at the right a column 128 wide with small buttons. 74 high with a bar, 60 without
/// (the facts then sit 4 under the file).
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
                    ZStack(alignment: .bottom) {
                        if download.state == .downloading, download.rates.count >= 2 {
                            RateArea(download.rates)
                                .frame(height: Tokens.Space.sp16)
                                .padding(.bottom, Tokens.Size.fixed.progress / 2)
                        }
                        ProgressBar(
                            ModelsOutline.progressName(download), value: fraction,
                            state: progressState, thin: download.state == .downloading
                        )
                    }
                    .padding(.top, download.state == .downloading ? 0 : Tokens.Space.sp8)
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
