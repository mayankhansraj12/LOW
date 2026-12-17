import LowModels
import LowProtocol
import SwiftUI

extension ToolCallState {
    /// The component's state for the glyph (5.9).
    var glyphState: ToolState {
        switch self {
        case .running: .running
        case .waiting: .waiting
        case .done: .done
        case .failed: .failed
        case .denied: .denied
        case .stopped: .stopped
        }
    }

    /// The colour of the details: `warning` while it waits; `text_muted` otherwise, a
    /// failure's detail ("exit 101") included: a failed call is a log line (5.20).
    var detailsRole: ColorRole {
        switch self {
        case .waiting: .warning
        case .running, .done, .failed, .denied, .stopped: .textMuted
        }
    }
}

/// The line of a tool row (5.20): the state's glyph in a 16 column, 8, the verb in
/// `code_small` at weight 600 and the `tool` colour, 8, the argument in `code_small` and
/// `text` on one line (paths cut in the middle), 8, the details in `small`, and a
/// chevron 12 in `text_disabled` at the right edge when there is output to show.
struct ToolLine: View {
    let verb: String
    let argument: String
    let state: ToolCallState
    let details: String
    var counts: DiffCounts?
    let hasOutput: Bool
    let isOpen: Bool
    /// While it runs, the details count the time from here, once a second.
    var startedAt: Date?
    /// The clock `startedAt` was read from.
    var now: () -> Date = Date.init
    var middle = false
    /// Said before the time while it runs: a sub-agent's newest step.
    var runningPrefix: String?
    /// What a command does (`bash`'s `description`): said in place of the verb, the
    /// command after it (5.20).
    var label: String?
    /// A web search's row: the argument is words (its query), in `small` rather than code,
    /// and the parts are joined by ` · ` ("Searched the web · rust 2027 edition · 5
    /// results").
    var prose = false
    @Environment(\.look) private var look
    /// The step this row is in is hovered: the argument lifts (1.7 #20).
    @Environment(\.tracePulled) private var pulled

    var body: some View {
        HStack(spacing: Tokens.Space.sp8) {
            StatusGlyph(tool: state.glyphState)
                .foregroundStyle(look.color(.textMuted))
            if let label, !label.isEmpty {
                Text(label)
                    .lowFont(.small, weight: .medium)
                    .foregroundStyle(look.color(.tool))
                    .lineLimit(1)
                    .layoutPriority(1)
            } else {
                Text(verb)
                    .lowFont(.codeSmall, weight: .semibold)
                    .foregroundStyle(look.color(.tool))
                    .lineLimit(1)
                    .fixedSize()
            }
            if prose && !argument.isEmpty { dot }
            if !argument.isEmpty {
                // The trace recedes: the argument in `quiet` (5.20, level 3); in a hovered
                // step, `text_muted`.
                Text(argument)
                    .lowFont(prose ? .small : .codeSmall)
                    .foregroundStyle(look.color(pulled ? .textMuted : .quiet))
                    .lineLimit(1)
                    .truncationMode(middle ? .middle : .tail)
                    .layoutPriority(-1)
            }
            if prose && !details.isEmpty && state != .waiting && state != .running { dot }
            detailsView
                .lowFont(.small, tabular: true)
                .lineLimit(1)
                .fixedSize()
            Spacer(minLength: 0)
            if hasOutput {
                DisclosureChevron(isOpen: isOpen, inherit: true)
                    .foregroundStyle(look.color(.textDisabled))
            }
        }
        .help(argument.isEmpty ? verb : "\(verb) \(argument)")
    }

    /// The ` · ` between a search row's parts, in `quiet`.
    private var dot: some View {
        Text("\u{00b7}")
            .lowFont(.small)
            .foregroundStyle(look.color(.quiet))
            .fixedSize()
            .padding(.horizontal, -Tokens.Space.sp4)
            .accessibilityHidden(true)
    }

    @ViewBuilder private var detailsView: some View {
        if state == .running, let startedAt {
            // The time so far, once a second, only while the tool runs (3.8).
            TimelineView(.periodic(from: startedAt, by: 1)) { _ in
                let time = TranscriptFormat.elapsed(now().timeIntervalSince(startedAt))
                Text(runningPrefix.map { "\($0) · \(time)" } ?? time)
                    .foregroundStyle(look.color(.textMuted))
            }
        } else if let counts {
            HStack(spacing: Tokens.Space.sp4) {
                ForEach(
                    FileRow.counts(added: counts.added, removed: counts.removed, quiet: true),
                    id: \.0
                ) {
                    text, role in
                    Text(text).foregroundStyle(look.color(role))
                }
            }
        } else if !details.isEmpty && state != .waiting {
            // A call that waits says nothing more: the card is directly below (5.20).
            Text(details).foregroundStyle(look.color(state.detailsRole))
        }
    }
}

/// A tool call: a row, or opened, a card with its output (5.20).
struct ToolCellView: View {
    let model: TranscriptModel
    let cell: CellModel
    @Environment(\.look) private var look
    @Environment(\.transcriptProbe) private var probe

    var body: some View {
        let _ = cell.displayVersion
        let _ = probe?.drew(cell.index)
        if let row = ToolRowInfo(model, cell, now: model.now()) {
            if row.verb == ToolStep.task, let node = model.agent(at: cell.index) {
                // A sub-agent with its node: its line, opened its report (4.4).
                AgentCellView(model: model, cell: cell, row: row, node: node)
            } else if row.isOpen {
                // The card's header is the row, so the card reveals below it (1.7 #4).
                ToolCard(model: model, cell: cell, row: row)
                    .transition(.asymmetric(insertion: .reveal, removal: .identity))
            } else {
                TranscriptDisclosureRow(
                    TranscriptA11y.tool(row), height: look.size.toolRow,
                    action: { if row.hasOutput { model.toggle(cell) } }
                ) {
                    ToolLine(row: row, cell: cell, model: model)
                }
                .lowContextMenu(ToolCellView.menu(model, cell, row))
            }
        }
    }

    /// The tool's context menu (7.5): Open (Close), Copy command, Copy path or (an MCP
    /// tool's) Copy name, Copy output; then the block's reference items.
    static func menu(_ model: TranscriptModel, _ cell: CellModel, _ row: ToolRowInfo)
        -> [MenuEntry]
    {
        var entries: [MenuEntry] = []
        if row.hasOutput {
            entries.append(.item(MenuItem(row.isOpen ? "Close" : "Open") { model.toggle(cell) }))
        }
        if row.search != nil {
            // A search has no command or path to copy; its results are its output.
            if row.hasOutput {
                entries.append(.item(MenuItem(TranscriptA11y.copyOutput) { model.copy(cell.text) }))
            }
            return BlockMenu.after(entries, model, cell)
        }
        if !row.argument.isEmpty {
            entries.append(.item(MenuItem(copyLabel(verb: row.verb)) { model.copy(row.argument) }))
        }
        if row.hasOutput {
            entries.append(
                .item(
                    MenuItem(TranscriptA11y.copyOutput) {
                        model.copy(cell.fullText ?? cell.text)
                    }))
        }
        return BlockMenu.after(entries, model, cell)
    }

    /// What copying a row's argument is called: its path, its command, or for an MCP
    /// tool, its name (`github:search_issues`).
    static func copyLabel(verb: String) -> String {
        if ToolStep.pathVerbs.contains(verb) { return TranscriptA11y.copyPath }
        return verb == ToolStep.mcp ? "Copy name" : "Copy command"
    }
}

extension ToolLine {
    /// The details of a `bash` row that started a background command: "started · b1", or
    /// "background · b2" for a call the user moved there (plan-windows-shell 2.3); else
    /// the row's own.
    @MainActor static func details(_ row: ToolRowInfo, cell: CellModel, model: TranscriptModel)
        -> String
    {
        guard row.verb == "bash", row.state != .running,
            let p = model.process(atCell: cell.index)
        else { return row.details }
        return SessionSandboxWords.withMark(
            ProcessWords.tag(p.id, moved: ProcessWords.moved(cell.fullText ?? cell.text)),
            model.outsideMark(cell, state: row.state))
    }

    /// The line of a tool cell's row.
    init(row: ToolRowInfo, cell: CellModel, model: TranscriptModel, isOpen: Bool? = nil) {
        self.init(
            verb: row.verb, argument: row.argument, state: row.state,
            details: ToolLine.details(row, cell: cell, model: model),
            counts: row.counts, hasOutput: row.hasOutput, isOpen: isOpen ?? row.isOpen,
            startedAt: cell.startedAt, now: model.now,
            middle: ToolStep.pathVerbs.contains(row.verb),
            runningPrefix: row.verb == ToolStep.task ? ToolDetails.taskStep(cell.text) : nil,
            label: row.search != nil ? row.verb : cell.label, prose: row.search != nil)
    }
}

/// The open form of a tool row (5.20): a card whose header is the row, 32 high, and whose
/// body is the output in `code_small` and `text_muted`, at most 12 lines high, then
/// scrolling. A running tool shows its last 6 lines; a failed one, its last 12. A foot
/// says when the output is longer than what is here, or was capped.
struct ToolCard: View {
    let model: TranscriptModel
    let cell: CellModel
    let row: ToolRowInfo
    @Environment(\.look) private var look

    /// The lines the body shows: a tool that runs, its last 6; one that failed, its last
    /// 12; one the user opened, all that is here.
    static func shownLines(_ text: String, state: ToolCallState, userOpened: Bool) -> [Substring] {
        var lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        if lines.last?.isEmpty == true { lines.removeLast() }
        if userOpened { return lines }
        switch state {
        case .running: return Array(lines.suffix(Tokens.Limits.toolLiveLines))
        case .failed: return Array(lines.suffix(Tokens.Limits.toolFailedLines))
        case .waiting, .done, .denied, .stopped: return lines
        }
    }

    /// The foot's words when only the tail is here: "212 lines · the last 60 shown", or,
    /// while the whole output's length is not known, "The last 60 lines shown".
    static func tail(_ lines: Int, of total: Int? = nil) -> String {
        guard let total, total > lines else {
            return "The last \(TranscriptFormat.count(lines)) lines shown"
        }
        return
            "\(TranscriptFormat.count(total)) lines · the last \(TranscriptFormat.count(lines)) shown"
    }

    /// The foot's words when the output was capped.
    static func capped(_ path: String) -> String {
        "Capped to save context. Full output: \(path)"
    }

    var body: some View {
        let text = cell.fullText ?? cell.text
        let lines = ToolCard.shownLines(text, state: row.state, userOpened: cell.isOpen == true)
        let lineHeight = look.lineHeight(.codeSmall)
        let reach = TranscriptDisclosureRow<EmptyView>.reach
        Card {
            // The row's hover layer reaches `reach` past its label: inside the card it fills
            // the header, whose padding is 0 10 0 6 (5.20).
            TranscriptDisclosureRow(
                TranscriptA11y.tool(row), height: look.scaled(32), action: { model.toggle(cell) }
            ) {
                ToolLine(row: row, cell: cell, model: model, isOpen: true)
                    .padding(.leading, Tokens.Space.sp6 - reach)
                    .padding(.trailing, ToolCard.headerTrailing - reach)
            }
            .padding(.horizontal, reach)
            .lowContextMenu(ToolCellView.menu(model, cell, row))
            CardDivider()
            if let search = row.search {
                // A search shows its results as links, not its text (5.20).
                SearchResults(results: search.results ?? [])
            } else if row.verb == "edit" || row.verb == "write",
                ToolDetails.diffCounts(text) != nil
            {
                // `edit` and `write` show their diff in the diff view (5.20, 5.23).
                DiffView(
                    unified: text, path: row.argument,
                    maxVisibleLines: Tokens.Limits.toolOutputLines)
            } else if lines.count > Tokens.Limits.toolOutputLines {
                // Taller than 12 lines: it scrolls inside the card.
                ScrollView([.vertical, .horizontal]) {
                    outputText(lines)
                }
                .frame(
                    height: CGFloat(Tokens.Limits.toolOutputLines) * lineHeight
                        + Tokens.Space.sp8 + CodeBlockView.bodyPadding)
            } else {
                SidewaysScroll { outputText(lines) }
            }
            if row.search == nil, let foot = ToolCard.foot(cell) {
                CardDivider()
                footRow(foot, lines: lines.count)
            }
            if row.verb == "bash", let process = ToolCard.process(model, cell, row) {
                CardDivider()
                processRow(process)
            }
        }
    }

    /// The background part of a `bash` card (plan-windows-shell 2.3): the command it
    /// started, or the running call that can move there.
    enum Process: Hashable {
        /// "Started in the background · b1", with Show output (the command's `bash` call).
        case started(id: String, call: String)
        /// "Keep running in the background" (`Op.backgroundCall`) on a running call.
        case canMove(call: String)
    }

    @MainActor static func process(_ model: TranscriptModel, _ cell: CellModel, _ row: ToolRowInfo)
        -> Process?
    {
        if let p = model.process(atCell: cell.index) { return .started(id: p.id, call: p.call) }
        if row.state == .running, !model.isGuest,
            let call = model.foregroundCall(atCell: cell.index)
        {
            return .canMove(call: call)
        }
        return nil
    }

    private func processRow(_ process: Process) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            switch process {
            case .started(let id, let call):
                Text(ProcessWords.card(id)).lineLimit(1)
                Spacer(minLength: 0)
                LowButton(ProcessWordsText.showOutput, variant: .ghost, size: .small) {
                    model.showProcess(call: call)
                }
            case .canMove(let call):
                Spacer(minLength: 0)
                LowButton(ProcessWordsText.keepRunning, variant: .ghost, size: .small) {
                    model.background(call: call)
                }
            }
        }
        .lowFont(.small)
        .foregroundStyle(look.color(.textMuted))
        .padding(.leading, ToolCard.bodyLeading)
        .padding(.trailing, Tokens.Space.sp4)
        .frame(height: look.scaled(28))
    }

    /// What the foot says, if the card has one.
    enum Foot: Hashable {
        /// The output was capped: where all of it was saved.
        case capped(String)
        /// Only its tail is here: "Show all" fetches the rest.
        case tail(loading: Bool)
    }

    static func foot(_ cell: CellModel) -> Foot? {
        if let spilled = cell.summary?.spilled { return .capped(spilled) }
        if cell.isCut && cell.fullTextState != .loaded && !cell.streaming {
            return .tail(loading: cell.fullTextState == .loading)
        }
        return nil
    }

    /// The body's text, padded 8 12 10 30 so it starts under the verb (5.20).
    private func outputText(_ lines: [Substring]) -> some View {
        output(lines)
            .lowFont(.codeSmall)
            .fixedSize()
            .textSelection(.enabled)
            .padding(.top, Tokens.Space.sp8)
            .padding(.trailing, Tokens.Space.sp12)
            .padding(.bottom, CodeBlockView.bodyPadding)
            .padding(.leading, ToolCard.bodyLeading)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The output in `quiet` (5.20: the card's body).
    private func output(_ lines: [Substring]) -> Text {
        Text(lines.joined(separator: "\n")).foregroundColor(look.color(.quiet))
    }

    private func footRow(_ foot: Foot, lines: Int) -> some View {
        HStack(spacing: Tokens.Space.sp8) {
            switch foot {
            case .capped(let path):
                Text(ToolCard.capped(path)).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 0)
                LowButton(TranscriptA11y.copyPath, variant: .ghost, size: .small) {
                    model.copy(path)
                }
            case .tail(let loading):
                Text(ToolCard.tail(lines, of: cell.lines))
                Spacer(minLength: 0)
                LowButton("Show all", variant: .ghost, size: .small, isLoading: loading) {
                    Task { await model.loadFullText(cell) }
                }
            }
        }
        .lowFont(.small)
        .foregroundStyle(look.color(.textMuted))
        .padding(.leading, ToolCard.bodyLeading)
        .padding(.trailing, Tokens.Space.sp4)
        .frame(height: look.scaled(28))
    }

    /// The body starts under the verb: 30 in (5.20).
    static let bodyLeading: CGFloat = 30
    /// The header's padding at the right (5.20: 0 10 0 6).
    static let headerTrailing: CGFloat = 10
}

/// A sub-agent's line in the transcript (plan-parallel-agents 4.4; ui-spec 5.27): a trace
/// row whose name is the task in `ui` `text`, then its details in `small` `text_muted`,
/// tabular ("grep Token:: src · 0:42", "waiting for approval", "12 steps · 48K tok · 32.0
/// s", "failed · …"). A click, Enter or Space opens its transcript in the sub-agent sheet
/// (6.18). A finished one's report card opens and closes by the line's chevron (hit area
/// `hit_min`) and by "Show report" in its menu; the card's foot: "Report · 2 lines", "Open
/// transcript", "Show in Agents", "Open log". Its context menu: Open transcript, Show
/// report (once it ended), Show in Agents, Stop this sub-agent (while live), Open log,
/// Copy report.
struct AgentCellView: View {
    let model: TranscriptModel
    let cell: CellModel
    let row: ToolRowInfo
    let node: AgentView
    @Environment(\.look) private var look

    /// The glyph of a sub-agent's line (4.4's table): the spinner while it runs, turning
    /// unless motion is reduced.
    static func glyph(_ node: AgentView) -> AgentGlyph {
        node.status == .running ? .spinner : AgentWords.glyph(node.status)
    }

    /// Its report, once it ended: the `task` cell's output after the steps.
    static func report(_ cell: CellModel, _ node: AgentView) -> String? {
        guard !node.status.isLive else { return nil }
        return AgentWords.report(cell.fullText ?? cell.text, streaming: cell.streaming)
    }

    /// Role, name and value (4.12): "Sub-agent: {task}", its words as spoken.
    static func descriptor(_ node: AgentView, nowMs: Int, isOpen: Bool, opens: Bool)
        -> A11yDescriptor
    {
        A11yDescriptor(
            .button, AgentWordsText.name(node.title),
            value: AgentWords.node(node, nowMs: nowMs).value,
            state: opens ? (isOpen ? .expanded : .collapsed) : [])
    }

    var body: some View {
        let report = AgentCellView.report(cell, node)
        let opens = report != nil
        let isOpen = opens && model.isOpen(cell)
        let call = node.call
        let line = TranscriptDisclosureRow(
            AgentCellView.descriptor(
                node, nowMs: AgentCellView.nowMs(model), isOpen: isOpen, opens: opens),
            height: look.size.toolRow, action: { AgentCellView.open(model, cell, call) }
        ) {
            AgentLine(
                model: model, node: node, isOpen: opens ? isOpen : nil,
                toggle: opens ? { model.toggle(cell) } : nil)
        }
        .lowContextMenu(AgentCellView.menu(model, node, report: report, cell: cell))
        if isOpen, let report {
            Card {
                line
                CardDivider()
                Text(report)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.text))
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .padding(.vertical, Tokens.Space.sp8)
                    .padding(.leading, ToolCard.bodyLeading)
                    .padding(.trailing, Tokens.Space.sp12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                CardDivider()
                foot(report)
            }
            .transition(.asymmetric(insertion: .reveal, removal: .identity))
        } else {
            line
        }
    }

    /// A click, Enter or Space on the line: its transcript in the sub-agent sheet. In a
    /// guest, which opens no sheet, its report card as before.
    @MainActor static func open(_ model: TranscriptModel, _ cell: CellModel, _ call: String) {
        if model.isGuest {
            model.toggle(cell)
        } else {
            model.openAgent(call)
        }
    }

    /// The report card's foot, 28 high: "Report · 2 lines", then the links.
    private func foot(_ report: String) -> some View {
        let lines = report.split(separator: "\n", omittingEmptySubsequences: false).count
        return HStack(spacing: Tokens.Space.sp8) {
            Text("Report · " + (lines == 1 ? "1 line" : "\(lines) lines"))
            Spacer(minLength: 0)
            if !model.isGuest {
                LowButton(AgentSheetText.openTranscript, variant: .ghost, size: .small) {
                    model.openAgent(node.call)
                }
            }
            LowButton(AgentWordsText.showInAgents, variant: .ghost, size: .small) {
                model.showAgent(node.call)
            }
            if let log = node.log {
                LowButton(AgentWordsText.openLog, variant: .ghost, size: .small) {
                    AgentFiles.open(log)
                }
            }
        }
        .lowFont(.small)
        .foregroundStyle(look.color(.textMuted))
        .padding(.leading, ToolCard.bodyLeading)
        .padding(.trailing, Tokens.Space.sp4)
        .frame(height: look.scaled(28))
    }

    /// Now on the transcript's clock, in Unix ms.
    @MainActor static func nowMs(_ model: TranscriptModel) -> Int {
        Int((model.now().timeIntervalSince1970 * 1000).rounded())
    }

    /// Open transcript · Show report (once it ended) · Show in Agents · Stop this sub-agent
    /// (while live) · Open log · Copy report.
    @MainActor static func menu(
        _ model: TranscriptModel, _ node: AgentView, report: String?, cell: CellModel? = nil
    ) -> [MenuEntry] {
        let call = node.call
        var out: [MenuEntry] = []
        if !model.isGuest {
            out.append(.item(MenuItem(AgentSheetText.openTranscript) { model.openAgent(call) }))
        }
        if report != nil, let cell {
            out.append(.item(MenuItem(AgentSheetText.showReport) { model.setOpen(cell, true) }))
        }
        out.append(.item(MenuItem(AgentWordsText.showInAgents) { model.showAgent(call) }))
        if node.status.isLive {
            out.append(.item(MenuItem(AgentWordsText.stopAgent) { model.stopAgent(call) }))
        }
        if let log = node.log {
            out.append(.item(MenuItem(AgentWordsText.openLog) { AgentFiles.open(log) }))
        }
        if let report {
            out.append(.item(MenuItem(AgentWordsText.copyReport) { model.copy(report) }))
        }
        return out
    }
}

/// The line itself: the glyph in a 16 column, the task, the details; the time ticks once a
/// second only while it runs. The chevron, with a report to show, opens and closes it over
/// a `hit_min` square: the rest of the line opens the sub-agent sheet.
struct AgentLine: View {
    let model: TranscriptModel
    let node: AgentView
    /// `nil`: nothing to open.
    let isOpen: Bool?
    /// The chevron's click: the report card opens or closes.
    var toggle: (() -> Void)?
    @Environment(\.look) private var look

    var body: some View {
        if node.status == .running {
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                content(nowMs: AgentCellView.nowMs(model))
            }
        } else {
            content(nowMs: AgentCellView.nowMs(model))
        }
    }

    private func content(nowMs: Int) -> some View {
        let words = AgentWords.node(node, nowMs: nowMs)
        return HStack(spacing: Tokens.Space.sp8) {
            AgentGlyphView(glyph: AgentCellView.glyph(node))
            Text(node.title)
                .lowFont(.ui)
                .foregroundStyle(look.color(.text))
                .lineLimit(1)
                .truncationMode(.tail)
                .layoutPriority(-1)
            Text(words.rowDetails)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .fixedSize()
            Spacer(minLength: 0)
            if let isOpen {
                AgentChevron(isOpen: isOpen, toggle: toggle)
            }
        }
        .help(AgentWordsText.title(node.title))
    }
}

/// The chevron at the end of a sub-agent's line, 12 in `text_disabled`: a click on it, over
/// a `hit_min` square, opens or closes what is under the line (its report, or a sub-agent
/// step's trace) rather than the line's own action, which opens the sub-agent sheet
/// (6.18). Assistive technology and the keys reach the line; its menu has "Show report".
struct AgentChevron: View {
    let isOpen: Bool
    let toggle: (() -> Void)?
    @Environment(\.look) private var look

    var body: some View {
        let chevron = DisclosureChevron(isOpen: isOpen, inherit: true)
            .foregroundStyle(look.color(.textDisabled))
        if let toggle {
            let side = look.scaled(12)
            chevron
                .frame(width: side, height: side)
                .hitTarget(width: side, height: side, look: look)
                .onTapGesture {
                    withAnimation(look.animation(.base)) { toggle() }
                }
                .accessibilityHidden(true)
        } else {
            chevron
        }
    }
}
