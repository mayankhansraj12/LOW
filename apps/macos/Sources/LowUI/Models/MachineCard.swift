import AppKit
import LowModels
import SwiftUI

/// The measures of 6.5 that have no token: the catalog's columns and rows, the download
/// row's button column, the model card's padding.
enum ModelsLayout {
    /// The catalog's columns: the disclosure, the licence, the size (right-aligned), the
    /// fit chip and the action (right-aligned).
    static let disclosure: CGFloat = 16
    static let licence: CGFloat = 80
    static let size: CGFloat = 84
    static let fit: CGFloat = 76
    static let action: CGFloat = 104
    /// A catalog row, and its folded last row.
    static let catalogRow: CGFloat = 48
    static let hiddenRow: CGFloat = 40
    /// The column of a download row's buttons; bars stop at it, so they line up.
    static let downloadActions: CGFloat = 128
    /// A model card's title row.
    static let titleRow: CGFloat = 24
}

/// The machine card (6.5), on every view: "This computer", what it has for models, and
/// "Check again". While the host looks: the spinner glyph and "Looking at this computer".
/// With llama.cpp missing it becomes a warning banner with "Locate…" and "Check again".
struct MachineCard: View {
    let model: ModelsModel
    @Environment(\.look) private var look

    var body: some View {
        if model.isLooking {
            Card(padded: true) {
                HStack(spacing: Tokens.Space.sp8) {
                    LowGlyph(.spinner).foregroundStyle(look.color(.accent))
                    Text(ModelsWords.lookingAtComputer)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                }
                .frame(minHeight: LowButton.height(.small, look: look))
                .accessibility(ModelsOutline.looking, grouping: .combine)
            }
        } else if let summary = model.machine {
            if summary.serverMissing {
                Banner(
                    ModelsWords.serverMissing, kind: .warning,
                    actions: [
                        BannerAction(ModelsWords.locate, action: locate),
                        BannerAction(ModelsWords.checkAgain) { Task { await model.checkAgain() } },
                    ]
                )
                .clipShape(RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous))
            } else {
                card(summary)
            }
        }
    }

    private func card(_ summary: ModelsModel.MachineSummary) -> some View {
        Card(padded: true) {
            HStack(spacing: Tokens.Space.sp8) {
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(.chip).foregroundStyle(look.color(.textMuted))
                    Text(ModelsWords.thisComputer)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.textStrong))
                        .fixedSize()
                    Text(summary.line)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .help(summary.serverPath.map { "\(summary.line)\n\($0)" } ?? summary.line)
                .accessibility(ModelsOutline.machineCard(summary), grouping: .combine)
                LowButton(
                    ModelsWords.checkAgain, variant: .ghost, size: .small, icon: .refresh
                ) {
                    Task { await model.checkAgain() }
                }
            }
        }
    }

    /// "Locate…": choose the llama-server program.
    private func locate() {
        guard let path = MachineCard.chooseServer() else { return }
        Task { await model.locateServer(at: path) }
    }

    /// The panel that chooses the llama-server program; `nil` when cancelled.
    @MainActor static func chooseServer() -> String? {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.message = ModelsWords.serverMissing
        guard panel.runModal() == .OK, let url = panel.url else { return nil }
        return url.path
    }
}
