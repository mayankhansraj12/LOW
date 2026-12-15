import LowModels
import LowProtocol
import SwiftUI

/// The Agents tab (plan-parallel-agents 4.3, ui-spec 6.1.6), top to bottom:
///
/// - The head, 40 high: the session as the tree's root (`ring_dot` in `accent` while a turn
///   runs, else a ring in `text_muted`), its title, and at the right "2 working · 1 waiting
///   · 1 queued" while live, "5 sub-agents in 2 turns" after.
/// - The tree (`AgentTreeView`): its content's height, at most half the panel while a row
///   is selected; it scrolls.
/// - The detail of the selected sub-agent or step, which scrolls, and the foot, 44 high:
///   "Stop this sub-agent" at the left while it is live; "Open transcript" (a sub-agent's
///   row: the sub-agent sheet, ui-spec 6.18), "Show in chat" and "Open log" at the right.
///
/// Above the turns, the "Background commands" section (plan-windows-shell 2.3,
/// `ProcessesSection`): a selected command's detail and foot take the place of a
/// sub-agent's.
///
/// Without a sub-agent or a background command, the empty state. Times change once a
/// second only while one is live and the turn runs, or a background command runs; otherwise
/// nothing here asks for a frame.
struct AgentsPanel: View {
    let model: AgentsModel
    @State private var treeHeight: CGFloat = 0
    @Environment(\.look) private var look

    /// The Agents tab's value while a sub-agent is live (4.12).
    static let liveValue = "live"
    /// The head's height and the foot's (the Plan tab's).
    static let headHeight: CGFloat = 40
    static let footHeight: CGFloat = 44

    /// The tab asked for in a session without a sub-agent (4.9).
    static var empty: some View { empty(nil) }

    /// The tab without a sub-agent (4.9): none yet, or why the session's model is not
    /// offered sub-agents, with "Open Settings".
    static func empty(_ model: AgentsModel?) -> some View {
        let words =
            model?.emptyWords ?? (title: AgentWordsText.empty, line: AgentWordsText.emptyLine)
        let off = model.map { $0.off != nil && $0.off != .unknown } ?? false
        return EmptyState(
            words.title, message: words.line, icon: .agents,
            secondary: off
                ? EmptyStateAction(AgentWordsText.openSettings) { model?.openSettings() } : nil
        )
        .accessibility(
            EmptyState.descriptor(words.title, message: words.line), grouping: .contain)
    }

    /// The tree's clock runs: a turn runs and one of its sub-agents is live, or a
    /// background command runs. A quiet panel asks for no frame.
    static func ticks(_ model: AgentsModel) -> Bool {
        (model.busy && model.isLive) || model.runningProcesses > 0
    }

    var body: some View {
        if !model.hasRows {
            AgentsPanel.empty(model)
        } else if AgentsPanel.ticks(model) {
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                content(nowMs: model.nowMs)
            }
        } else {
            content(nowMs: model.nowMs)
        }
    }

    private func content(nowMs: Int) -> some View {
        let rows = model.rows(nowMs: nowMs)
        let detail = model.detail(nowMs: nowMs)
        let process = model.processDetail(nowMs: nowMs)
        let section = model.sectionActions
        let below = detail != nil || process != nil || !section.isEmpty
        return GeometryReader { geo in
            VStack(spacing: 0) {
                AgentsHead(
                    title: model.title,
                    summary: model.hasAgents ? model.headSummary : (model.processStatus ?? ""),
                    live: model.busy)
                tree(rows, cap: below ? treeCap(geo.size.height) : nil)
                if let process {
                    VStack(spacing: 0) {
                        ScrollView(.vertical) {
                            ProcessDetailView(model: model, detail: process)
                        }
                        .scrollBounceBehavior(.basedOnSize)
                        .frame(maxHeight: .infinity)
                        .overlay(alignment: .top) { Hairline() }
                        ProcessFoot(model: model, detail: process)
                    }
                    .id(model.selected)
                    .transition(.opacity)
                    .accessibility(A11yDescriptor(.group, process.title), grouping: .contain)
                } else if !section.isEmpty {
                    Spacer(minLength: 0)
                    ProcessSectionFoot(model: model)
                }
                if let detail {
                    VStack(spacing: 0) {
                        ScrollView(.vertical) {
                            AgentDetailView(model: model, detail: detail)
                        }
                        .scrollBounceBehavior(.basedOnSize)
                        .frame(maxHeight: .infinity)
                        .overlay(alignment: .top) { Hairline() }
                        AgentFoot(model: model, detail: detail)
                    }
                    .id(model.selected)
                    .transition(.opacity)
                    .accessibility(A11yDescriptor(.group, detail.name), grouping: .contain)
                }
            }
            .animation(look.animation(.fast), value: model.selected)
        }
        .accessibilityLabel(Text(A11y.agents))
        .onChange(of: model.processStops) {
            AccessibilityNotification.Announcement(ProcessWordsText.stoppedSaid).post()
        }
    }

    /// The tree's most while a row is selected: half of what the head and foot leave.
    private func treeCap(_ height: CGFloat) -> CGFloat {
        max(look.size.agentRow, (height - AgentsPanel.headHeight - AgentsPanel.footHeight) / 2)
    }

    private func tree(_ rows: [AgentTreeRow], cap: CGFloat?) -> some View {
        ScrollViewReader { proxy in
            ScrollView(.vertical) {
                AgentTreeView(model: model, rows: rows)
                    .onGeometryChange(for: CGFloat.self) {
                        $0.size.height
                    } action: {
                        treeHeight = $0
                    }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: cap.map { min(treeHeight, $0) })
            .frame(maxHeight: cap == nil ? .infinity : nil, alignment: .top)
            .onChange(of: model.selected) { _, key in
                guard let key else { return }
                withAnimation(look.animation(.fast)) { proxy.scrollTo(key) }
            }
        }
    }

    /// Whether a text runs past `lines` lines at the inspector's width, so "Show all"
    /// follows it: more lines than that, or more characters than they hold (about 50 a
    /// line in `small` at 360 pt).
    static func isLong(_ text: String, lines: Int) -> Bool {
        let count = text.split(separator: "\n", omittingEmptySubsequences: false).count
        return count > lines || text.count > lines * 50
    }

    /// "Show all" after a long task or report.
    static let showAll = "Show all"
}

/// A 1 pt `border_subtle` line across the top or bottom of a part.
private struct Hairline: View {
    @Environment(\.look) private var look

    var body: some View {
        Rectangle()
            .fill(look.color(.borderSubtle))
            .frame(height: Tokens.Stroke.hairline)
            .accessibilityHidden(true)
    }
}

/// The panel's head (4.3): the root's glyph, the session's title in `ui_strong`, and the
/// summary in `small` `text_muted`, tabular; a `border_subtle` line under it.
struct AgentsHead: View {
    let title: String
    let summary: String
    /// A turn runs: the root is `ring_dot` in `accent`.
    let live: Bool
    @Environment(\.look) private var look

    var body: some View {
        let shown = SessionListRow.shownTitle(title)
        HStack(spacing: Tokens.Space.sp8) {
            Group {
                if live {
                    LowGlyph(.ringDot).foregroundStyle(look.color(.accent))
                } else {
                    Circle()
                        .strokeBorder(look.color(.textMuted), lineWidth: Tokens.Stroke.icon)
                        .padding(look.scaled(1.75))
                }
            }
            .frame(width: look.fixed.statusGlyph, height: look.fixed.statusGlyph)
            .accessibilityHidden(true)
            Text(shown)
                .lowFont(.uiStrong)
                .foregroundStyle(look.color(.textStrong))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibility(A11yDescriptor(.heading, shown, value: summary))
            Text(summary)
                .lowFont(.small, tabular: true)
                .foregroundStyle(look.color(.textMuted))
                .lineLimit(1)
                .fixedSize()
                .accessibilityHidden(true)
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(AgentsPanel.headHeight))
        .overlay(alignment: .bottom) { Hairline() }
    }
}

/// The detail of the selected row (4.3), padded 12: its glyph and title; the waiting
/// strip with "Review in chat"; a removed log's sentence; Task and Report, cut at 6 and 12
/// lines with "Show all"; the facts ("So far" or "In all"), 22 high each; a failure. A
/// step's: its title in `code_small`, its place as facts, and its Result.
struct AgentDetailView: View {
    let model: AgentsModel
    let detail: AgentDetailWords
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Tokens.Space.sp8) {
                AgentGlyphView(glyph: detail.glyph)
                Text(detail.title)
                    .lowFont(detail.step == nil ? .uiStrong : .codeSmall, weight: .semibold)
                    .foregroundStyle(look.color(.textStrong))
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.bottom, Tokens.Space.sp8)
            if let needs = detail.needs {
                HStack(spacing: Tokens.Space.sp8) {
                    Text(needs.words)
                        .lowFont(.small)
                        .foregroundStyle(look.color(.text))
                        .lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    LowButton(AgentWordsText.reviewInChat, size: .small) {
                        model.reviewInChat(needs.request)
                    }
                }
                .padding(Tokens.Space.sp8)
                .background(
                    look.layer(.warningSoft),
                    in: RoundedRectangle(cornerRadius: Tokens.Radius.sm, style: .continuous))
            }
            if let notice = detail.notice {
                Text(notice)
                    .lowFont(.small)
                    .foregroundStyle(look.color(.textMuted))
                    .fixedSize(horizontal: false, vertical: true)
            }
            if detail.step != nil {
                facts
                if let result = detail.result {
                    head(AgentWordsText.factResult)
                    paragraph(result)
                }
            } else {
                if let task = detail.task {
                    head(AgentWordsText.task)
                    ClampedText(text: task, lines: Tokens.Limits.agentTaskLines)
                }
                if let report = detail.report {
                    head(AgentWordsText.report)
                    ClampedText(text: report, lines: Tokens.Limits.agentReportLines)
                }
                head(detail.factsHead)
                facts
                if let failure = detail.failure {
                    paragraph(failure).padding(.top, Tokens.Space.sp8)
                }
            }
        }
        .padding(Tokens.Space.sp12)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// A section's head: `micro` in `text_muted`, 12 above.
    private func head(_ text: String) -> some View {
        Text(text)
            .lowFont(.micro)
            .foregroundStyle(look.color(.textMuted))
            .padding(.top, Tokens.Space.sp12)
            .padding(.bottom, Tokens.Space.sp4)
            .accessibilityAddTraits(.isHeader)
    }

    private func paragraph(_ text: String) -> some View {
        Text(text)
            .lowFont(.small)
            .foregroundStyle(look.color(.text))
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
    }

    /// The fact rows: the label in `small` `text_muted`, the value at the right, tabular.
    private var facts: some View {
        VStack(spacing: 0) {
            ForEach(detail.facts, id: \.label) { fact in
                HStack(spacing: Tokens.Space.sp12) {
                    Text(fact.label).foregroundStyle(look.color(.textMuted))
                    Spacer(minLength: Tokens.Space.sp8)
                    Text(fact.value).foregroundStyle(look.color(.text)).lineLimit(1)
                }
                .lowFont(.small, tabular: true)
                .frame(height: look.scaled(22))
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// A text cut at `lines` lines, then "Show all" (4.3: the task at 6, the report at 12).
struct ClampedText: View {
    let text: String
    let lines: Int
    @State private var all = false
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: Tokens.Space.sp4) {
            Text(text)
                .lowFont(.small)
                .foregroundStyle(look.color(.text))
                .lineLimit(all ? nil : lines)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
            if !all && AgentsPanel.isLong(text, lines: lines) {
                LowButton(AgentsPanel.showAll, variant: .ghost, size: .small) { all = true }
                    .padding(.leading, -Tokens.Space.sp8)
            }
        }
    }
}

/// The foot (4.3): "Stop this sub-agent" (soft, small, at the left) while it is queued,
/// running or waiting; at the right, for a sub-agent's own row "Open transcript" first (the
/// sub-agent sheet, 6.1.6, 6.18; `T` and a double-click on the row do the same), "Show in
/// chat" and, when it has a log, "Open log" (ghost, small; its context menu reveals the
/// file or copies its path).
struct AgentFoot: View {
    let model: AgentsModel
    let detail: AgentDetailWords
    @Environment(\.look) private var look

    var body: some View {
        let call = detail.call
        HStack(spacing: Tokens.Space.sp8) {
            if detail.canStop {
                LowButton(AgentWordsText.stopAgent, size: .small) { model.stop(call) }
            }
            Spacer(minLength: 0)
            if AgentFoot.opensTranscript(detail) {
                LowButton(AgentSheetText.openTranscript, variant: .ghost, size: .small) {
                    model.openTranscript(call)
                }
                .lowHelp(AgentSheetText.openTranscript + " (T)")
            }
            LowButton(AgentWordsText.showInChat, variant: .ghost, size: .small) {
                model.showInChat(call)
            }
            if let log = detail.log {
                LowButton(AgentWordsText.openLog, variant: .ghost, size: .small) {
                    AgentFiles.open(log)
                }
                .lowContextMenu(AgentFiles.menu(log))
            }
        }
        .padding(.horizontal, Tokens.Space.sp12)
        .frame(height: look.scaled(AgentsPanel.footHeight))
        .overlay(alignment: .top) { Hairline() }
    }

    /// "Open transcript" is offered on a sub-agent's own row, not on one of its steps'.
    static func opensTranscript(_ detail: AgentDetailWords) -> Bool { detail.step == nil }
}
