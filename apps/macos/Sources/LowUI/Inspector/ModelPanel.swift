import LowModels
import LowProtocol
import SwiftUI

/// The Model tab (ui-spec 6.1.5): a card for the model the session runs on and a card for
/// the session's totals. A local model that runs or loads has "Stop model".
///
/// Not drawn until the host sends what they need (UI spec 11.4, D8): the memory-fit bar,
/// the server log and "Open the log file", the KV cache type, and the sessions waiting for
/// the model.
struct ModelPanel: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    static let modelCard = "Model"
    static let sessionCard = "This session"
    static let sessionID = "Session id"
    static let copySessionID = "Copy session id"
    static let copyResume = "Copy resume command"
    static let openModels = "Open the model manager"

    /// The chip of a local model's state, as the model manager draws its states (6.5):
    /// "Ready" (ok, `ring_dot`), "Loading" (accent, `half_ring`), "Stopped" (quiet, `dash`).
    static func stateChip(_ state: String) -> (variant: ChipVariant, glyph: Glyph) {
        switch state {
        case "Ready": (.ok, .ringDot)
        case "Stopped": (.quiet, .dash)
        default: (.accent, .halfRing)
        }
    }

    var body: some View {
        if let facts = model.modelFacts {
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
                    modelCard(facts)
                    sessionCard(facts)
                }
                .padding(Tokens.Space.sp12)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }

    private func title(_ text: String) -> some View {
        Text(text)
            .lowFont(.smallStrong)
            .foregroundStyle(look.color(.textMuted))
            .accessibilityAddTraits(.isHeader)
    }

    private func muted(_ text: String) -> some View {
        Text(text)
            .lowFont(.small, tabular: true)
            .foregroundStyle(look.color(.textMuted))
            .fixedSize(horizontal: false, vertical: true)
    }

    private func modelCard(_ facts: ModelFacts) -> some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                title(ModelPanel.modelCard)
                HStack(spacing: Tokens.Space.sp8) {
                    Text(facts.name)
                        .lowFont(.uiStrong)
                        .foregroundStyle(look.color(.textStrong))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if !facts.provider.isEmpty {
                        Chip(facts.provider, variant: .quiet)
                    }
                    Spacer(minLength: 0)
                    if let state = facts.state {
                        let chip = ModelPanel.stateChip(state)
                        Chip(state, variant: chip.variant, mark: .glyph(chip.glyph))
                    }
                }
                if let effort = facts.effort { muted(effort) }
                if let detail = facts.detail { muted(detail) }
                if !facts.speeds.isEmpty { muted(facts.speeds.joined(separator: " · ")) }
                if !facts.isLocal {
                    if let key = model.key.flatMap(ModelFacts.key) { muted(key) }
                    if let cost = facts.cost { muted(cost) }
                }
                let canStop = model.canStopModel && model.onStopModel != nil
                if model.onOpenModels != nil || canStop {
                    HStack(spacing: Tokens.Space.sp8) {
                        if let open = model.onOpenModels {
                            LowButton(ModelPanel.openModels, size: .small) { open() }
                        }
                        if canStop {
                            LowButton(A11y.stopModel, variant: .ghost, size: .small) {
                                model.stopModel()
                            }
                        }
                    }
                }
            }
        }
    }

    private func sessionCard(_ facts: ModelFacts) -> some View {
        Card(padded: true) {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                title(ModelPanel.sessionCard)
                ForEach(facts.session) { FactRow(fact: $0) }
                HStack(spacing: Tokens.Space.sp8) {
                    Text(ModelPanel.sessionID)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                    Spacer(minLength: Tokens.Space.sp8)
                    Text(facts.sessionID)
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(1)
                        .textSelection(.enabled)
                    IconButton(.copy, name: ModelPanel.copySessionID, size: .small) {
                        model.copySessionID()
                    }
                }
                LowButton(ModelPanel.copyResume, variant: .ghost, size: .small) {
                    model.copyResumeCommand()
                }
            }
        }
    }
}
