import LowModels
import LowProtocol
import SwiftUI

/// The Model tab (ui-spec 6.1.5): a card for the model the session runs on and a card for
/// the session's totals. A local model that runs or loads has "Stop model".
///
/// A local model's card has the disclosure "Server log": the last 50 lines on a `surface`
/// card at most 240 high, and a ghost "Open the log file".
///
/// The session card ends with the ghost "Open in Usage" (this session's drill-down, 6.13)
/// when the window gives `openUsage`.
///
/// A running local model also has the memory-fit bar, its KV cache type and the sessions
/// waiting for it, from the model overview's running server (11.4, D8). The tab asks for
/// the overview when it comes on screen; server events keep it fresh after that.
struct ModelPanel: View {
    let model: InspectorModel
    @State private var logOpen = false
    @Environment(\.look) private var look
    @Environment(\.openUsage) private var openUsage

    static let serverLog = "Server log"
    static let openLogFile = "Open the log file"

    static let modelCard = "Model"
    static let sessionCard = "This session"
    static let sessionID = "Session id"
    static let copySessionID = "Copy session id"
    static let copyResume = "Copy resume command"
    static let openModels = "Open the model manager"
    static let openInUsage = "Open in Usage"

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
                if let memory = facts.memory { FitBar(MemoryPlan(memory)) }
                if !facts.speeds.isEmpty { muted(facts.speeds.joined(separator: " · ")) }
                if let waiting = facts.waiting { muted(waiting) }
                if !facts.isLocal {
                    if let key = model.key.flatMap(ModelFacts.key) { muted(key) }
                    if let cost = facts.cost { muted(cost) }
                }
                if facts.isLocal { serverLog }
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

    private var serverLog: some View {
        Disclosure(isExpanded: $logOpen, name: ModelPanel.serverLog) {
            Text(ModelPanel.serverLog)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
        } content: {
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                if !model.serverLog.isEmpty {
                    ScrollView([.vertical, .horizontal]) {
                        Text(model.serverLog.joined(separator: "\n"))
                            .lowFont(.codeSmall)
                            .foregroundStyle(look.color(.textMuted))
                            .fixedSize()
                            .textSelection(.enabled)
                            .padding(Tokens.Space.sp8)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .defaultScrollAnchor(.bottom)
                    .frame(maxHeight: 240)
                    .fixedSize(horizontal: false, vertical: true)
                    .background(
                        RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                            .fill(look.color(.surface)))
                }
                LowButton(ModelPanel.openLogFile, variant: .ghost, size: .small) {
                    model.openServerLog()
                }
            }
        }
        .onChange(of: logOpen) { _, open in
            if open { Task { await model.loadServerLog() } }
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
                HStack(spacing: Tokens.Space.sp8) {
                    LowButton(ModelPanel.copyResume, variant: .ghost, size: .small) {
                        model.copyResumeCommand()
                    }
                    if let openUsage {
                        LowButton(ModelPanel.openInUsage, variant: .ghost, size: .small) {
                            openUsage("session")
                        }
                    }
                }
            }
        }
    }
}
