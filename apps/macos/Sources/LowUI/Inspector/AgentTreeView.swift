import AppKit
import LowModels
import LowProtocol
import SwiftUI

// The Agents tab's tree (plan-parallel-agents 4.3), drawn as a node-and-line diagram from
// `AgentsModel.rows()`: turn rows, sub-agent rows on elbows off a trunk, and each open
// sub-agent's steps on a rail of their own. One Tab stop; the arrows, Home and End move,
// Enter and Space open and close, and S, C and L stop, show in chat and open the log of the
// selected sub-agent (4.12); T, and a double-click on a sub-agent's row, open its
// transcript in the sub-agent sheet (ui-spec 6.1.6, 6.18). Above the turns, the
// "Background commands" section (plan-windows-shell 2.3): on a command's row S stops it, O
// shows its output (as a double-click does), C shows it in chat and L opens its log; S on
// the section stops all when two or more run.

extension AgentGlyph {
    /// The 12 pt glyph (4.3's table) where motion is reduced. Where it is not, what runs
    /// (`turns`) is the turning spinner instead.
    var glyph: Glyph {
        switch self {
        case .queued: .clock
        case .running: .ringDot
        case .waiting: .diamondFilled
        case .done: .check
        case .failed: .cross
        case .stopped: .dash
        case .spinner: .spinner
        }
    }

    /// Whether it is a sub-agent or a step at work, whose glyph turns unless motion is
    /// reduced.
    var turns: Bool { self == .running || self == .spinner }

    /// Its colour: `accent` only for what is live, `warning` with the diamond, the quiet
    /// roles for what ended.
    var role: ColorRole {
        switch self {
        case .queued, .stopped: .textMuted
        case .running, .spinner: .accent
        case .waiting: .warning
        case .done: .successQuiet
        case .failed: .errorQuiet
        }
    }
}

/// A sub-agent's or a step's glyph in a 16 column; a change cross-fades in `fast_ms`.
struct AgentGlyphView: View {
    let glyph: AgentGlyph
    @Environment(\.look) private var look

    var body: some View {
        ZStack {
            Group {
                if glyph.turns && TurningSpinner.turns(look) {
                    TurningSpinner()
                } else {
                    LowGlyph(glyph.glyph)
                }
            }
            .foregroundStyle(look.color(glyph.role))
            .id(glyph)
            .transition(.opacity)
        }
        .frame(width: look.scaled(16), height: look.fixed.statusGlyph)
        .animation(look.animation(.fast), value: glyph)
        .accessibilityHidden(true)
    }
}

/// The tree: its rows, one Tab stop, the keys of 4.12.
struct AgentTreeView: View {
    let model: AgentsModel
    let rows: [AgentTreeRow]
    @FocusState private var focused: Bool
    @Environment(\.look) private var look

    /// The tree's role and name (4.12: a list, "Sub-agents").
    static let descriptor = A11yDescriptor(.list, A11y.subAgents)

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(rows) { row in
                AgentTreeRowView(
                    row: row, isSelected: model.selected == row.key,
                    isFocused: focused && model.selected == row.key,
                    menu: AgentTreeView.menu(model, row),
                    select: { select(row) }, toggle: { toggle(row) },
                    openTranscript: AgentTreeView.opener(model, row),
                    command: row.proc.flatMap { ProcessesSection.command(model, $0) }
                )
                .id(row.key)
            }
        }
        .padding(.horizontal, Tokens.Space.sp4)
        .padding(.top, Tokens.Space.sp4)
        .padding(.bottom, Tokens.Space.sp8)
        .focusable(!rows.isEmpty, interactions: .activate)
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(keys: [
            .upArrow, .downArrow, .leftArrow, .rightArrow, .home, .end, .return, .space,
        ]) { press in
            AgentTreeView.key(press.key, model: model) ? .handled : .ignored
        }
        .onKeyPress(phases: .down) { press in
            guard press.modifiers.isDisjoint(with: [.command, .control, .option]) else {
                return .ignored
            }
            return AgentTreeView.letter(press.characters, model: model) ? .handled : .ignored
        }
        .accessibility(AgentTreeView.descriptor, grouping: .contain)
    }

    private func select(_ row: AgentTreeRow) {
        focused = true
        model.select(row.key)
        // A turn, the background commands' section and the earlier steps' row open and close
        // on a click.
        if row.kind == .turn || row.kind == .section || row.kind == .earlier {
            model.toggle(row.key)
        }
    }

    private func toggle(_ row: AgentTreeRow) {
        model.select(row.key)
        model.toggle(row.key)
    }

    /// A double-click on a sub-agent's row: it is selected and its transcript opens in the
    /// sub-agent sheet. `nil` for the other rows, which a double-click opens and closes.
    static func opener(_ model: AgentsModel, _ row: AgentTreeRow) -> (() -> Void)? {
        if row.kind == .process, let id = row.proc {
            // A background command's row: its output.
            return {
                model.select(row.key)
                model.showOutput(id)
            }
        }
        guard row.kind == .agent, let call = row.call else { return nil }
        return {
            model.select(row.key)
            model.openTranscript(call)
        }
    }

    /// An arrow, Home, End, Enter or Space with focus in the tree; whether it was taken.
    static func key(_ key: KeyEquivalent, model: AgentsModel) -> Bool {
        switch key {
        case .upArrow: model.move(.up)
        case .downArrow: model.move(.down)
        case .leftArrow: model.move(.left)
        case .rightArrow: model.move(.right)
        case .home: model.move(.home)
        case .end: model.move(.end)
        case .return, .space:
            guard let key = model.selected else { return false }
            model.toggle(key)
        default: return false
        }
        return true
    }

    /// T, S, C and L on a selected sub-agent or step: open its transcript in the sub-agent
    /// sheet, stop it, show it in chat, open its log.
    static func letter(_ characters: String, model: AgentsModel) -> Bool {
        if let key = model.selected, ProcessesSection.owns(key) {
            return ProcessesSection.letter(characters, key: key, model: model)
        }
        guard let key = model.selected, let call = AgentTreeRows.call(of: key) else {
            return false
        }
        switch characters.lowercased() {
        case "t": model.openTranscript(call)
        case "s":
            guard model.entry(call)?.node.status.isLive == true else { return false }
            model.stop(call)
        case "c": model.showInChat(call)
        case "l":
            guard let log = model.entry(call)?.node.log, model.entry(call)?.trace != .missing
            else { return false }
            AgentFiles.open(log)
        default: return false
        }
        return true
    }

    /// A sub-agent row's context menu (and a step's): Stop this sub-agent while it is live,
    /// Show in chat, Open log with Reveal and Copy path.
    static func menu(_ model: AgentsModel, _ row: AgentTreeRow) -> [MenuEntry] {
        if ProcessesSection.owns(row.key) { return ProcessesSection.menu(model, row) }
        guard let call = row.call, let entry = model.entry(call) else { return [] }
        var out: [MenuEntry] = []
        if entry.node.status.isLive {
            out.append(.item(MenuItem(A11y.stopThisSubAgent) { model.stop(call) }))
        }
        out.append(.item(MenuItem(A11y.showInChat) { model.showInChat(call) }))
        if let log = entry.node.log, entry.trace != .missing {
            out.append(.separator)
            out += AgentFiles.menu(log)
        }
        return out
    }
}

/// A sub-agent's log on disk: open it with the system's program for it, show it in the
/// Finder, copy its path.
enum AgentFiles {
    static let reveal = "Reveal in Finder"
    static let copyPath = "Copy path"

    @MainActor static func open(_ path: String) {
        NSWorkspace.shared.open(URL(fileURLWithPath: path))
    }

    @MainActor static func menu(_ path: String) -> [MenuEntry] {
        [
            .item(MenuItem(A11y.openLog) { open(path) }),
            .item(
                MenuItem(reveal) {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
                }),
            .item(
                MenuItem(copyPath) {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(path, forType: .string)
                }),
        ]
    }
}

/// One row of the tree (4.3). Turn: `row` high, its chevron, "Turn 6" and its time. A
/// sub-agent: `agent_row` high (one line in compact density), its glyph on the elbow, the
/// task with its time and under it what it does. A step: 22 [20], the trace row's verb and
/// argument and details. "Show 9 earlier steps" in `accent`. Hover takes the `hover` layer;
/// selected, the `selected` layer and a 2 pt `accent` rail at the left edge.
struct AgentTreeRowView: View {
    let row: AgentTreeRow
    let isSelected: Bool
    let isFocused: Bool
    let menu: [MenuEntry]
    let select: () -> Void
    let toggle: () -> Void
    /// A sub-agent's row: a double-click opens its transcript (6.1.6); a background
    /// command's, its output.
    var openTranscript: (() -> Void)?
    /// A background command's row: its command, under its label (`nil` when the title is
    /// the command).
    var command: String?
    @State private var hovered = false
    @Environment(\.look) private var look

    /// From the row's left edge: the trunk, the end of a sub-agent's elbow, where a
    /// sub-agent's glyph column starts, its steps' rail, and where a step's glyph starts.
    static let trunkX: CGFloat = 16
    static let elbowEnd: CGFloat = 24
    static let agentLeading: CGFloat = 28
    static let stepRailX: CGFloat = 36
    static let stepLeading: CGFloat = 48
    static let earlierLeading: CGFloat = 72

    /// The row's height for its kind.
    static func height(_ kind: AgentRowKind, look: Look) -> CGFloat {
        switch kind {
        case .turn, .section: look.size.row
        case .agent, .process: look.size.agentRow
        case .step, .earlier: look.scaled(look.density == .compact ? 20 : 22)
        }
    }

    /// The row's role, name, value and state (4.12).
    static func descriptor(_ row: AgentTreeRow, isSelected: Bool) -> A11yDescriptor {
        var state: A11yState = isSelected ? .selected : []
        switch row.open {
        case true?: state.insert(.expanded)
        case false?: state.insert(.collapsed)
        case nil: break
        }
        return A11yDescriptor(
            row.kind == .earlier ? .button : .row, row.name, value: row.value, state: state)
    }

    var body: some View {
        let height = AgentTreeRowView.height(row.kind, look: look)
        content
            .frame(height: height)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                AppearanceBackground(
                    appearance: RowLook.appearance(
                        state: ControlState(isHovered: hovered, isSelected: isSelected),
                        highContrast: look.palette.highContrast),
                    corner: Tokens.Radius.sm)
            }
            .overlay(alignment: .leading) {
                if isSelected {
                    Rectangle()
                        .fill(look.color(.accent))
                        .frame(width: Tokens.Stroke.focus)
                        .accessibilityHidden(true)
                }
            }
            .background(alignment: .topLeading) {
                AgentRails(row: row)
                    .fill(look.color(.borderSubtle))
                    .allowsHitTesting(false)
            }
            .focusRing(isFocused, corner: Tokens.Radius.sm, inside: true)
            .contentShape(Rectangle())
            .onTapGesture(count: 2) {
                if let openTranscript {
                    openTranscript()
                } else if row.open != nil {
                    toggle()
                }
            }
            .onTapGesture { select() }
            .onHover { hovered = $0 }
            .help(tooltip)
            .lowContextMenu(menu)
            .accessibility(AgentTreeRowView.descriptor(row, isSelected: isSelected))
            .accessibilityAction { select() }
    }

    /// The tooltip: in compact density a sub-agent's second line moves here.
    private var tooltip: String {
        switch row.kind {
        case .agent:
            look.density == .compact ? "\(row.title)\n\(row.doing)" : row.title
        case .process:
            [row.title, command ?? "", row.doing].filter { !$0.isEmpty }.joined(separator: "\n")
        case .step: [row.title, row.doing].filter { !$0.isEmpty }.joined(separator: " · ")
        case .turn, .section, .earlier: ""
        }
    }

    @ViewBuilder private var content: some View {
        switch row.kind {
        case .turn, .section: turn
        case .agent: agent
        case .process: process
        case .step: step
        case .earlier: earlier
        }
    }

    private var chevron: some View {
        DisclosureChevron(isOpen: row.open == true, inherit: true)
            .foregroundStyle(look.color(.textDisabled))
            .contentShape(Rectangle())
            .onTapGesture { toggle() }
    }

    private var turn: some View {
        HStack(spacing: Tokens.Space.sp8) {
            chevron
            Text(row.title)
                .lowFont(.smallStrong)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
            Spacer(minLength: Tokens.Space.sp8)
            Text(row.meta)
                .lowFont(.micro, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .fixedSize()
        }
        .padding(.leading, Tokens.Space.sp8)
        .padding(.trailing, Tokens.Space.sp8)
    }

    private var agent: some View {
        let compact = look.density == .compact
        let waiting = row.glyph == .waiting
        return HStack(spacing: Tokens.Space.sp8) {
            AgentGlyphView(glyph: row.glyph ?? .queued)
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                    Text(row.title)
                        .lowFont(isSelected ? .uiMedium : .ui)
                        .foregroundStyle(look.color(isSelected ? .textStrong : .text))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if !row.meta.isEmpty {
                        Text(row.meta)
                            .lowFont(.micro, tabular: true)
                            .foregroundStyle(look.color(.textMuted))
                            .lineLimit(1)
                            .fixedSize()
                    }
                }
                if !compact {
                    Text(row.doing)
                        .lowFont(.small, tabular: true)
                        .foregroundStyle(look.color(waiting ? .text : .quiet))
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            if row.open != nil {
                chevron
            }
        }
        .padding(.leading, AgentTreeRowView.agentLeading)
        .padding(.trailing, Tokens.Space.sp8)
    }

    /// A background command (plan-windows-shell 2.3): its glyph, its label (or its command
    /// in `code_small`) with its id at the right, and under it the command after a label,
    /// then its state ("running · 3:12 · 42 lines"). One line in compact density.
    private var process: some View {
        let compact = look.density == .compact
        return HStack(spacing: Tokens.Space.sp8) {
            AgentGlyphView(glyph: row.glyph ?? .running)
            VStack(alignment: .leading, spacing: Tokens.Space.sp2) {
                HStack(alignment: .firstTextBaseline, spacing: Tokens.Space.sp8) {
                    Text(row.title)
                        .lowFont(command == nil ? .codeSmall : (isSelected ? .uiMedium : .ui))
                        .foregroundStyle(look.color(isSelected ? .textStrong : .text))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Text(row.meta)
                        .lowFont(.micro, tabular: true)
                        .foregroundStyle(look.color(.textMuted))
                        .lineLimit(1)
                        .fixedSize()
                }
                if !compact {
                    HStack(spacing: Tokens.Space.sp8) {
                        if let command {
                            Text(command)
                                .lowFont(.codeSmall)
                                .foregroundStyle(look.color(.quiet))
                                .lineLimit(1)
                                .truncationMode(.tail)
                                .layoutPriority(-1)
                        }
                        Text(row.doing)
                            .lowFont(.small, tabular: true)
                            .foregroundStyle(look.color(.quiet))
                            .lineLimit(1)
                            .fixedSize()
                        Spacer(minLength: 0)
                    }
                }
            }
        }
        .padding(.leading, AgentTreeRowView.agentLeading)
        .padding(.trailing, Tokens.Space.sp8)
    }

    private var step: some View {
        let (verb, argument) = ToolStep.verbAndArgument(row.title)
        return HStack(spacing: Tokens.Space.sp8) {
            AgentGlyphView(glyph: row.glyph ?? .done)
            Text(verb)
                .lowFont(.codeSmall, weight: .semibold)
                .foregroundStyle(look.color(.tool))
                .lineLimit(1)
                .fixedSize()
            if !argument.isEmpty {
                Text(argument)
                    .lowFont(.codeSmall)
                    .foregroundStyle(look.color(.quiet))
                    .lineLimit(1)
                    .truncationMode(ToolStep.pathVerbs.contains(verb) ? .middle : .tail)
                    .layoutPriority(-1)
            }
            Spacer(minLength: Tokens.Space.sp4)
            if !row.doing.isEmpty {
                Text(row.doing)
                    .lowFont(.small, tabular: true)
                    .foregroundStyle(look.color(.textMuted))
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        .padding(.leading, AgentTreeRowView.stepLeading)
        .padding(.trailing, Tokens.Space.sp8)
    }

    private var earlier: some View {
        Text(row.title)
            .lowFont(.small)
            .foregroundStyle(look.color(.accent))
            .lineLimit(1)
            .padding(.leading, AgentTreeRowView.earlierLeading)
            .padding(.trailing, Tokens.Space.sp8)
    }
}

/// The lines a row draws (4.3), 1 pt: a sub-agent's piece of the trunk (to its middle when
/// it is the last) and its elbow; under an open sub-agent, its steps' rail from its glyph;
/// a step's piece of the trunk while sub-agents follow, and of its sub-agent's rail.
struct AgentRails: Shape {
    let row: AgentTreeRow

    func path(in rect: CGRect) -> Path {
        var p = Path()
        let w = Tokens.Stroke.hairline
        let mid = rect.height / 2
        func vertical(_ x: CGFloat, from y0: CGFloat, to y1: CGFloat) {
            guard y1 > y0 else { return }
            p.addRect(CGRect(x: x - w / 2, y: y0, width: w, height: y1 - y0))
        }
        switch row.kind {
        case .turn, .section:
            break
        case .agent, .process:
            let trunk = AgentTreeRowView.trunkX
            vertical(trunk, from: 0, to: row.last ? mid : rect.height)
            p.addRect(
                CGRect(
                    x: trunk, y: mid - w / 2, width: AgentTreeRowView.elbowEnd - trunk, height: w))
            if row.open == true {
                // Its steps hang off a rail that starts under its glyph.
                vertical(AgentTreeRowView.stepRailX, from: mid + 8, to: rect.height)
            }
        case .step, .earlier:
            if row.rails.first == true {
                vertical(AgentTreeRowView.trunkX, from: 0, to: rect.height)
            }
            vertical(AgentTreeRowView.stepRailX, from: 0, to: row.last ? mid : rect.height)
        }
        return p
    }
}
