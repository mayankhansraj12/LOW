import LowModels
import SwiftUI

/// The error block of a session's problem at the end of the transcript (6.11): the calm
/// error block (5.19: fill `surface`, a 2 pt `error` rule, the `error` icon, the title in
/// `ui_strong`, the text in `text_muted`; `ErrorBlock`), then the thin fit bar when memory
/// is short, a row per remedy with its small button, the server log's last lines in a
/// disclosure, and the buttons.
struct ProblemBlockView: View {
    let block: ProblemBlock
    let perform: (ProblemAction) -> Void
    @State private var logOpen = false
    @Environment(\.look) private var look

    var body: some View {
        ErrorBlock(text: block.text) {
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
