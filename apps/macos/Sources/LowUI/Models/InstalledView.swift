import LowModels
import SwiftUI

/// Installed (6.5): the downloads under way first, as download rows in a card; then one
/// card per local model, "Add from Hugging Face…" and "Add a .gguf file…", and where the
/// files are kept. Empty: "No local models yet".
///
/// "Add from Hugging Face…" asks for a repository or a file's address and downloads it:
/// the host picks the file that fits, as it does for the catalog (it has no method that
/// lists a repository's files). "Add a .gguf file…" needs a method that adds a file to
/// config.toml, which the host does not have yet: it is disabled and says so.
struct InstalledView: View {
    let model: ModelsModel
    let onStartSession: ((String) -> Void)?
    @State private var lookingUp = false
    @State private var address = ""

    var body: some View {
        let active = model.activeDownloads
        if !active.isEmpty {
            DownloadList(downloads: active, jobs: model.jobs, onStartSession: onStartSession)
        }
        let cards = model.installedCards
        if cards.isEmpty {
            EmptyState(
                ModelsWords.noModels, message: ModelsWords.noModelsText, icon: .chip,
                primary: EmptyStateAction(ModelsWords.browseCatalog) { model.tab = .catalog }
            )
            .padding(.vertical, Tokens.Space.sp64)
        } else {
            ModelCards(model: model, cards: cards)
            HStack(spacing: Tokens.Space.sp8) {
                LowButton(ModelsWords.addFromHuggingFace) {
                    address = ""
                    lookingUp = true
                }
                LowButton(ModelsWords.addFile) {}
                    .disabled(true, reason: ModelsWords.addFileReason)
                Spacer(minLength: 0)
            }
            .lowSheet(isPresented: $lookingUp) {
                DialogShell(ModelsWords.lookUpTitle) {
                    LowField(
                        name: ModelsWords.lookUpField, text: $address, placeholder: "owner/repo")
                } actions: {
                    LowButton("Cancel") { lookingUp = false }
                        .keyboardShortcut(.cancelAction)
                    LowButton(ModelsWords.lookUpDownload, variant: .primary) {
                        let spec = address.trimmingCharacters(in: .whitespaces)
                        lookingUp = false
                        Task {
                            await model.download(spec)
                            model.tab = .downloads
                        }
                    }
                    .keyboardShortcut(.defaultAction)
                    .disabled(address.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        }
    }
}

/// Running (6.5): the card of each running model, then its server log: the last 50 lines
/// in `code_small` `text_muted`, at most 240 high, and a ghost "Open the log file". The
/// sessions using it need data the host does not send yet (11.4, D8). Empty: "No model is
/// running".
struct RunningView: View {
    let model: ModelsModel

    var body: some View {
        let cards = model.runningCards
        if cards.isEmpty {
            EmptyState(
                ModelsWords.noneRunning, message: ModelsWords.noneRunningText, icon: .chip,
                secondary: EmptyStateAction(ModelsWords.showInstalled) { model.tab = .installed }
            )
            .padding(.vertical, Tokens.Space.sp64)
        } else {
            ForEach(cards) { card in
                ModelCards(model: model, cards: [card])
                if let lines = model.logs[card.id], !lines.isEmpty {
                    ServerLogCard(lines: lines) { model.openLog(card.id) }
                }
            }
            .task(id: cards.map(\.id)) { await model.loadLogs() }
        }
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

/// Model cards, 16 apart.
struct ModelCards: View {
    let model: ModelsModel
    let cards: [ModelsModel.Card]

    var body: some View {
        ForEach(cards) { card in
            ModelCard(card: card, isBusy: model.busy.contains(card.id)) { action in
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
