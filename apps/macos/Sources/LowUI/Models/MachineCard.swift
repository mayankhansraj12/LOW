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

/// The machine line (6.5, plan-frontier 5.4), on every view: "This computer", what it has
/// for models, "Check again", and under them the live memory rail. While the host looks:
/// the spinner glyph and "Looking at this computer". With llama.cpp missing it becomes a
/// warning banner with "Locate…" and "Check again".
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
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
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
                    LowButton(
                        ModelsWords.checkAgain, variant: .ghost, size: .small, icon: .refresh
                    ) {
                        Task { await model.checkAgain() }
                    }
                }
                if let rail = model.memoryRail {
                    MemoryRailView(rail: rail)
                }
            }
            .accessibilityElement(children: .contain)
        }
        .accessibility(ModelsOutline.machineCard(summary), grouping: .contain)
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

/// The machine line's memory rail (plan-frontier 5.4): one bar 8 high on the budget LOW may
/// use, a segment per running model 1 pt apart, the running models live so `accent`, each
/// after the first a step fainter; the rest of the track is free. At the right, "7.9 of
/// 10.6 GB", tabular. Hovering a segment names its model.
struct MemoryRailView: View {
    let rail: ModelsModel.MemoryRail
    @Environment(\.look) private var look

    /// The width of each model's segment in a rail of `width`: `round(mib / budget ×
    /// width)`, all of them scaled to fit when they pass the budget.
    nonisolated static func widths(_ rail: ModelsModel.MemoryRail, width: CGFloat) -> [CGFloat] {
        let whole = Double(max(rail.budgetMib, rail.usedMib))
        guard whole > 0 else { return rail.parts.map { _ in 0 } }
        return rail.parts.map { CGFloat((Double($0.mib) / whole * Double(width)).rounded()) }
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            GeometryReader { geo in
                let widths = MemoryRailView.widths(rail, width: geo.size.width)
                ZStack(alignment: .leading) {
                    Track(highContrast: look.palette.highContrast, corner: 4)
                    HStack(spacing: Tokens.Stroke.hairline) {
                        ForEach(Array(rail.parts.enumerated()), id: \.offset) { i, part in
                            Rectangle()
                                .fill(
                                    look.color(.accent).opacity(
                                        i == 0 ? 1 : max(0.4, 1 - 0.25 * Double(i)))
                                )
                                .frame(width: widths[i])
                                .help("\(part.model) · \(ModelsFormat.memory(part.mib))")
                        }
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
            }
            .frame(height: Tokens.Size.fixed.fitBar)
            Text(rail.line)
                .lowFont(.small, weight: .medium, tabular: true)
                .foregroundStyle(look.color(.text))
                .fixedSize()
        }
        .accessibility(ModelsOutline.railDescriptor(rail), grouping: .combine)
    }
}
