import LowModels
import LowProtocol
import SwiftUI

/// Catalog (6.5): a card listing the suggested models, smallest first, each row 48 high;
/// the models whose smallest file cannot fit are folded into a last row, 40 high, until
/// "Show".
///
/// A row's disclosure would read the repository's file list and show the fit of each file;
/// the host has no method for that list yet, so the column stays empty.
struct CatalogView: View {
    let model: ModelsModel

    var body: some View {
        let rows = model.catalogRows
        let hidden = model.hiddenCount
        if !rows.isEmpty || hidden > 0 {
            Card {
                ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                    if index > 0 { CardDivider() }
                    CatalogRowView(row: row, isBusy: model.busy.contains(row.id)) {
                        Task { await model.download(row.id) }
                    }
                }
                if hidden > 0 {
                    if !rows.isEmpty { CardDivider() }
                    HiddenRow(count: hidden) { model.showTooBig = true }
                }
            }
        }
    }
}

/// A catalog row: the disclosure column, the name over what it is, the licence, the size
/// ("from 3.0 GB"), the fit chip and the action, 12 apart.
struct CatalogRowView: View {
    let row: ModelsModel.CatalogRow
    let isBusy: Bool
    let download: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            HStack(spacing: Tokens.Space.sp12) {
                Color.clear.frame(width: ModelsLayout.disclosure)
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    Text(row.entry.name)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                    Text(row.entry.about)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .help("\(row.entry.name)\n\(row.entry.about)")
                Chip(row.entry.license, variant: .quiet)
                    .frame(width: ModelsLayout.licence, alignment: .leading)
                size.frame(width: ModelsLayout.size, alignment: .trailing)
                Chip.fit(FitVerdict(row.entry.fit))
                    .frame(width: ModelsLayout.fit, alignment: .leading)
            }
            .accessibility(ModelsOutline.catalogGroup(row), grouping: .combine)
            action.frame(width: ModelsLayout.action, alignment: .trailing)
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(ModelsLayout.catalogRow))
    }

    /// "from 1.5 GB": the word in `text_muted`, the size tabular.
    private var size: some View {
        HStack(spacing: Tokens.Space.sp4) {
            Text(ModelsWords.from).foregroundStyle(look.color(.textMuted))
            Text(row.size).foregroundStyle(look.color(.text))
        }
        .lowFont(.small, tabular: true)
        .lineLimit(1)
        .fixedSize()
    }

    @ViewBuilder private var action: some View {
        switch row.action {
        case .download:
            LowButton(ModelsWords.download, size: .small, isLoading: isBusy, action: download)
        case .tooBig:
            LowButton(ModelsWords.download, size: .small, action: download)
                .disabled(true, reason: ModelsWords.tooBigReason)
        case .installed:
            state(ModelsWords.installed) { LowGlyph(.check) }
        case .downloading:
            state(ModelsWords.downloading) {
                LowGlyph(.spinner).foregroundStyle(look.color(.accent))
            }
        }
    }

    /// `check` and "Installed", or the spinner glyph and "Downloading", 24 high.
    private func state(_ word: String, @ViewBuilder mark: () -> some View) -> some View {
        HStack(spacing: Tokens.Space.sp4) {
            mark()
            Text(word).lowFont(.small)
        }
        .foregroundStyle(look.color(.textMuted))
        .frame(height: LowButton.height(.small, look: look))
        .accessibilityHidden(true)
    }
}

/// The folded last row: "5 larger models are hidden: …", a "Too big" chip and "Show".
struct HiddenRow: View {
    let count: Int
    let show: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            Color.clear.frame(width: ModelsLayout.disclosure)
            Text(ModelsWords.hidden(count))
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .frame(maxWidth: .infinity, alignment: .leading)
            Chip.fit(.tooBig)
                .frame(width: ModelsLayout.fit, alignment: .leading)
                .accessibilityHidden(true)
            LowButton(ModelsWords.show, variant: .ghost, size: .small, action: show)
                .frame(width: ModelsLayout.action, alignment: .trailing)
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(ModelsLayout.hiddenRow))
    }
}
