import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

/// "On this computer" (ui-spec 6.3): a card with this computer and llama.cpp, a card of
/// models as radio rows with their fit, and the download card once one runs.
struct LocalPathView: View {
    let model: OnboardingModel.LocalPath
    let submit: () -> Void
    @State private var locating = false
    /// The models too big for this computer are listed.
    @State private var showBig = false

    static let show = "Show"
    static let hide = "Hide"
    @Environment(\.look) private var look

    static let looking = "Looking at this computer"
    static let other = "Other: a Hugging Face repository or a .gguf file"
    /// The Other row's button: the file chooser, then the file is added.
    static let chooseFile = "Choose a file…"

    /// "Choose a file…" can be pressed: always, but while the file it picked is added.
    static func canChooseFile(_ model: OnboardingModel.LocalPath) -> Bool { !model.adding }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            machineCard
            modelsCard
            if let download = model.download, download.phase != .cancelled {
                DownloadCard(download: download) { action in
                    Task { await model.perform(action) }
                }
            }
            if let error = model.error {
                ErrorLine(text: error)
            }
        }
        .fileImporter(isPresented: $locating, allowedContentTypes: [.unixExecutable, .item]) {
            result in
            if case .success(let url) = result {
                Task { await model.locate(url.path) }
            }
        }
    }

    // MARK: This computer

    private var machineCard: some View {
        Card {
            switch model.phase {
            case .idle, .looking:
                ListRow {
                    Spinner()
                    Text(LocalPathView.looking)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                }
                CardDivider()
                ListRow { Skeleton(lines: 1) }
            case .failed(let message):
                ListRow {
                    LowIcon(.error).foregroundStyle(look.color(.error))
                    Text(message)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.text))
                        .frame(maxWidth: .infinity, alignment: .leading)
                    checkAgain
                }
            case .ready:
                ListRow {
                    LowIcon(.chip).foregroundStyle(look.color(.textMuted))
                    Text(model.machineSummary ?? "")
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.text))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                serverRow
            }
        }
    }

    @ViewBuilder private var serverRow: some View {
        switch model.server {
        case .found(let path):
            CardDivider()
            ListRow {
                LowGlyph(.check)
                    .foregroundStyle(look.color(.success))
                    .frame(width: look.fixed.icon)
                HStack(spacing: Tokens.Space.sp8) {
                    Text("llama.cpp found").lowFont(.ui).foregroundStyle(look.color(.text))
                    Text(path)
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(path)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                checkAgain
            }
        case .missing:
            missingServer
        case nil:
            EmptyView()
        }
    }

    /// llama.cpp missing: the row becomes a warning strip with the three ways forward.
    private var missingServer: some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp8) {
            LowIcon(.alert)
                .foregroundStyle(look.color(.warning))
                .frame(height: look.lineHeight(.ui))
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                Text("llama.cpp was not found.").lowFont(.ui).foregroundStyle(look.color(.text))
                Text("Local models need its llama-server program.")
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                if model.installCommandCopied {
                    HStack(spacing: Tokens.Space.sp6) {
                        Text(OnboardingModel.LocalPath.installCommand)
                            .lowFont(.codeSmall)
                            .foregroundStyle(look.color(.text))
                            .textSelection(.enabled)
                        Text("Copied").lowFont(.small).foregroundStyle(look.color(.textMuted))
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            HStack(spacing: Tokens.Space.sp6) {
                LowButton("How to install", size: .small) { model.copyInstallCommand() }
                LowButton("Locate…", size: .small) { locating = true }
                checkAgain
            }
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(maxWidth: .infinity, minHeight: look.scaled(36), alignment: .leading)
        .background(look.layer(.warningSoft))
        .overlay(alignment: .top) { CardDivider() }
        .accessibility(
            A11yDescriptor(.alert, "llama.cpp was not found."), grouping: .contain)
    }

    private var checkAgain: some View {
        LowButton("Check again", variant: .ghost, size: .small) {
            Task { await model.checkAgain() }
        }
        .disabled(model.phase == .looking)
    }

    // MARK: The models

    private var modelsCard: some View {
        Card {
            switch model.phase {
            case .idle, .looking:
                ListRow { Skeleton(lines: 2) }
            case .failed:
                EmptyView()
            case .ready:
                if let nothing = model.nothingFits {
                    ListRow {
                        Text(nothing)
                            .lowFont(.ui)
                            .foregroundStyle(look.color(.textMuted))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    CardDivider()
                } else {
                    // The models too big for this computer fold into one row (D2-12).
                    let big = model.rows.filter { !$0.isSelectable }
                    ForEach(model.rows.filter { $0.isSelectable || showBig || big.count < 2 }) {
                        row in
                        ModelRow(model: model, row: row)
                        CardDivider()
                    }
                    if big.count >= 2 {
                        ListRow {
                            Text(OnboardingFormat.tooBigRow(big.count))
                                .lowFont(.small)
                                .foregroundStyle(look.color(.textMuted))
                                .frame(maxWidth: .infinity, alignment: .leading)
                            LowButton(
                                showBig ? LocalPathView.hide : LocalPathView.show,
                                variant: .ghost, size: .small
                            ) { showBig.toggle() }
                        }
                        CardDivider()
                    }
                }
                otherRow
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(A11y.model)
    }

    private var otherSelected: Bool {
        model.selection == OnboardingModel.LocalPath.otherID
    }

    @ViewBuilder private var otherRow: some View {
        ListRow(
            isSelected: otherSelected, action: { model.select(OnboardingModel.LocalPath.otherID) }
        ) {
            Radio(isOn: otherSelected)
            Text(LocalPathView.other)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .frame(maxWidth: .infinity, alignment: .leading)
            LowIcon(otherSelected ? .chevronDown : .chevronRight, size: .small)
                .foregroundStyle(look.color(.textMuted))
        }
        .accessibility(
            A11yDescriptor(.radio, LocalPathView.other, state: otherSelected ? .checked : []))
        if otherSelected {
            HStack(spacing: Tokens.Space.sp8) {
                LowField(
                    name: OnboardingNames.otherField,
                    text: Binding(get: { model.other }, set: { model.setOther($0) }),
                    placeholder: "owner/repo", size: .small, onSubmit: submit)
                LowButton(LocalPathView.chooseFile, size: .small, isLoading: model.adding) {
                    // The model manager's chooser; the file is added at once (6.3, 6.5).
                    guard let path = InstalledView.chooseFile() else { return }
                    Task { await model.addFile(path) }
                }
                .disabled(!LocalPathView.canChooseFile(model), reason: nil)
            }
            .padding(.horizontal, Tokens.Space.sp12)
            .padding(.bottom, Tokens.Space.sp8)
        }
    }
}

/// A model row (48 high): a radio, the name in `ui_medium` over a description in `small`
/// `text_muted`, the size (56, right-aligned, tabular), the fit chip (72) and the context
/// it would get (72). The suggested model has an accent chip; one that does not fit is
/// disabled and says why.
struct ModelRow: View {
    let model: OnboardingModel.LocalPath
    let row: OnboardingModel.LocalPath.Row
    @State private var width: CGFloat = 800
    @Environment(\.look) private var look

    /// Below `suggested_wrap_below` the row's Download goes on its own second line, so the
    /// description is not cut (bug 20).
    static func wraps(_ width: CGFloat) -> Bool { width < Tokens.Layout.suggestedWrapBelow }

    var body: some View {
        let isSelected = model.selection == row.id
        let enabled = row.isSelectable
        let wraps = ModelRow.wraps(width)
        ListRow(isSelected: isSelected, action: { model.select(row.id) }) {
            Radio(isOn: isSelected, state: ControlState(isEnabled: enabled))
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                HStack(spacing: Tokens.Space.sp8) {
                    Text(row.name)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(enabled ? .text : .textMuted))
                        .lineLimit(1)
                    if row.isSuggested {
                        Chip("Suggested", variant: .accent)
                    }
                }
                Text(row.detail)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(wraps ? 2 : 1)
                    .fixedSize(horizontal: false, vertical: wraps)
                    .help(row.detail)
                if wraps && isSelected && model.canDownload(row) {
                    download.padding(.top, Tokens.Space.sp4)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !wraps && isSelected && model.canDownload(row) {
                download
            }
            Text(row.size)
                .lowFont(.ui, tabular: true)
                .foregroundStyle(look.color(enabled ? .text : .textMuted))
                .frame(width: OnboardingMetrics.sizeColumn, alignment: .trailing)
            Chip.fit(OnboardingLook.verdict(row.fit))
                .frame(width: OnboardingMetrics.fitColumn, alignment: .leading)
            Text(row.context ?? "")
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .frame(width: OnboardingMetrics.contextColumn, alignment: .trailing)
        }
        .disabled(!enabled)
        .onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            width = $0
        }
        .accessibility(
            A11yDescriptor(
                .radio, row.name, value: [row.detail, row.size].joined(separator: ", "),
                state: isSelected ? .checked : enabled ? [] : .disabled))
    }

    private var download: some View {
        LowButton("Download", size: .small) {
            Task { await model.download(row.id) }
        }
    }
}

/// The download card (6.3), its states as the download rows of 6.5: the file in the mono
/// font with its buttons, the bar, and the facts with "You can continue while it
/// downloads."
struct DownloadCard: View {
    let download: OnboardingModel.Download
    let perform: (OnboardingModel.DownloadAction) -> Void
    @Environment(\.look) private var look

    static let goOn = "You can continue while it downloads."

    var body: some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(.download).foregroundStyle(look.color(.textMuted))
                    Text(download.file ?? download.name)
                        .lowFont(.code)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    ForEach(download.actions, id: \.self) { action in
                        button(action)
                    }
                }
                bar
                HStack(alignment: .top, spacing: Tokens.Space.sp16) {
                    facts.frame(maxWidth: .infinity, alignment: .leading)
                    if case .downloading = download.phase {
                        Text(DownloadCard.goOn)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                    }
                }
                if let detail = download.detail {
                    Text(detail).lowFont(.small).foregroundStyle(look.color(.textMuted))
                }
            }
        }
    }

    private func button(_ action: OnboardingModel.DownloadAction) -> some View {
        let icon: Icon? =
            switch action {
            case .pause: .pause
            case .resume: .play
            case .retry: .refresh
            case .cancel, .remove: nil
            }
        let ghost = action == .cancel || action == .remove
        return LowButton(
            action.title, variant: ghost ? .ghost : .secondary, size: .small, icon: icon
        ) {
            perform(action)
        }
    }

    @ViewBuilder private var bar: some View {
        let state: ProgressState? =
            switch download.phase {
            case .downloading, .verifying: .running
            case .paused: .paused
            case .failed: .failed
            case .finished, .cancelled: nil
            }
        if let state, let fraction = download.fraction {
            ProgressBar(A11y.progress(download.progressName), value: fraction, state: state)
        }
    }

    /// The facts, after a mark where 6.5 has one: the spinner while the size is not known
    /// and while checking, `error` after a failure, `check` once finished.
    private var facts: some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp6) {
            switch download.phase {
            case .downloading where download.fraction == nil, .verifying:
                Spinner().frame(height: look.lineHeight(.small))
            case .failed:
                LowIcon(.error, size: .small)
                    .foregroundStyle(look.color(.error))
                    .frame(height: look.lineHeight(.small))
            case .finished:
                LowGlyph(.check)
                    .foregroundStyle(look.color(.success))
                    .frame(height: look.lineHeight(.small))
            case .downloading, .paused, .cancelled:
                EmptyView()
            }
            Text(download.facts)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.text))
                .fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
    }
}
