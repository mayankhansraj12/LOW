import LowModels
import LowProtocol
import SwiftUI

/// A titled step (ui-spec 5.20, level 2): its line, and while it is open its trace. The
/// line is `tool_row` high: the node on the trace rail, the title in `ui_medium`
/// (`text_muted`; `text` while live or hovered), the meta in `micro` `text_muted` ("3
/// actions · 0:08", "live") and the chevron right after it. A click or Enter opens or
/// folds it. The live step carries no plan chip: the plan shelf says where the plan is.
/// Open, the trace rows sit under the title, 24 in; a note that says more than its title is
/// shown whole above them. Hovering the step lifts its trace from `quiet` to `text_muted`
/// in `fast_ms` (the focus pull, 1.7 #20). The line of a "Sub-agent · {task}" step is its
/// sub-agent's line: a click, Enter or Space opens its transcript in the sub-agent sheet
/// (5.27, 6.18), and the chevron opens and folds the step.
struct StepView: View {
    let model: TranscriptModel
    let step: TraceStep
    /// The row above is a step of the same answer: the rail comes down to this node.
    var railAbove = false
    /// The row below is a step: the rail goes on down from this one.
    var railBelow = false
    /// The space above the row, which the rail crosses.
    var gapAbove: CGFloat = 0
    @State private var hovering = false
    @Environment(\.look) private var look

    /// Trace rows start here, under the title (the node's column, 16, then 8).
    static let indent: CGFloat = 24
    /// The rail's x, 8 inside the column's left edge (5.20).
    static let railX: CGFloat = 8
    /// The node: 8 across.
    static let node: CGFloat = 8

    var body: some View {
        let open = model.isOpen(step: step)
        let trace = model.shownTrace(step)
        let lineHeight = look.size.toolRow
        let meta = StepLine.meta(step)
        let agent = TranscriptView.agentCall(model, .step(step))
        VStack(alignment: .leading, spacing: 0) {
            TranscriptDisclosureRow(
                // Spoken as the outline says it (`TranscriptA11y.outline`).
                TranscriptA11y.step(step, meta: model.meta(step), isOpen: open),
                height: lineHeight,
                action: {
                    if let agent { model.openAgent(agent) } else { model.toggle(step: step) }
                }
            ) {
                StepLine(
                    step: step, meta: meta, isOpen: open,
                    lifted: hovering || step.state.isLive,
                    toggle: agent == nil ? nil : { model.toggle(step: step) })
            }
            if open {
                VStack(alignment: .leading, spacing: 0) {
                    if let note = noteText {
                        Text(note)
                            .lowFont(.small)
                            .foregroundStyle(look.color(hovering ? .textMuted : .quiet))
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                            .padding(.vertical, Tokens.Space.sp4)
                    }
                    ForEach(trace, id: \.self) { index in
                        if let cell = model.cell(at: index) {
                            if let steps = StepView.newestSteps(model, step, cell) {
                                // One sub-agent, live: its own newest steps (4.4).
                                ForEach(Array(steps.enumerated()), id: \.offset) { i, title in
                                    let (verb, argument) = ToolStep.verbAndArgument(title)
                                    ToolLine(
                                        verb: verb, argument: argument,
                                        state: StepView.newestState(
                                            last: i == steps.count - 1, cell, model),
                                        details: "", hasOutput: false, isOpen: false,
                                        middle: ToolStep.pathVerbs.contains(verb)
                                    )
                                    .frame(minHeight: lineHeight)
                                    .padding(.horizontal, TranscriptDisclosureRow<EmptyView>.reach)
                                    .accessibilityElement(children: .combine)
                                }
                            } else {
                                TraceCellView(model: model, cell: cell)
                            }
                        }
                    }
                }
                .padding(.leading, StepView.indent)
                .transition(.reveal)
            }
        }
        .background(alignment: .topLeading) {
            StepRail(
                above: railAbove ? gapAbove : 0, nodeY: lineHeight / 2,
                below: railBelow || (open && !trace.isEmpty)
            )
            .fill(look.color(.borderSubtle))
            .allowsHitTesting(false)
        }
        .onHover { now in
            guard now != hovering else { return }
            withAnimation(look.animation(.fast)) { hovering = now }
        }
        .environment(\.tracePulled, hovering)
    }

    /// The newest steps of the one live sub-agent of a sub-agent step, at most
    /// `limits.trace_live_rows`, read from its `task` cell's output (a step's title a line,
    /// before the first empty line); `nil` for anything else, which draws its own row.
    static func newestSteps(_ model: TranscriptModel, _ step: TraceStep, _ cell: CellModel)
        -> [String]?
    {
        guard step.task, step.agents <= 1, let node = model.agent(at: cell.index),
            node.status.isLive
        else { return nil }
        var titles: [String] = []
        for line in cell.text.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.trimmingCharacters(in: .whitespaces).isEmpty { break }
            if !line.hasPrefix(" ") { titles.append(String(line)) }
        }
        guard !titles.isEmpty else { return nil }
        return Array(titles.suffix(Tokens.Limits.traceLiveRows))
    }

    /// A newest step's state: the last one runs (or waits, with its sub-agent); the ones
    /// before it are done.
    static func newestState(last: Bool, _ cell: CellModel, _ model: TranscriptModel)
        -> ToolCallState
    {
        guard last else { return .done }
        return model.agent(at: cell.index)?.status == .waiting ? .waiting : .running
    }

    /// The whole note, when it says more than the line's title.
    private var noteText: String? {
        guard case .note(let index) = step.narration, let cell = model.cell(at: index) else {
            return nil
        }
        let _ = cell.displayVersion
        let text = cell.text.trimmingCharacters(in: .whitespacesAndNewlines)
        let title = step.title.hasSuffix("…") ? String(step.title.dropLast()) : step.title
        return text.count > title.count + 2 ? text : nil
    }
}

/// The line of a step: the node, the title, the meta and the chevron right after the meta
/// (5.20), not at the column's far edge; the whole row takes the hover layer.
struct StepLine: View {
    let step: TraceStep
    let meta: String
    let isOpen: Bool
    /// Live or hovered: the title in `text`.
    let lifted: Bool
    /// A sub-agent's step: the chevron alone opens and folds it (the line opens the sheet).
    var toggle: (() -> Void)?
    @Environment(\.look) private var look

    /// The meta of a step's line: "3 actions · 0:08" when done, "live" while live, and
    /// nothing while one of its calls waits for approval: the diamond and the card below
    /// say it. One counting convention: the plan's place is the shelf's ("Step 4 of 5").
    static func meta(_ step: TraceStep) -> String {
        step.state == .waiting ? "" : step.meta()
    }

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            StepNode(state: step.state)
                .frame(width: 2 * StepView.railX)
            Text(step.title)
                .lowFont(.uiMedium)
                .foregroundStyle(look.color(lifted ? .text : .textMuted))
                .lineLimit(1)
                .truncationMode(.tail)
                .layoutPriority(-1)
            if !meta.isEmpty {
                Text(meta)
                    .lowFont(.micro, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .fixedSize()
            }
            AgentChevron(isOpen: isOpen, toggle: toggle)
            Spacer(minLength: 0)
        }
        .help(step.title)
    }
}

/// A step's node on the rail, 8 across: a ring when done, filled `accent` while live, the
/// `diamond_filled` glyph in `warning` while a call waits for approval, a cross in
/// `error_quiet` when its last call failed. A change of state cross-fades.
struct StepNode: View {
    let state: TraceStepState
    @Environment(\.look) private var look

    var body: some View {
        ZStack {
            switch state {
            case .done:
                Circle().strokeBorder(look.color(.textMuted), lineWidth: 1.25)
            case .live:
                Circle().fill(look.color(.accent))
            case .waiting:
                LowGlyph(.diamondFilled).foregroundStyle(look.color(.warning))
            case .failed:
                StepCross().stroke(
                    look.color(.errorQuiet), style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
            }
        }
        .frame(width: StepView.node, height: StepView.node)
        .id(state)
        .transition(.opacity)
        .animation(look.animation(.fast), value: state)
        .accessibilityHidden(true)
    }
}

/// The failed node's cross.
private struct StepCross: Shape {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        let r = rect.insetBy(dx: 1, dy: 1)
        p.move(to: CGPoint(x: r.minX, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX, y: r.maxY))
        p.move(to: CGPoint(x: r.maxX, y: r.minY))
        p.addLine(to: CGPoint(x: r.minX, y: r.maxY))
        return p
    }
}

/// The trace rail by one step: 1 pt at `StepView.railX`, from the step above (across
/// `above`, the gap between them) to just above the node, and from just below the node to
/// the step's foot when the rail goes on.
struct StepRail: Shape {
    var above: CGFloat
    var nodeY: CGFloat
    var below: Bool

    func path(in rect: CGRect) -> Path {
        var p = Path()
        let x = StepView.railX - 0.5
        let clear = StepView.node / 2 + 3
        if above > 0 {
            p.addRect(CGRect(x: x, y: -above, width: 1, height: max(0, above + nodeY - clear)))
        }
        if below {
            let top = nodeY + clear
            p.addRect(CGRect(x: x, y: top, width: 1, height: max(0, rect.maxY - top)))
        }
        return p
    }
}

/// A cell of a step's trace: a tool row (or its card), or reasoning.
struct TraceCellView: View {
    let model: TranscriptModel
    let cell: CellModel

    var body: some View {
        switch cell.kind {
        case .tool: ToolCellView(model: model, cell: cell)
        case .thinking: ReasoningRow(model: model, cell: cell)
        default: CellView(model: model, cell: cell)
        }
    }
}

/// A progress note drawn on its own (Tool steps › Each on its own row, or Open): a quiet
/// line in `small`. With steps, a note is its step's title instead.
struct NoteLine: View {
    let cell: CellModel
    @Environment(\.look) private var look

    var body: some View {
        let _ = cell.displayVersion
        Text(cell.text)
            .lowFont(.small)
            .foregroundStyle(look.color(.quiet))
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .accessibility(A11yDescriptor(.text, cell.text))
    }
}

private struct TracePulledKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// The pointer is over the step these trace rows belong to: they lift from `quiet` to
    /// `text_muted` (the focus pull, 1.7 #20).
    var tracePulled: Bool {
        get { self[TracePulledKey.self] }
        set { self[TracePulledKey.self] = newValue }
    }
}
