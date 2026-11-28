import LowModels
import LowProtocol
import SwiftUI

/// The question card (5.21): the shell with the `question` icon in `accent` and "LOW asks";
/// the question in `body`; each option a secondary button across the card, 32 high,
/// left-aligned, a keycap 1 to 9 before its label, 6 apart; and "Or type an answer below."
struct QuestionCard: View {
    let ask: PendingView.Ask
    let model: ApprovalsModel
    @Environment(\.look) private var look

    var body: some View {
        ApprovalShell {
            LowIcon(.question).foregroundStyle(look.color(.accent))
            Text("LOW asks")
                .lowFont(.subheading)
                .foregroundStyle(look.color(.textStrong))
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: Tokens.Space.sp8)
            if model.moreWaiting > 0 {
                Badge("\(model.moreWaiting) more waiting", variant: .warning)
            }
        } content: {
            ApprovalRule()
            VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
                Text(ask.question)
                    .lowFont(.body)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(.bottom, Tokens.Space.sp2)
                ForEach(Array(ask.options.enumerated()), id: \.offset) { i, option in
                    optionButton(i + 1, option)
                }
                Text("Or type an answer below.")
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
            }
            .padding(Tokens.Space.sp12)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.questionCard(ask.question)))
    }

    private func optionButton(_ n: Int, _ option: String) -> some View {
        let loading = model.answering == .option(n)
        return Button {
            model.perform(.option(n))
        } label: {
            HStack(spacing: Tokens.Space.sp6) {
                if loading {
                    LowGlyph(.spinner, size: .large)
                } else if n <= 9 {
                    Keycap(.text(String(n)))
                }
                Text(option).lineLimit(1)
                Spacer(minLength: 0)
            }
        }
        .lowButtonStyle(.secondary, size: .large)
        .activatesOnEnter { model.perform(.option(n)) }
        .disabled(model.answering != nil && !loading)
        .accessibilityLabel(Text(A11y.option(n, option)))
    }
}
