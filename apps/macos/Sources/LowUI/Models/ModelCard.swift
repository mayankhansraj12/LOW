import LowModels
import SwiftUI

/// A local model's card (6.5), on Installed and Running: padding 16, 12 between its parts.
/// The title row has the model's id in `subheading`, its chips and, at the right, its small
/// buttons; under it the meta line in `small` `text_muted`, the file in the mono font. When
/// the host sends the plan's parts (11.4, D8) the memory-fit bar follows: the full bar for a
/// running model, the thin plan bar for a stopped one. In low-memory mode a stopped model
/// whose plan leaves less than 1 GB of memory has a warning banner (10.3). A running
/// model's facts close it, under a `border_subtle` line: its speeds as Benchmark measured
/// them, and its sessions.
struct ModelCard: View {
    let card: ModelsModel.Card
    let isBusy: Bool
    let perform: (ModelsModel.Card.Action) -> Void
    @Environment(\.look) private var look

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
                    titleRow
                    meta
                }
                if let memory = card.memory {
                    if card.state == .running {
                        FitBar(MemoryPlan(memory))
                    } else {
                        FitBar(MemoryPlan(memory), form: .plan)
                    }
                }
                if let warning = card.warning {
                    Banner(warning, kind: .warning)
                }
                if !card.measured.isEmpty {
                    facts
                }
            }
            .padding(Tokens.Space.sp16)
        }
        .accessibility(ModelsOutline.cardGroup(card), grouping: .contain)
    }

    private var titleRow: some View {
        HStack(spacing: Tokens.Space.sp8) {
            Text(card.id)
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .lineLimit(1)
                .accessibilityHidden(true)
            Group {
                switch card.state {
                case .running:
                    Chip(ModelsWords.running, variant: .ok, mark: .glyph(.ringDot))
                case .loading:
                    Chip(ModelsWords.loading, variant: .accent, mark: .glyph(.halfRing))
                case .failed(let reason):
                    Chip(ModelsWords.couldNotLoad, variant: .err).help(reason)
                case .stopped:
                    EmptyView()
                }
                if card.isDefault {
                    Chip(ModelsWords.defaultChip, variant: .quiet)
                }
                if card.state == .stopped {
                    Chip.fit(FitVerdict(card.fit))
                }
            }
            .accessibilityHidden(true)
            Spacer(minLength: Tokens.Space.sp8)
            HStack(spacing: Tokens.Space.sp6) {
                ForEach(card.actions, id: \.self) { action in
                    button(action)
                }
            }
        }
        .frame(minHeight: look.scaled(ModelsLayout.titleRow))
    }

    /// The file in `code_small`, then the facts: "1.9 GB on disk · port 41231 · 32K context".
    private var meta: some View {
        var line = AttributedString()
        if let file = card.file {
            var name = AttributedString(file)
            name.font = look.font(.codeSmall)
            line += name
            if !card.facts.isEmpty { line += AttributedString(" · ") }
        }
        line += AttributedString(card.facts)
        return Text(line)
            .lowFont(.small)
            .foregroundStyle(look.color(.textMuted))
            .lineLimit(1)
            .truncationMode(.middle)
            .help(card.path ?? "")
            .accessibilityHidden(true)
    }

    /// "Reads 118 tok/s", "Writes 12.4 tok/s", "Sessions 2 · 1 waiting": each a label in
    /// `micro` `text_muted` over its value in `ui_medium`.
    private var facts: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            Rectangle().fill(look.color(.borderSubtle)).frame(height: 1)
            HStack(alignment: .top, spacing: Tokens.Space.sp24) {
                ForEach(card.measured, id: \.label) { fact in
                    VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                        Text(fact.label).lowFont(.micro).foregroundStyle(look.color(.textMuted))
                        Text(fact.value).lowFont(.uiMedium).foregroundStyle(look.color(.text))
                    }
                }
            }
        }
        .accessibilityHidden(true)
    }

    @ViewBuilder private func button(_ action: ModelsModel.Card.Action) -> some View {
        switch action {
        case .details:
            // "Details" with a chevron: it goes to Running.
            Button {
                perform(action)
            } label: {
                HStack(spacing: Tokens.Space.sp4) {
                    Text(action.label)
                    LowIcon(.chevronRight, size: .mini).foregroundStyle(look.color(.textMuted))
                }
            }
            .lowButtonStyle(.secondary, size: .small)
            .activatesOnEnter { perform(action) }
            .accessibility(LowButton.descriptor(action.label))
        case .run:
            LowButton(action.label, variant: .primary, size: .small, icon: .play) {
                perform(action)
            }
        case .makeDefault:
            LowButton(action.label, variant: .ghost, size: .small, isLoading: isBusy) {
                perform(action)
            }
        case .remove:
            LowButton(action.label, variant: .danger, size: .small) { perform(action) }
        case .benchmark:
            // The spinner while it measures; pressing it again does nothing meanwhile.
            LowButton(action.label, size: .small, isLoading: card.benchmarking) {
                if !card.benchmarking { perform(action) }
            }
        case .stop, .cancel:
            LowButton(action.label, size: .small) { perform(action) }
        case .tryAgain:
            LowButton(action.label, size: .small, isLoading: isBusy) { perform(action) }
        }
    }
}
