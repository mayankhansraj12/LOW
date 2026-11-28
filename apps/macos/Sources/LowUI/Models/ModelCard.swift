import LowModels
import SwiftUI

/// A local model's card (6.5), on Installed and Running: padding 16, 12 between its parts.
/// The title row has the model's id in `subheading`, its chips and, at the right, its small
/// buttons; under it the meta line in `small` `text_muted`, the file in the mono font. When
/// the host sends the plan's parts (11.4, D8) the memory-fit bar follows: the full bar for a
/// running model, the thin plan bar for a stopped one.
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
                    switch card.state {
                    case .running: FitBar(MemoryPlan(memory))
                    case .stopped: FitBar(MemoryPlan(memory), form: .plan)
                    }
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
                if card.state == .running {
                    Chip(ModelsWords.running, variant: .ok, mark: .glyph(.ringDot))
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
        case .stop, .benchmark:
            LowButton(action.label, size: .small) { perform(action) }
        }
    }
}
