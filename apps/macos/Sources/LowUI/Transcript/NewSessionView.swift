import LowModels
import LowProtocol
import SwiftUI

/// A new session (ui-spec 6.12), centred in the transcript in a block 520 wide: "What
/// should we do in api-server?", a line about the model, the folder the chat works in
/// ("Working in ~/code/api-server", with "Choose a folder…" in a scratch folder; see
/// docs/trust.md), three suggestions that go into the composer without being sent, and a
/// line of hints.
struct NewSessionView: View {
    let model: TranscriptModel
    @Environment(\.look) private var look
    @Environment(\.isScratchFolder) private var isScratchFolder
    @Environment(\.chooseFolder) private var chooseFolder

    /// A folder as the view says it: the home folder as `~`.
    static func folder(_ path: String) -> String {
        (path as NSString).abbreviatingWithTildeInPath
    }

    /// A suggestion: its icon, its sentence, and whether it also switches to Plan mode.
    struct Suggestion: Hashable {
        var icon: Icon
        var text: String
        var plan: Bool
    }

    static let suggestions = [
        Suggestion(icon: .file, text: "Explain how this project is organised", plan: false),
        Suggestion(icon: .check, text: "Find and fix a failing test", plan: false),
        Suggestion(icon: .plan, text: "Plan a change without touching files", plan: true),
    ]

    static let hints = "@ mentions a file · / lists commands · # remembers a note"

    /// "What should we do in api-server?"; in a scratch folder, whose name is a time,
    /// "What should we do?".
    static func title(cwd: String, scratch: Bool = false) -> String {
        let project = URL(fileURLWithPath: cwd).lastPathComponent
        return scratch || project.isEmpty || project == "/"
            ? "What should we do?" : "What should we do in \(project)?"
    }

    /// The line about the model: "bonsai-2.5-27b on this computer · 64K context · reads
    /// about 118 tok/s"; for a cloud model "claude-opus-5-5 · Anthropic"; for a local model
    /// that is not loaded yet, "The model loads when you send your first message."
    static func modelLine(
        model name: String, local: Bool, window: Int, readTps: Double?
    ) -> String {
        let parts = name.split(separator: "/", maxSplits: 1).map(String.init)
        let provider = parts.count == 2 ? parts[0] : ""
        let id = parts.last ?? name
        if provider == "local" || local {
            guard local else { return "The model loads when you send your first message." }
            var s = "\(id) on this computer"
            if window > 0 { s += " · \(TranscriptFormat.tokens(window)) context" }
            if let tps = readTps { s += " · reads about \(TranscriptFormat.speed(tps))" }
            return s
        }
        guard !provider.isEmpty else { return id }
        return "\(id) · \(provider.prefix(1).uppercased() + provider.dropFirst())"
    }

    var body: some View {
        let scratch = isScratchFolder?(model.cwd) == true
        VStack(alignment: .leading, spacing: Tokens.Space.sp12) {
            Text(NewSessionView.title(cwd: model.cwd, scratch: scratch))
                .lowFont(.title)
                .foregroundStyle(look.color(.textStrong))
            if !model.modelName.isEmpty {
                Text(
                    NewSessionView.modelLine(
                        model: model.modelName, local: model.isLocal, window: model.contextWindow,
                        readTps: model.readTps)
                )
                .lowFont(.ui)
                .foregroundStyle(look.color(.textMuted))
            }
            if !model.cwd.isEmpty {
                HStack(spacing: Tokens.Space.sp8) {
                    Text(BroadModel.workingIn(NewSessionView.folder(model.cwd)))
                        .lowFont(.small)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if scratch, let chooseFolder {
                        LowButton(BroadModel.chooseFolder, variant: .ghost, size: .small) {
                            chooseFolder()
                        }
                    }
                }
            }
            Card {
                ForEach(Array(NewSessionView.suggestions.enumerated()), id: \.offset) { i, s in
                    if i > 0 { CardDivider() }
                    SuggestionRow(suggestion: s) { model.suggest(s.text, plan: s.plan) }
                }
            }
            Text(NewSessionView.hints)
                .lowFont(.small)
                .foregroundStyle(look.color(.textMuted))
        }
        .frame(maxWidth: Tokens.Layout.newSessionW, alignment: .leading)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A row of the new session's card: 40 high, an icon and a sentence.
private struct SuggestionRow: View {
    let suggestion: NewSessionView.Suggestion
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(suggestion.icon)
                        .foregroundStyle(look.color(.textMuted))
                    Text(suggestion.text)
                        .lowFont(.ui)
                        .foregroundStyle(look.color(.text))
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(height: look.scaled(40))
                .contentShape(Rectangle())
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibility(A11yDescriptor(.button, suggestion.text))
    }
}
