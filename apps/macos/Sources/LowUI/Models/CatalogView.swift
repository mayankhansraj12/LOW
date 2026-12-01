import LowModels
import LowProtocol
import SwiftUI

/// Discover (6.5, plan-frontier 5.4): the search field, which also takes a Hugging Face
/// address, and the filter chips (Fits this Mac, Small, Coding, Vision) with "Add from
/// Hugging Face…" at their right, which opens `HfDialog` empty; then a card
/// listing the suggested models, smallest first, each row 48 high and leading with its
/// verdict; the models whose smallest file cannot fit are folded into a last row, 40 high,
/// until "Show". A row's Download becomes its own progress ring while the file comes in,
/// then "Run".
struct CatalogView: View {
    @Bindable var model: ModelsModel
    @State private var lookingUp = false
    @State private var address = ""
    @State private var lookUpOnOpen = false

    /// "Add a model from Hugging Face" with `text` in its field; looked up at once when it
    /// came from the search field.
    private func open(_ text: String, lookUp: Bool) {
        address = text
        lookUpOnOpen = lookUp
        model.lookup = .idle
        lookingUp = true
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            SearchField(
                ModelsWords.searchCatalog, text: $model.query,
                placeholder: ModelsWords.searchPlaceholder)
            HStack(spacing: Tokens.Space.sp6) {
                HStack(spacing: Tokens.Space.sp6) {
                    ForEach(ModelsModel.CatalogFilter.allCases, id: \.self) { filter in
                        FilterChip(filter.label, isOn: model.filters.contains(filter)) {
                            model.toggle(filter)
                        }
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel(Text(ModelsWords.filters))
                Spacer(minLength: Tokens.Space.sp8)
                // The dialog, empty: for a model the catalog does not list.
                LowButton(ModelsWords.addFromHuggingFace, variant: .ghost, icon: .plus) {
                    open("", lookUp: false)
                }
            }
        }
        .lowSheet(isPresented: $lookingUp) {
            HfDialog(model: model, address: $address, lookUpOnOpen: lookUpOnOpen) {
                lookingUp = false
            }
        }
        if model.queryAddress != nil {
            LowButton(ModelsWords.lookUpOnHuggingFace, icon: .search) {
                open(model.query.trimmingCharacters(in: .whitespacesAndNewlines), lookUp: true)
            }
        }
        let rows = model.discoverRows
        let hidden = model.hiddenCount
        if !rows.isEmpty || hidden > 0 {
            Card {
                ForEach(Array(rows.enumerated()), id: \.element.id) { index, row in
                    if index > 0 { CardDivider() }
                    CatalogRowView(row: row, isBusy: model.busy.contains(row.id)) {
                        Task {
                            if row.action == .installed, let id = row.installedID {
                                await model.run(id)
                            } else {
                                await model.download(row.id)
                            }
                        }
                    }
                }
                if hidden > 0 {
                    if !rows.isEmpty { CardDivider() }
                    HiddenRow(count: hidden) { model.showTooBig = true }
                }
            }
        }
        if rows.isEmpty, !model.filters.isEmpty || !model.query.isEmpty {
            CatalogNoMatch()
        }
    }
}

/// "No model in the catalog matches.", in `small` `text_muted`.
struct CatalogNoMatch: View {
    @Environment(\.look) private var look

    var body: some View {
        Text(ModelsWords.noMatches)
            .lowFont(.small)
            .foregroundStyle(look.color(.textMuted))
    }
}

/// A filter chip: a pill `control` high in `small` at weight 500; off, `text_muted` on
/// `control`; on, `text_strong` on the `selected` layer with the `check` glyph. A toggle
/// button for assistive technology.
struct FilterChip: View {
    let label: String
    let isOn: Bool
    let action: () -> Void
    @Environment(\.look) private var look

    init(_ label: String, isOn: Bool, action: @escaping () -> Void) {
        self.label = label
        self.isOn = isOn
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Interactive(isSelected: isOn) { state in
                HStack(spacing: Tokens.Space.sp4) {
                    if isOn { LowGlyph(.check) }
                    Text(label).lowFont(.small, weight: .medium).lineLimit(1)
                }
                .foregroundStyle(
                    look.color(isOn ? .textStrong : state.isHovered ? .text : .textMuted)
                )
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(height: LowButton.height(.small, look: look))
                .background(Capsule().fill(look.color(.control)))
                .overlay {
                    if isOn || state.isHovered {
                        Capsule().fill(look.layer(isOn ? .selected : .hover))
                    }
                }
                .contentShape(Capsule())
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(IconButton.descriptor(name: label, isOn: isOn))
    }
}

/// A catalog row, starting at the card's padding: the fit chip, the name over its context
/// and what it is, the licence, the size ("from 3.0 GB"), and the action, 12 apart.
struct CatalogRowView: View {
    let row: ModelsModel.CatalogRow
    let isBusy: Bool
    /// Download, or Run once it is installed.
    let act: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        HStack(spacing: Tokens.Space.sp12) {
            HStack(spacing: Tokens.Space.sp12) {
                Chip.fit(FitVerdict(row.entry.fit))
                    .frame(width: ModelsLayout.fit, alignment: .leading)
                VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                    Text(row.entry.name)
                        .lowFont(.uiMedium)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                    Text(second)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .help("\(row.entry.name)\n\(row.verdict)\n\(row.entry.about)")
                Chip(row.entry.license, variant: .quiet)
                    .frame(width: ModelsLayout.licence, alignment: .leading)
                size.frame(width: ModelsLayout.size, alignment: .trailing)
            }
            .accessibility(ModelsOutline.catalogGroup(row), grouping: .combine)
            action.frame(width: ModelsLayout.action, alignment: .trailing)
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(ModelsLayout.catalogRow))
    }

    /// "64K context · dense 3B, thinking on request".
    private var second: String {
        [row.entry.ctx.map { "\(ModelsFormat.context($0)) context" }, row.entry.about]
            .compactMap { $0 }.joined(separator: " · ")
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
            LowButton(ModelsWords.download, size: .small, isLoading: isBusy, action: act)
        case .tooBig:
            LowButton(ModelsWords.download, size: .small, action: act)
                .disabled(true, reason: ModelsWords.tooBigReason)
        case .installed:
            if row.isRunning {
                state(ModelsWords.running) {
                    LowGlyph(.ringDot).foregroundStyle(look.color(.success))
                }
            } else if row.installedID != nil {
                LowButton(
                    ModelsWords.run, size: .small, icon: .play, isLoading: isBusy, action: act)
            } else {
                state(ModelsWords.installed) { LowGlyph(.check) }
            }
        case .downloading:
            HStack(spacing: Tokens.Space.sp6) {
                ProgressRing(
                    A11y.progress("\(ModelsWords.downloading) \(row.entry.name)"),
                    value: row.fraction)
                Text(
                    row.fraction.map { ModelsFormat.percent($0, of: 1) }
                        ?? ModelsWords.downloading
                )
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .accessibilityHidden(true)
            }
            .frame(height: LowButton.height(.small, look: look))
        }
    }

    /// A glyph and a word, 24 high.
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
            Chip.fit(.tooBig)
                .frame(width: ModelsLayout.fit, alignment: .leading)
                .accessibilityHidden(true)
            Text(ModelsWords.hidden(count))
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
                .frame(maxWidth: .infinity, alignment: .leading)
            LowButton(ModelsWords.show, variant: .ghost, size: .small, action: show)
                .frame(width: ModelsLayout.action, alignment: .trailing)
        }
        .padding(.vertical, Tokens.Space.sp6)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.scaled(ModelsLayout.hiddenRow))
    }
}
