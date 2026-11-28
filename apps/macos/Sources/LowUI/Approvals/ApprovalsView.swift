import LowModels
import LowProtocol
import SwiftUI

/// The card that waits for the user (ui-spec 5.21): an approval, a plan or a question, for
/// the first entry of `pending`. It is the transcript's last block. It takes focus when it
/// arrives and the composer is empty; with focus on it Y, A and N allow once, always allow
/// for the session and open the deny form (N again denies without a note), Esc stops the
/// turn and 1 to 9 pick an option. Mod+Enter, Mod+Shift+Enter and Mod+Shift+Backspace work
/// anywhere in the window, unless text is being typed.
public struct ApprovalsView: View {
    let model: ApprovalsModel
    @FocusState private var cardFocused: Bool
    @Environment(\.look) private var look
    @Environment(\.keymap) private var keymap

    public init(model: ApprovalsModel) {
        self.model = model
    }

    /// The key a press on the focused card is, if it is one of the card's.
    static func cardKey(_ characters: String, modifiers: EventModifiers) -> ApprovalKey? {
        guard modifiers.isDisjoint(with: [.command, .control, .option]) else { return nil }
        switch characters.lowercased() {
        case "y": return .yes
        case "a": return .always
        case "n": return .no
        case "\u{1b}": return .escape
        default:
            guard characters.count == 1, let n = Int(characters), (1...9).contains(n) else {
                return nil
            }
            return .digit(n)
        }
    }

    /// What is said at once when a card arrives (8.3).
    static func announcement(_ pending: PendingView) -> String? {
        switch pending {
        case .approval(let a): A11y.approvalCard(a.title)
        case .ask(let q): A11y.questionCard(q.question)
        case .unknown: nil
        }
    }

    public var body: some View {
        if let current = model.current {
            card(current)
                .focusable()
                .focused($cardFocused)
                .focusEffectDisabled()
                .focusRing(cardFocused, corner: Tokens.Radius.lg)
                .onKeyPress(phases: .down) { press in
                    if press.key == .escape {
                        return model.key(.escape, ApprovalKeyContext(cardFocused: true))
                            ? .handled : .ignored
                    }
                    guard
                        let key = ApprovalsView.cardKey(
                            press.characters, modifiers: press.modifiers)
                    else { return .ignored }
                    return model.key(key, ApprovalKeyContext(cardFocused: true))
                        ? .handled : .ignored
                }
                .background {
                    ApprovalKeyMonitor(keymap: keymap) { [model] key, context in
                        model.key(key, context)
                    }
                    .frame(width: 0, height: 0)
                    .accessibilityHidden(true)
                }
                .onAppear { if model.focusRequest > 0 { cardFocused = true } }
                .onChange(of: model.focusRequest) { cardFocused = true }
                .onChange(of: current.id, initial: true) {
                    if let text = ApprovalsView.announcement(current) {
                        AccessibilityNotification.Announcement(text).post()
                    }
                }
        }
    }

    @ViewBuilder private func card(_ pending: PendingView) -> some View {
        switch pending {
        case .approval(let approval) where approval.kind == .meta:
            PlanCard(approval: approval, model: model)
        case .approval(let approval):
            ApprovalCard(approval: approval, model: model)
        case .ask(let ask):
            QuestionCard(ask: ask, model: model)
        case .unknown:
            EmptyView()
        }
    }
}
