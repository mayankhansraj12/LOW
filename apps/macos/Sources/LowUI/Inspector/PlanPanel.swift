import LowModels
import LowProtocol
import SwiftUI

/// The Plan tab (ui-spec 6.1.5): "3 of 5 done" and a progress bar, then the to-do list
/// (5.24); in plan mode a neutral line under it.
struct PlanPanel: View {
    let model: InspectorModel
    @Environment(\.look) private var look

    static let emptyTitle = "No plan yet"
    static let emptyText = "When LOW makes a to-do list for a task, it appears here."
    static let planMode = "Plan mode: nothing is changed until you approve a plan."

    var body: some View {
        if model.todos.isEmpty {
            EmptyState(PlanPanel.emptyTitle, message: PlanPanel.emptyText, icon: .plan)
        } else {
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 0) {
                    VStack(alignment: .leading, spacing: Tokens.Space.sp8) {
                        Text(model.planSummary)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                        ProgressBar(A11y.plan, value: model.planProgress)
                    }
                    .padding(Tokens.Space.sp12)
                    ForEach(Array(model.todos.enumerated()), id: \.offset) { _, todo in
                        TodoRow(todo: todo)
                    }
                    if model.planMode {
                        Text(PlanPanel.planMode)
                            .lowFont(.small)
                            .foregroundStyle(look.color(.textMuted))
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(Tokens.Space.sp12)
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .accessibilityLabel(Text(A11y.plan))
        }
    }
}

/// One to-do (5.24): at least `row` high, padding 5 x 12; a glyph 12, level with the first
/// line, then 8, then the text in `ui`. Pending: `todo_pending` in `text_muted`; in
/// progress: `todo_progress` in `accent`, the text at weight 500; done: `check` in
/// `success`, the text in `text_muted`. Done items are not struck through.
struct TodoRow: View {
    let todo: Todo
    @Environment(\.look) private var look

    /// The glyph and its colour, the text's colour and weight.
    static func style(_ status: TodoStatus) -> (
        glyph: Glyph, glyphRole: ColorRole, textRole: ColorRole, weight: Font.Weight?
    ) {
        switch status {
        case .inProgress: (.todoProgress, .accent, .text, .medium)
        case .done: (.check, .success, .textMuted, nil)
        case .pending, .unknown: (.todoPending, .textMuted, .text, nil)
        }
    }

    /// Role, name and state (8.3): an item named by its text, "pending", "in progress" or
    /// "done".
    static func descriptor(_ todo: Todo) -> A11yDescriptor {
        let word =
            switch todo.status {
            case .inProgress: "in progress"
            case .done: "done"
            case .pending, .unknown: "pending"
            }
        return A11yDescriptor(.item, A11y.todo(todo.text), value: word)
    }

    var body: some View {
        let style = TodoRow.style(todo.status)
        HStack(alignment: .top, spacing: Tokens.Space.sp8) {
            LowGlyph(style.glyph)
                .foregroundStyle(look.color(style.glyphRole))
                .frame(height: look.lineHeight(.ui))
            Text(todo.text)
                .lowFont(.ui, weight: style.weight)
                .foregroundStyle(look.color(style.textRole))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, 5)
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(minHeight: look.size.row, alignment: .leading)
        .accessibility(TodoRow.descriptor(todo), grouping: .combine)
    }
}
