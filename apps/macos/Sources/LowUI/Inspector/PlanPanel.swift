import LowModels
import LowProtocol
import SwiftUI
import UniformTypeIdentifiers

/// The Plan tab (plan-frontier 5.2, ui-spec 6.1.5): the heading with "3 of 5" and a
/// progress bar, then the to-do list, which the user edits:
///
/// - A row is a button: it scrolls the transcript to its item's first step when that is
///   known, else it opens the row's text for editing. Hovered it lifts, pressed it gives.
/// - Its "Step actions" menu (on hover and focus): Edit, Skip, Move up, Move down, Remove.
/// - Rows are dragged to a new place.
/// - "Add a step…" opens a field at the end; Enter adds and keeps it open for the next.
/// - "Ask LOW to revise the plan…" puts the words into the composer.
///
/// Each edit is shown at once and sent whole as `edit_todos`; rows slide to their new
/// places on the snappy spring. In plan mode a neutral line says nothing changes until a
/// plan is approved, and while a plan waits the plan card's two approve buttons follow it.
struct PlanPanel: View {
    let model: InspectorModel
    /// The session's approvals, for the plan card's approve buttons; `nil`: none.
    var approvals: ApprovalsModel?
    /// The row whose text is being edited, by position.
    @State private var editing: Int?
    @State private var adding = false
    @State private var dragging: Int?
    /// The steps that ran whose activity rows are open.
    @State private var opened: Set<String> = []
    @Environment(\.look) private var look

    static let emptyTitle = "No plan yet"
    static let emptyText = "When LOW makes a to-do list for a task, it appears here."
    static let planMode = "Plan mode: nothing is changed until you approve a plan."
    static let addStep = "Add a step\u{2026}"
    static let revise = "Ask LOW to revise the plan\u{2026}"

    var body: some View {
        if model.todos.isEmpty && !adding {
            EmptyState(
                PlanPanel.emptyTitle, message: PlanPanel.emptyText, icon: .plan,
                primary: EmptyStateAction(PlanPanel.addStep) { adding = true })
        } else {
            VStack(spacing: 0) {
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 0) {
                        head
                        list
                        if adding {
                            StepField(name: A11y.step, text: "", placeholder: "A new step") {
                                text in
                                Task { await model.editPlan(.add(text: text)) }
                                return true
                            } onEnd: {
                                adding = false
                            }
                            .transition(.opacity.combined(with: .move(edge: .top)))
                        } else {
                            AddStepButton { adding = true }
                        }
                        if model.planMode {
                            Text(PlanPanel.planMode)
                                .lowFont(.small)
                                .foregroundStyle(look.color(.textMuted))
                                .fixedSize(horizontal: false, vertical: true)
                                .padding(Tokens.Space.sp12)
                            if let approvals, PlanPanel.offersApproval(approvals) {
                                approve(approvals)
                                    .padding(.horizontal, Tokens.Space.sp12)
                                    .padding(.bottom, Tokens.Space.sp12)
                            }
                        }
                    }
                    .animation(look.spring(.snappy), value: model.todos)
                    .animation(look.animation(.base), value: adding)
                }
                .scrollBounceBehavior(.basedOnSize)
                foot
            }
            .accessibilityLabel(Text(A11y.plan))
        }
    }

    /// Whether the plan card's approve buttons show: a plan waits for approval.
    static func offersApproval(_ approvals: ApprovalsModel) -> Bool {
        approvals.cardKind == .plan
    }

    /// The plan card's two approve buttons (5.21): "Approve and allow edits" allows edits
    /// for the session, "Approve, ask before each edit" allows the plan once. Side by side
    /// when they fit, else one under the other.
    private func approve(_ approvals: ApprovalsModel) -> some View {
        let buttons = Group {
            approveButton(approvals, "Approve and allow edits", .allowSession, .primary)
            approveButton(approvals, "Approve, ask before each edit", .allowOnce, .secondary)
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: Tokens.Space.sp8) { buttons }
            VStack(alignment: .leading, spacing: Tokens.Space.sp8) { buttons }
        }
    }

    private func approveButton(
        _ approvals: ApprovalsModel, _ title: String, _ action: ApprovalAction,
        _ variant: ButtonVariant
    ) -> some View {
        let loading = approvals.answering == action
        return LowButton(title, variant: variant, size: .small, isLoading: loading) {
            approvals.perform(action)
        }
        .disabled(approvals.answering != nil && !loading)
    }

    /// The head (D2-07): the step's place, "Step 4 of 5", and "3 done"; under them a
    /// 4 pt bar, what is done in ink and the live step in accent. 40 high, padded 12.
    private var head: some View {
        let words = model.planHead
        return VStack(alignment: .leading, spacing: Tokens.Space.sp6) {
            HStack(alignment: .firstTextBaseline) {
                Text(words.place)
                    .lowFont(.uiStrong)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(1)
                    .accessibilityLabel(Text(A11y.plan))
                    .accessibilityValue(Text(words.place))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: Tokens.Space.sp8)
                Text(words.progress)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .contentTransition(.numericText())
                    .animation(look.animation(.fast), value: words.progress)
            }
            PlanBar(shares: model.planShares, value: model.planProgress)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .padding(.top, Tokens.Space.sp12)
        .padding(.bottom, Tokens.Space.sp8)
    }

    private var list: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(model.todos.enumerated()), id: \.element.rowID) { at, todo in
                Group {
                    if editing == at {
                        StepField(name: A11y.step, text: todo.text, placeholder: todo.text) {
                            text in
                            Task { await model.editPlan(.edit(at: at, text: text)) }
                            return false
                        } onEnd: {
                            editing = nil
                        }
                    } else {
                        row(at, todo)
                    }
                }
                .transition(.opacity.combined(with: .move(edge: .leading)))
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(A11y.plan))
    }

    /// One step: a done or live step is a button that opens what it did; a pending step
    /// has its drag handle and menu, quiet at rest, and edits on Enter or a double click.
    @ViewBuilder private func row(_ at: Int, _ todo: Todo) -> some View {
        let pending = todo.status != .done && todo.status != .inProgress
        let steps = model.stepRows(todo)
        let isOpen = opened.contains(todo.rowID)
        let activity: [PlanStepRow] =
            todo.status == .inProgress ? model.liveRows(todo) : isOpen ? steps : []
        let rail = TodoRow.Rail(
            above: at > 0, below: at + 1 < model.todos.count,
            aboveDone: at > 0 && model.todos[at - 1].status == .done)
        let todoRow = TodoRow(
            todo: todo, facts: model.facts(todo), rail: rail,
            summary: todo.status == .done ? model.stepSummary(todo) : nil,
            activity: activity, opens: !pending && !steps.isEmpty, isOpen: isOpen,
            menu: pending ? menu(at, todo) : [],
            contextMenu: menu(at, todo),
            isDropTarget: dragging != nil && dragging != at,
            onStep: model.showsCells ? { model.showCell($0) } : nil,
            onMove: pending
                ? { up in
                    Task { await model.editPlan(up ? .moveUp(at: at) : .moveDown(at: at)) }
                } : nil,
            onEdit: { editing = at }
        ) {
            if !pending, !steps.isEmpty {
                if opened.remove(todo.rowID) == nil { opened.insert(todo.rowID) }
            } else if model.cell(of: todo) != nil {
                model.showStep(todo)
            } else {
                editing = at
            }
        }
        if pending {
            todoRow
                .onDrag {
                    dragging = at
                    return NSItemProvider(object: String(at) as NSString)
                }
                .onDrop(of: [UTType.text], isTargeted: nil) { providers in
                    drop(providers, at: at)
                }
        } else {
            todoRow
                .onDrop(of: [UTType.text], isTargeted: nil) { providers in
                    drop(providers, at: at)
                }
        }
    }

    /// A dragged row dropped on the row at `at`: it takes that place.
    private func drop(_ providers: [NSItemProvider], at: Int) -> Bool {
        guard let from = dragging else { return false }
        dragging = nil
        guard from != at else { return false }
        Task { await model.editPlan(.move(at: from, to: at)) }
        return true
    }

    /// The step menu (8.3 "Step actions").
    private func menu(_ at: Int, _ todo: Todo) -> [MenuEntry] {
        var entries: [MenuEntry] = []
        if model.cell(of: todo) != nil {
            entries.append(.item(MenuItem("Show in the conversation") { model.showStep(todo) }))
        }
        entries += [
            .item(MenuItem("Edit", icon: .edit) { editing = at }),
            .item(
                MenuItem("Skip", icon: .check, isEnabled: model.canEdit(.skip(at: at))) {
                    Task { await model.editPlan(.skip(at: at)) }
                }),
            .item(
                MenuItem("Move up", icon: .arrowUp, isEnabled: model.canEdit(.moveUp(at: at))) {
                    Task { await model.editPlan(.moveUp(at: at)) }
                }),
            .item(
                MenuItem(
                    "Move down", icon: .arrowDown, isEnabled: model.canEdit(.moveDown(at: at))
                ) {
                    Task { await model.editPlan(.moveDown(at: at)) }
                }),
            .separator,
            .item(
                MenuItem("Remove", icon: .trash, isDestructive: true) {
                    Task { await model.editPlan(.remove(at: at)) }
                }),
        ]
        return entries
    }

    private var foot: some View {
        HStack {
            LowButton(PlanPanel.revise, variant: .secondary, size: .small, icon: .chat) {
                model.askToRevisePlan()
            }
            .accessibilityLabel(Text(A11y.revisePlan))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(44))
        .overlay(alignment: .top) { CardDivider() }
    }
}

extension Todo {
    /// A row's identity across edits: its id, or for an item the engine has not numbered
    /// yet, its text.
    var rowID: String { id != 0 ? "id:\(id)" : "new:\(text)" }
}

/// One to-do (5.24, D2-07): at least `row` high, padding 5 x 12; a glyph 12, level with
/// the first line, then 8, then the text in `ui`, the facts ("0:41 · 6", "live · 2") at
/// the right in `small` `quiet`. Pending: `todo_pending` in `text_muted`, with its drag
/// handle and "Step actions" menu quiet at rest; in progress: `todo_progress` in `accent`,
/// the text at weight 500, and its last three calls under it; done: `check` in `success`,
/// the text in `text_muted`, its summary under it ("Explored 2 files, 1 search"), and a
/// click opens its calls. A 1 pt rail joins the glyphs' centres.
struct TodoRow: View {
    /// The thread that joins the glyphs into one line from the first step to the last:
    /// `success_quiet` between finished steps, `border` ahead.
    struct Rail: Hashable {
        var above = false
        var below = false
        var aboveDone = false
    }

    let todo: Todo
    var facts = ""
    var rail = Rail()
    /// The one line under a step that ran.
    var summary: String?
    /// The calls listed under the row: the live step's last three, or a done step's, open.
    var activity: [PlanStepRow] = []
    /// A click opens and folds the step's calls (a chevron at the right).
    var opens = false
    var isOpen = false
    /// The pending step's hover menu, drawn quiet at rest.
    var menu: [MenuEntry] = []
    /// The right-click menu, for every step.
    var contextMenu: [MenuEntry] = []
    var isDropTarget = false
    /// A click on a call's row: the transcript scrolls there.
    var onStep: ((Int) -> Void)?
    /// Option-Up and Option-Down move a pending step.
    var onMove: ((Bool) -> Void)?
    /// Enter and a double click edit a pending step.
    var onEdit: (() -> Void)?
    var action: () -> Void = {}
    @State private var isHovered = false
    @FocusState private var focus: RowPart?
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

    /// Role, name and state (8.3): a button named by its text, "pending", "in progress" or
    /// "done".
    static func descriptor(_ todo: Todo, facts: String = "") -> A11yDescriptor {
        let word =
            switch todo.status {
            case .inProgress: "in progress"
            case .done: "done"
            case .pending, .unknown: "pending"
            }
        return A11yDescriptor(
            .button, A11y.todo(todo.text), value: facts.isEmpty ? word : "\(word), \(facts)")
    }

    private var isPending: Bool { todo.status != .done && todo.status != .inProgress }

    /// The rail's segments: above the glyph, and from below it to the row's foot (through
    /// its summary and calls).
    private var thread: some View {
        let glyph = look.scaled(12)
        let center = 5 + look.lineHeight(.ui) / 2
        let gap = glyph / 2 + 2
        let done = todo.status == .done
        return VStack(spacing: 0) {
            Rectangle()
                .fill(look.color(rail.aboveDone ? .successQuiet : .border))
                .frame(width: 1, height: max(0, center - gap))
                .opacity(rail.above ? 1 : 0)
            Color.clear.frame(width: 1, height: gap * 2)
            Rectangle()
                .fill(look.color(done ? .successQuiet : .border))
                .frame(width: 1)
                .frame(maxHeight: .infinity)
                .opacity(rail.below ? 1 : 0)
        }
        .padding(.leading, Tokens.Space.sp12 + glyph / 2 - 0.5)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    var body: some View {
        let style = TodoRow.style(todo.status)
        let hot = isHovered || focus != nil
        VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .trailing) {
                Button(action: action) {
                    Interactive { state in
                        HStack(alignment: .top, spacing: Tokens.Space.sp8) {
                            LowGlyph(style.glyph)
                                .foregroundStyle(look.color(style.glyphRole))
                                .frame(height: look.lineHeight(.ui))
                                .scaleEffect(
                                    todo.status == .done && !look.reducesMotion ? 1 : 0.96
                                )
                                .animation(look.spring(.snappy), value: todo.status)
                            Text(todo.text)
                                .lowFont(.ui, weight: style.weight)
                                .foregroundStyle(
                                    look.color(state.isHovered ? .text : style.textRole)
                                )
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            HStack(spacing: Tokens.Space.sp6) {
                                if !facts.isEmpty {
                                    Text(facts)
                                        .lowFont(.small, tabular: true)
                                        .foregroundStyle(look.color(.quiet))
                                }
                                if opens {
                                    LowIcon(.chevronRight, size: .mini)
                                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                                        .animation(look.animation(.fast), value: isOpen)
                                        .foregroundStyle(
                                            look.color(state.isHovered ? .text : .textMuted))
                                }
                            }
                            .frame(height: look.lineHeight(.ui))
                            if isPending {
                                // Room for the handle and the menu, drawn over it.
                                Color.clear.frame(width: look.scaled(44), height: 1)
                            }
                        }
                        .padding(.vertical, 5)
                        .padding(.leading, Tokens.Space.sp12)
                        .padding(.trailing, Tokens.Space.sp8)
                        .frame(minHeight: look.size.row, alignment: .leading)
                        .contentShape(Rectangle())
                        .rowChrome(state)
                        .scaleEffect(state.isPressed && !look.reducesMotion ? 0.99 : 1)
                        .animation(look.spring(.snappy), value: state.isPressed)
                    }
                }
                .pressReporting()
                .focusEffectDisabled()
                .focused($focus, equals: .row)
                .activatesOnEnter(isPending ? (onEdit ?? action) : action)
                .onKeyPress(keys: [.upArrow, .downArrow], phases: .down) { press in
                    guard let onMove, press.modifiers.contains(.option) else { return .ignored }
                    onMove(press.key == .upArrow)
                    return .handled
                }
                .simultaneousGesture(
                    TapGesture(count: 2).onEnded { if isPending { onEdit?() } }
                )
                .help(
                    isPending
                        ? "Click to edit"
                        : opens ? (isOpen ? "Fold what it did" : "Show what it did") : ""
                )
                .accessibility(TodoRow.descriptor(todo, facts: facts))
                if isPending {
                    HStack(spacing: Tokens.Space.sp2) {
                        DragGrip()
                            .foregroundStyle(look.color(hot ? .textMuted : .quiet))
                            .help("Drag to move, or \u{2325}\u{2191} and \u{2325}\u{2193}")
                            .accessibilityHidden(true)
                        if !menu.isEmpty {
                            IconButton(.more, name: A11y.stepActions, size: .small, menu: menu)
                                .focused($focus, equals: .action)
                                .opacity(hot ? 1 : 0.6)
                                .animation(look.animation(.micro), value: hot)
                        }
                    }
                    .padding(.trailing, Tokens.Space.sp6)
                }
            }
            if let summary, !(isOpen && opens) {
                Text(summary)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .padding(.leading, TodoRow.textX(look))
                    .padding(.trailing, Tokens.Space.sp12)
                    .padding(.bottom, Tokens.Space.sp4)
                    .accessibilityHidden(true)
            }
            ForEach(activity) { step in
                PlanStepLine(step: step, action: onStep.map { show in { show(step.cell) } })
            }
        }
        .background(alignment: .topLeading) { thread }
        .background {
            // The step in progress glows faintly, with an `accent` rail.
            if todo.status == .inProgress {
                RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                    .fill(look.layer(.accentSoft))
                    .overlay(alignment: .leading) {
                        Rectangle().fill(look.color(.accent)).frame(width: 2)
                    }
                    .transition(.opacity)
            }
        }
        .animation(look.animation(.base), value: isOpen)
        .overlay(alignment: .top) {
            if isDropTarget && isHovered {
                Rectangle().fill(look.color(.accent)).frame(height: 2)
            }
        }
        .onHover { isHovered = $0 }
        .lowContextMenu(contextMenu)
    }

    /// Where a row's text starts: the padding, the glyph and the gap.
    static func textX(_ look: Look) -> CGFloat {
        Tokens.Space.sp12 + look.scaled(12) + Tokens.Space.sp8
    }
}

/// One call of a step, under its row: the verb in `code_small` `text_muted`, the argument
/// in `small` `text_muted`, cut in the middle. A click scrolls the transcript there.
struct PlanStepLine: View {
    let step: PlanStepRow
    let action: (() -> Void)?
    @Environment(\.look) private var look

    var body: some View {
        Button {
            action?()
        } label: {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    Text(step.verb)
                        .lowFont(.codeSmall)
                        .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                        .fixedSize()
                    Text(step.argument)
                        .lowFont(.small)
                        .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: 0)
                }
                .padding(.leading, TodoRow.textX(look))
                .padding(.trailing, Tokens.Space.sp12)
                .frame(minHeight: look.scaled(22))
                .contentShape(Rectangle())
                .background {
                    if state.isHovered && action != nil {
                        RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                            .fill(look.layer(.hover))
                    }
                }
                .focusRing(state.isFocused, corner: Tokens.Radius.sm, inside: true)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .disabled(action == nil)
        .help(action == nil ? "" : "Show in the conversation")
        .accessibilityLabel(Text("\(step.verb) \(step.argument)"))
    }
}

/// The drag handle of a pending step: two columns of three dots, 12 pt.
struct DragGrip: View {
    @Environment(\.look) private var look

    var body: some View {
        let side = look.scaled(12)
        Canvas { ctx, size in
            let r: CGFloat = 1
            for col in 0..<2 {
                for row in 0..<3 {
                    let x = size.width / 2 + (col == 0 ? -2.5 : 2.5)
                    let y = size.height / 2 + CGFloat(row - 1) * 3.5
                    ctx.fill(
                        Path(ellipseIn: CGRect(x: x - r, y: y - r, width: 2 * r, height: 2 * r)),
                        with: .foreground)
                }
            }
        }
        .frame(width: side, height: side)
        .frame(width: look.scaled(16), height: look.scaled(24))
    }
}

/// The Plan tab's bar (D2-07): 4 high, what is done in ink, the step in progress in accent
/// after it, the rest the track.
struct PlanBar: View {
    let shares: (done: Double, live: Double)
    /// The done share, for assistive technology.
    let value: Double
    @Environment(\.look) private var look

    var body: some View {
        let height = look.fixed.progress
        GeometryReader { geo in
            let w = geo.size.width
            let done = (CGFloat(shares.done) * w).rounded()
            let live = shares.live > 0 ? max(2, (CGFloat(shares.live) * w).rounded()) : 0
            ZStack(alignment: .leading) {
                Rectangle().fill(look.color(.border))
                Rectangle().fill(look.color(.ink)).frame(width: done)
                Rectangle().fill(look.color(.accent)).frame(width: live)
                    .offset(x: done + (done > 0 && live > 0 ? 1 : 0))
            }
        }
        .frame(height: height)
        .clipShape(RoundedRectangle(cornerRadius: height / 2, style: .continuous))
        .animation(look.spring(.smooth), value: shares.done)
        .accessibilityElement(children: .ignore)
        .accessibility(ProgressBar.descriptor(A11y.plan, value: value))
    }
}

/// A step's text being written: a field in the row's place that takes focus. Enter saves
/// (and, when `stays`, empties it for the next step); Esc and leaving it end it.
struct StepField: View {
    let name: String
    let placeholder: String
    /// Takes the words; true keeps the field open for another.
    let onSave: (String) -> Bool
    let onEnd: () -> Void
    @State private var text: String
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    init(
        name: String, text: String, placeholder: String,
        onSave: @escaping (String) -> Bool, onEnd: @escaping () -> Void
    ) {
        self.name = name
        self.placeholder = placeholder
        self.onSave = onSave
        self.onEnd = onEnd
        _text = State(initialValue: text)
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            LowGlyph(.todoPending).foregroundStyle(look.color(.textMuted))
            TextField("", text: $text, prompt: Text(placeholder))
                .textFieldStyle(.plain)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .tint(look.color(.accent))
                .focused($focused)
                .focusEffectDisabled()
                .onSubmit(save)
                .onExitCommand(perform: onEnd)
                .accessibilityLabel(Text(name))
        }
        .padding(.horizontal, Tokens.Space.sp8)
        .frame(minHeight: look.size.row)
        .background(
            RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                .fill(look.color(.background))
        )
        .overlay(
            RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous)
                .strokeBorder(look.color(.accent), lineWidth: Tokens.Stroke.hairline)
        )
        .padding(.horizontal, Tokens.Space.sp4)
        .padding(.vertical, Tokens.Space.sp2)
        .onAppear { focused = true }
        .onChange(of: focused) { _, now in
            if !now { onEnd() }
        }
    }

    private func save() {
        let words = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !words.isEmpty else {
            onEnd()
            return
        }
        if onSave(words) {
            text = ""
            focused = true
        } else {
            onEnd()
        }
    }
}

/// "+ Add a step…": a quiet row-wide button that lifts on hover.
struct AddStepButton: View {
    let action: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        Button(action: action) {
            Interactive { state in
                HStack(spacing: Tokens.Space.sp8) {
                    LowIcon(.plus, size: .mini)
                        .rotationEffect(.degrees(state.isHovered && !look.reducesMotion ? 90 : 0))
                        .animation(look.spring(.snappy), value: state.isHovered)
                    Text(PlanPanel.addStep).lowFont(.ui)
                }
                .foregroundStyle(look.color(state.isHovered ? .text : .textMuted))
                .padding(.horizontal, Tokens.Space.sp12)
                .frame(maxWidth: .infinity, minHeight: look.size.row, alignment: .leading)
                .contentShape(Rectangle())
                .rowChrome(state)
            }
        }
        .pressReporting()
        .focusEffectDisabled()
        .activatesOnEnter(action)
        .accessibilityLabel(Text(A11y.addAStep))
    }
}
