import LowModels
import SwiftUI

/// The error block of a session's problem at the end of the transcript (6.11): the error
/// notice's block (5.19: fill `error_soft`, radius `r.md`, padding 10 x 12, the `error`
/// icon, the text in `ui`), then the thin fit bar when memory is short, a row per remedy
/// with its small button, the server log's last lines in a disclosure, and the buttons.
struct ProblemBlockView: View {
    let block: ProblemBlock
    let perform: (ProblemAction) -> Void
    @State private var logOpen = false
    @Environment(\.look) private var look

    var body: some View {
        HStack(alignment: .top, spacing: Tokens.Space.sp8) {
            LowIcon(.error)
                .foregroundStyle(look.color(.error))
                .lineBox(.ui)
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                Text(block.text)
                    .lowFont(.ui)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                if let memory = block.memory {
                    FitBar(
                        MemoryPlan(
                            weightsMb: memory.neededMib, kvCacheMb: 0, computeMb: 0,
                            budgetMb: memory.availableMib),
                        form: .plan)
                }
                ForEach(Array(block.rows.enumerated()), id: \.offset) { _, row in
                    HStack(spacing: Tokens.Space.sp8) {
                        Text(row.text)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.text))
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if let button = row.button {
                            LowButton(button.label, size: .small) { perform(button.action) }
                        }
                    }
                }
                if !block.log.isEmpty {
                    Disclosure(isExpanded: $logOpen, name: ProblemBlock.logLabel) {
                        Text(ProblemBlock.logLabel)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                    } content: {
                        SidewaysScroll {
                            Text(block.log.joined(separator: "\n"))
                                .lowFont(.codeSmall)
                                .foregroundStyle(look.color(.textMuted))
                                .fixedSize()
                                .textSelection(.enabled)
                                .padding(.vertical, Tokens.Space.sp6)
                        }
                    }
                }
                if !block.buttons.isEmpty {
                    HStack(spacing: Tokens.Space.sp6) {
                        ForEach(block.buttons, id: \.self) { button in
                            LowButton(button.label, size: .small) { perform(button.action) }
                        }
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, NoticeView.errorPadding)
        .padding(.horizontal, Tokens.Space.sp12)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.md, style: .continuous)
                .fill(look.layer(.errorSoft))
        )
        .padding(.horizontal, Tokens.Layout.columnPad)
        .frame(maxWidth: Tokens.Layout.column)
        .frame(maxWidth: .infinity)
        .padding(.bottom, Tokens.Space.sp8)
        .accessibility(ProblemBlockView.descriptor(block), grouping: .contain)
    }

    /// An alert named by its text.
    nonisolated static func descriptor(_ block: ProblemBlock) -> A11yDescriptor {
        A11yDescriptor(.alert, A11y.text(block.text))
    }
}
