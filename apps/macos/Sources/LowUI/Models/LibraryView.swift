import AppKit
import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

/// The Library (plan-frontier 5.4): the downloads under way first, as download rows in a
/// card; then the local models as cards at least `model_card_min` (280) wide, three across
/// at 880, and the "Add a model" tile; under them the cloud providers, one line each; and
/// where the files are kept. Empty: "No local models yet", with "Add a .gguf file…" beside
/// "Browse the catalog".
///
/// "Add a model" asks for a repository or a file's address, looks it up (`models.files`)
/// and shows its files as the catalog's file table: the recommended one chosen, then
/// "Download"; or it chooses a `.gguf` file and adds it to config.toml (`models.add_file`).
struct LibraryView: View {
    let model: ModelsModel
    let onStartSession: ((String) -> Void)?
    @State private var adding = false
    @State private var address = ""
    @Environment(\.look) private var look

    var body: some View {
        let active = model.activeDownloads
        if !active.isEmpty {
            DownloadList(downloads: active, jobs: model.jobs, onStartSession: onStartSession)
        }
        let cards = model.libraryCards
        if cards.isEmpty {
            EmptyState(
                ModelsWords.noModels, message: ModelsWords.noModelsText, icon: .chip,
                primary: EmptyStateAction(ModelsWords.browseCatalog) { model.tab = .discover },
                secondary: EmptyStateAction(ModelsWords.addFile) { addFile() }
            )
            .padding(.vertical, Tokens.Space.sp64)
        } else {
            LazyVGrid(columns: LibraryView.columns, alignment: .leading, spacing: Tokens.Space.sp16)
            {
                ModelCards(model: model, cards: cards)
                AddModelTile { open() }
            }
        }
        CloudList(rows: model.cloudRows)
        FilesKept(folder: model.modelsFolder)
            .lowSheet(isPresented: $adding) {
                LookUpDialog(model: model, address: $address, onChooseFile: chooseFile) {
                    adding = false
                }
            }
    }

    /// Cards at least `model_card_min` wide, 16 apart.
    static let columns = [
        GridItem(
            .adaptive(minimum: Tokens.Layout.modelCardMin), spacing: Tokens.Space.sp16,
            alignment: .top)
    ]

    /// "Add a model": the dialog, empty.
    private func open() {
        address = ""
        model.lookup = .idle
        adding = true
    }

    /// The dialog's "Choose a .gguf file…": it closes, then the file chooser.
    private func chooseFile() {
        adding = false
        addFile()
    }

    /// "Add a .gguf file…": the file chooser, then `models.add_file` with what it picked.
    private func addFile() {
        guard let path = Self.chooseFile() else { return }
        Task { await model.addFile(path) }
    }

    /// The panel that chooses a `.gguf` file; `nil` when cancelled.
    @MainActor static func chooseFile() -> String? {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.allowedContentTypes = [UTType(filenameExtension: "gguf") ?? .data]
        panel.prompt = "Add"
        guard panel.runModal() == .OK, let url = panel.url else { return nil }
        return url.path
    }
}

/// The last tile of the cards: a `plus` and "Add a model" on `control`, no outline, as
/// high as the row's cards.
struct AddModelTile: View {
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                VStack(spacing: Tokens.Space.sp8) {
                    LowIcon(.plus, size: .large)
                    Text(ModelsWords.addModel).lowFont(.uiMedium)
                }
                .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                .frame(maxWidth: .infinity, minHeight: 120, maxHeight: .infinity)
                .background(
                    RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                        .fill(look.color(.control))
                )
                .overlay {
                    if state.isHovered {
                        RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                            .fill(look.layer(.hover))
                    }
                }
                .contentShape(Rectangle())
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(LowButton.descriptor(ModelsWords.addModel))
    }
}

/// The cloud providers under the cards (plan-frontier 5.4): "Cloud" in `heading`, then a
/// card of rows 40 high: the provider in `ui_medium`, at the right its models and default
/// in `small` `text_muted`.
struct CloudList: View {
    let rows: [ModelsModel.CloudRow]
    @Environment(\.look) private var look

    var body: some View {
        if !rows.isEmpty {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                Text(ModelsWords.cloud)
                    .lowFont(.heading)
                    .foregroundStyle(look.color(.textStrong))
                    .accessibilityAddTraits(.isHeader)
                Card {
                    ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                        if index > 0 { CardDivider() }
                        HStack(spacing: Tokens.Space.sp12) {
                            LowIcon(.cloud).foregroundStyle(look.color(.textMuted))
                            Text(row.title)
                                .lowFont(.uiMedium)
                                .foregroundStyle(look.color(.text))
                                .lineLimit(1)
                            Spacer(minLength: Tokens.Space.sp12)
                            Text(row.line)
                                .lowFont(.small, tabular: true)
                                .foregroundStyle(look.color(.textMuted))
                                .lineLimit(1)
                        }
                        .padding(.horizontal, Tokens.Space.sp12)
                        .frame(minHeight: look.scaled(40))
                        .accessibility(ModelsOutline.cloudRow(row), grouping: .combine)
                    }
                }
            }
            .padding(.top, Tokens.Space.sp8)
        }
    }
}

/// "Add a model" (6.5): the address and "Look up"; once looked up, the files as the
/// catalog shows them (a radio, the file, its size, how it would run, "Recommended"), and
/// "Download {size}" for the one chosen. "Choose a .gguf file…" adds a file instead.
struct LookUpDialog: View {
    let model: ModelsModel
    @Binding var address: String
    var onChooseFile: (() -> Void)?
    let close: () -> Void
    @State private var picked: Int?
    @Environment(\.look) private var look

    private var spec: String { address.trimmingCharacters(in: .whitespaces) }

    /// The files of the address in the field, once looked up.
    private var files: RepoFiles? {
        if case .files(let asked, let files) = model.lookup, asked == spec { return files }
        return nil
    }

    var body: some View {
        DialogShell(ModelsWords.lookUpTitle) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                LowField(
                    name: ModelsWords.lookUpField, text: $address, placeholder: "owner/repo",
                    error: failure, onSubmit: lookUp)
                switch model.lookup {
                case .reading(let asked) where asked == spec:
                    HStack(spacing: Tokens.Space.sp8) {
                        Spinner(.row, isAnimating: true)
                        Text(ModelsWords.readingFiles)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                    }
                    .accessibilityElement(children: .combine)
                default:
                    EmptyView()
                }
                if let files {
                    RepoFileTable(files: files, picked: chosen(files)) { picked = $0 }
                }
            }
            .frame(width: 560, alignment: .leading)
        } actions: {
            if let onChooseFile {
                LowButton(ModelsWords.chooseFile, variant: .ghost) { onChooseFile() }
                Spacer(minLength: Tokens.Space.sp8)
            }
            LowButton("Cancel") { close() }
                .keyboardShortcut(.cancelAction)
            if let files, let i = chosen(files) {
                LowButton(ModelsWords.downloadSize(files.files[i].size), variant: .primary) {
                    let file = files.files[i].file
                    close()
                    Task {
                        await model.download(files.repo, file: file)
                        model.tab = .activity
                    }
                }
                .keyboardShortcut(.defaultAction)
            } else {
                LowButton(ModelsWords.lookUp, variant: .primary) { lookUp() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(spec.isEmpty || model.lookup == .reading(spec: spec))
            }
        }
        .onChange(of: spec) { picked = nil }
        .task {
            // Opened with an address (Discover's "Look up"): look it up at once.
            if !spec.isEmpty, model.lookup == .idle { lookUp() }
        }
    }

    private var failure: String? {
        if case .failed(let asked, let message) = model.lookup, asked == spec {
            return ModelsFormat.sentence(message)
        }
        return nil
    }

    /// The file chosen: the user's, else the recommended one, else the first that fits.
    private func chosen(_ files: RepoFiles) -> Int? {
        if let picked, files.files.indices.contains(picked) { return picked }
        return files.recommended ?? files.files.firstIndex { $0.fit != .noFit }
    }

    private func lookUp() {
        let spec = spec
        guard !spec.isEmpty else { return }
        picked = nil
        Task { await model.lookUp(spec) }
    }
}

/// A repository's files as the catalog's inset table shows them (6.5): rows 28 high with a
/// radio, the file in `code_small`, "Recommended" for the one LOW recommends, its size, and
/// how it would run ("Fits · 64K context · q8_0 KV").
struct RepoFileTable: View {
    let files: RepoFiles
    let picked: Int?
    let pick: (Int) -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(files.files.enumerated()), id: \.offset) { i, file in
                Button {
                    pick(i)
                } label: {
                    HStack(spacing: Tokens.Space.sp8) {
                        radio(on: picked == i)
                        Text(file.label)
                            .font(look.font(.codeSmall))
                            .foregroundStyle(look.color(.text))
                            .lineLimit(1)
                            .truncationMode(.middle)
                        if files.recommended == i {
                            Chip(ModelsWords.recommended, variant: .accent)
                        }
                        Spacer(minLength: Tokens.Space.sp8)
                        Text(ModelsFormat.bytes(Int(file.size)))
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                        Text(Self.howItRuns(file))
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .frame(width: 200, alignment: .leading)
                    }
                    .frame(minHeight: look.scaled(28))
                    .padding(.horizontal, Tokens.Space.sp8)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(file.label))
                .accessibilityValue(Text(Self.value(file, recommended: files.recommended == i)))
                .accessibilityAddTraits(picked == i ? [.isButton, .isSelected] : .isButton)
            }
        }
        .padding(.vertical, Tokens.Space.sp4)
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radius.sm)
                .stroke(look.color(.borderSubtle), lineWidth: 1))
    }

    /// The radio: a ring in `border_strong`, or in `accent` with its dot when chosen.
    private func radio(on: Bool) -> some View {
        ZStack {
            Circle()
                .strokeBorder(look.color(on ? .accent : .borderStrong), lineWidth: 1)
            if on { Circle().fill(look.color(.accent)).frame(width: 6, height: 6) }
        }
        .frame(width: 12, height: 12)
        .accessibilityHidden(true)
    }

    /// "Fits · 64K context · q8_0 KV", "Too big", "Unknown".
    static func howItRuns(_ file: RepoFile) -> String {
        var parts = [FitVerdict(file.fit).word]
        if let ctx = file.ctx { parts.append("\(ModelsFormat.context(ctx)) context") }
        if let kv = file.kv { parts.append("\(kv) KV") }
        return parts.joined(separator: " · ")
    }

    /// Its size and how it would run, and "Recommended".
    static func value(_ file: RepoFile, recommended: Bool) -> String {
        var parts = [ModelsFormat.bytes(Int(file.size)), howItRuns(file)]
        if recommended { parts.append(ModelsWords.recommended) }
        return parts.joined(separator: ", ")
    }
}

/// "Server log": its last lines in a card, at most 240 high, and "Open the log file".
struct ServerLogCard: View {
    let lines: [String]
    let open: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
            HStack {
                Text(ModelsWords.serverLog)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.text))
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                LowButton(ModelsWords.openLogFile, variant: .ghost, size: .small, action: open)
            }
            Card {
                ScrollView([.vertical, .horizontal]) {
                    Text(lines.joined(separator: "\n"))
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.textMuted))
                        .fixedSize()
                        .textSelection(.enabled)
                        .padding(Tokens.Space.sp12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .defaultScrollAnchor(.bottom)
                .frame(maxHeight: 240)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(ModelsWords.serverLog))
    }
}

/// Model cards; a card opens its detail panel.
struct ModelCards: View {
    let model: ModelsModel
    let cards: [ModelsModel.Card]

    var body: some View {
        ForEach(cards) { card in
            ModelCard(
                card: card, isBusy: model.busy.contains(card.id),
                loadingSince: model.jobs.modelChoices.loadingSince[card.id]
            ) { action in
                Task { await model.perform(action, on: card) }
            }
        }
    }
}

/// "Files are kept in ~/.local/share/low/models.", in `small` `text_muted`.
struct FilesKept: View {
    let folder: String?
    @Environment(\.look) private var look

    var body: some View {
        if let folder {
            Text(ModelsWords.filesKept(in: folder))
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .textSelection(.enabled)
        }
    }
}

/// The `.gguf` file chooser under its earlier name, which onboarding calls.
enum InstalledView {
    @MainActor static func chooseFile() -> String? { LibraryView.chooseFile() }
}
