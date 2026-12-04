import Foundation
import LowModels
import LowProtocol

/// The parity outlines (ui-spec 12.4): each mockup screen as assistive technology reads it,
/// one element a line, in the canonical form both apps print (`low_view::outline`): two
/// spaces a level of nesting, a canonical role, one space and the name; no values and no
/// states. `tests/fixtures/ui/outline-<screen>.txt` holds what both apps must produce; a
/// line only one app has starts with `[egui] ` or `[mac] `.
///
/// The Mac app's lines come from the models and the descriptors its views draw their
/// accessibility from (`A11yDescriptor`), in the views' reading order.
public enum ParityOutline {
    /// The six mockup screens, by the names of their outline files.
    public static let screens = [
        "workspace", "terminal", "onboarding", "settings-providers", "models", "palette",
        "attach",
    ]

    /// The canonical roles (`low_view::outline::ROLES`).
    public static let roles: Set<String> = [
        "button", "menu-button", "toggle", "checkbox", "radio-group", "radio", "text-field",
        "text-area", "list", "row", "item", "heading", "text", "tab-list", "tab", "tab-panel",
        "progress", "splitter", "group", "dialog", "status", "alert", "image",
    ]

    /// An 8.3 role's canonical word.
    public static func canonical(_ role: A11yRole) -> String {
        switch role {
        case .button: "button"
        case .toggleButton, .toggle: "toggle"
        case .menuButton: "menu-button"
        case .radioGroup: "radio-group"
        case .radio: "radio"
        case .checkbox: "checkbox"
        case .tabList: "tab-list"
        case .tab: "tab"
        case .tabPanel: "tab-panel"
        case .list: "list"
        case .row: "row"
        case .item: "item"
        case .heading: "heading"
        case .textField, .multilineTextField: "text-field"
        case .textArea: "text-area"
        case .progressIndicator: "progress"
        case .image: "image"
        case .text: "text"
        case .status: "status"
        case .alert: "alert"
        case .group: "group"
        case .dialog: "dialog"
        case .splitter: "splitter"
        }
    }

    /// One element of an outline.
    public struct Line: Hashable, Sendable, CustomStringConvertible {
        public var depth: Int
        public var role: String
        public var name: String
        /// `egui` or `mac` when only that app has it.
        public var only: String?

        public init(depth: Int, role: String, name: String, only: String? = nil) {
            self.depth = depth
            self.role = role
            self.name = name
            self.only = only
        }

        /// The line without its platform prefix.
        public var description: String {
            String(repeating: "  ", count: depth) + role + " " + name
        }
    }

    /// An outline file's lines (`low_view::outline::parse`); an error names the line.
    public static func parse(_ text: String) throws -> [Line] {
        struct Bad: Error, CustomStringConvertible { var description: String }
        var out: [Line] = []
        for (i, raw) in text.split(separator: "\n", omittingEmptySubsequences: false)
            .enumerated()
        {
            let trimmed = raw.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty || trimmed.hasPrefix("#") { continue }
            var rest = Substring(raw)
            var only: String?
            for platform in ["egui", "mac"] where rest.hasPrefix("[\(platform)] ") {
                only = platform
                rest = rest.dropFirst(platform.count + 3)
            }
            let body = rest.drop { $0 == " " }
            let indent = rest.count - body.count
            guard indent % 2 == 0 else { throw Bad(description: "line \(i + 1): odd indent") }
            let parts = body.split(separator: " ", maxSplits: 1).map(String.init)
            guard parts.count == 2, roles.contains(parts[0]) else {
                throw Bad(description: "line \(i + 1): not a role and a name")
            }
            out.append(Line(depth: indent / 2, role: parts[0], name: parts[1], only: only))
        }
        return out
    }

    /// The workspace's Review tab panel, compared on its own with `outline-review.txt`
    /// (`low_view::outline::REVIEW_PANEL`), so the two apps' Review tabs change one at a
    /// time in wave D1.
    public static let reviewPanel = "tab-panel Review"

    /// The lines without what nests under the first one that is `head` (role and name);
    /// the line itself stays (`low_view::outline::without_subtree`).
    public static func withoutSubtree(_ lines: [Line], head: String) -> [Line] {
        guard let at = lines.firstIndex(where: { $0.role + " " + $0.name == head }) else {
            return lines
        }
        let rest = lines[(at + 1)...].drop { $0.depth > lines[at].depth }
        return Array(lines[...at]) + rest
    }

    /// The subtree `withoutSubtree` leaves out, with its head, moved to depth 0
    /// (`low_view::outline::subtree`); empty when there is none.
    public static func subtree(_ lines: [Line], head: String) -> [Line] {
        guard let at = lines.firstIndex(where: { $0.role + " " + $0.name == head }) else {
            return []
        }
        let d = lines[at].depth
        return ([lines[at]] + lines[(at + 1)...].prefix { $0.depth > d }).map {
            Line(depth: $0.depth - d, role: $0.role, name: $0.name, only: $0.only)
        }
    }

    /// The lines the Mac app must produce, as text (`low_view::outline::for_platform`).
    public static func forMac(_ lines: [Line]) -> [String] {
        lines.filter { $0.only == nil || $0.only == "mac" }.map(\.description)
    }

    /// Descriptors in canonical form, all at `depth`.
    public static func canonical(_ descriptors: [A11yDescriptor], depth: Int = 0) -> [Line] {
        descriptors.map { Line(depth: depth, role: canonical($0.role), name: $0.name) }
    }

    // MARK: The screens

    /// The screen the app shows now, as the outline of `screen` has it. What the outlines
    /// list (the fixtures' header): the controls and the elements of 8.3, headings, cards
    /// as groups with their content nested, and plain text only for the fit chips; while a
    /// modal dialog is open, the dialog alone. The pane grips are AppKit's and not listed.
    @MainActor public static func lines(
        _ screen: String, model: AppModel, keymap: Keymap = Keymap(), now: Date = Date()
    ) -> [Line] {
        if let palette = model.palette {
            // A modal dialog: the outline is the dialog alone; its rows are its list's items.
            return PaletteView.outline(palette, keymap: keymap).map {
                let role =
                    $0.depth == 2 && $0.descriptor.role == .button
                    ? "item" : canonical($0.descriptor.role)
                return Line(depth: $0.depth, role: role, name: $0.descriptor.name)
            }
        }
        if let sheet = model.agentSheet {
            // The sub-agent sheet (6.18) is a modal too: the dialog alone.
            return agentSheet(sheet, now: now)
        }
        switch screen {
        case "onboarding": return onboarding(model.onboarding)
        case "settings-providers": return settings(model.settings)
        default: return workspace(model, keymap: keymap, now: now)
        }
    }

    /// The window's main route: the sidebar, the header (or the model manager's head), and
    /// the session on screen with its dock and the inspector, or the chat area's state.
    @MainActor static func workspace(_ model: AppModel, keymap: Keymap, now: Date) -> [Line] {
        var out: [Line] = []
        if let banner = model.appBanner { out += kept(BannerWords.app(banner).descriptors) }
        if model.window.sidebarOpen { out += sidebar(model, keymap: keymap) }
        if model.route == .models {
            out += models(model.models, sidebar: model.window.sidebarOpen)
            return out
        }
        if model.route == .usage {
            out += UsageOutline.lines(model.usage, sidebar: model.window.sidebarOpen)
            return out
        }
        out += header(model, keymap: keymap)
        guard case .session(let id) = model.chatArea, let session = model.sessions.model(for: id)
        else {
            if case .problem(let id, _) = model.chatArea, let banner = model.sessionBanner(for: id)
            {
                out += kept(BannerWords.session(banner).descriptors)
            }
            return out + kept(ChatAreaWords.descriptors(model))
        }
        if let banner = model.sessionBanner(for: id) {
            out += kept(BannerWords.session(banner).descriptors)
        }
        switch session.viewMode {
        case .rich:
            out += transcript(session, now: now)
            out += dock(session)
        case .terminal:
            out.append(Line(depth: 0, role: "text-area", name: A11y.terminalView))
        }
        if model.window.inspectorOpen {
            out += inspector(session.inspector, agents: session.agents)
        }
        return out
    }

    /// The elements the outlines list: no plain text, no skeletons.
    static func kept(_ descriptors: [A11yDescriptor], depth: Int = 0) -> [Line] {
        canonical(
            descriptors.filter { $0.role != .text && $0.name != Skeleton.descriptor.name },
            depth: depth)
    }

    /// The sidebar: its top, the list with its rows, and the foot.
    @MainActor static func sidebar(_ model: AppModel, keymap: Keymap) -> [Line] {
        let connected = model.host == .connected
        var out = canonical([
            BrandRow.descriptor(model.sidebar.brandLight),
            SidebarTop.newSessionDescriptor(keymap, enabled: connected),
            SearchField.descriptor(A11y.searchSessions, value: model.sidebar.search),
            SidebarTop.filterDescriptor(model.sidebar),
            SidebarList.descriptor,
        ])
        out += kept(WorkspaceOutline.sidebarItems(model, connected: connected), depth: 1)
        out += canonical(ModelsOutline.foot(model.models.jobs.foot, route: model.route))
        return out
    }

    /// The header: the sidebar toggle, the project, the title, the view switch with its
    /// radios, Changes, the inspector toggle and More actions.
    @MainActor static func header(_ model: AppModel, keymap: Keymap) -> [Line] {
        nested(HeaderContent.descriptors(model, keymap: keymap).filter { $0.role != .text })
    }

    /// Radios nest in their radio group, tabs in their tab list.
    static func nested(_ descriptors: [A11yDescriptor]) -> [Line] {
        var out: [Line] = []
        for d in descriptors {
            let inGroup = (d.role == .radio || d.role == .tab)
            out.append(Line(depth: inGroup ? 1 : 0, role: canonical(d.role), name: d.name))
        }
        return out
    }

    /// The transcript: the list and its blocks, the card that waits last, nested.
    @MainActor static func transcript(_ session: SessionModel, now: Date) -> [Line] {
        transcript(session.transcript, approvals: session.approvals, now: now)
    }

    /// A transcript's list and its blocks, the card that waits last, nested: the session's,
    /// or a guest's in the sub-agent sheet ("Sub-agent conversation", no card).
    @MainActor static func transcript(
        _ model: TranscriptModel, approvals: ApprovalsModel?, now: Date
    ) -> [Line] {
        var out = [Line(depth: 0, role: "list", name: TranscriptView.list(model).name)]
        for row in model.rows {
            switch row {
            case .cell(let index):
                guard let cell = model.cell(at: index),
                    let d = TranscriptA11y.descriptor(model, cell, now), d.role != .text
                else { continue }
                out.append(Line(depth: 1, role: canonical(d.role), name: d.name))
                out += files(model, cell.files ?? [])
            case .group(let group):
                let first = group.cells.lowerBound
                let d = TranscriptA11y.group(group, isOpen: model.isOpen(group: first))
                out.append(Line(depth: 1, role: canonical(d.role), name: d.name))
                guard model.isOpen(group: first) else { continue }
                for index in group.cells {
                    guard let cell = model.cell(at: index),
                        let d = TranscriptA11y.descriptor(model, cell, now)
                    else { continue }
                    out.append(Line(depth: 2, role: canonical(d.role), name: d.name))
                }
            case .step(let step):
                // A step line is a button named by its title; the trace rows it shows (the
                // live step's) follow it.
                out.append(Line(depth: 1, role: "button", name: step.title))
                for index in model.shownTrace(step) {
                    guard let cell = model.cell(at: index),
                        let d = TranscriptA11y.descriptor(model, cell, now), d.role != .text
                    else { continue }
                    out.append(Line(depth: 1, role: canonical(d.role), name: d.name))
                }
            }
        }
        if let approvals, let pending = approvals.current { out += card(pending, approvals) }
        if model.pill != nil, let pill = model.pill {
            out.append(Line(depth: 1, role: "button", name: TranscriptA11y.pill(pill).name))
        }
        return out
    }

    /// A message's files (plan-attachments 7.14), nested in its item: the group, the
    /// gallery's images (and "Show 2 more images"), then the cards (and "Show 3 more
    /// files").
    @MainActor static func files(_ model: TranscriptModel, _ files: [FileCard]) -> [Line] {
        guard !files.isEmpty else { return [] }
        var out = [Line(depth: 2, role: "group", name: A11y.attachments)]
        let split = FileWords.split(files, lowMemory: model.lowMemory)
        let tiles = ImageGallery.tiles
        let images =
            split.images.count > tiles ? Array(split.images.prefix(tiles - 1)) : split.images
        for card in images {
            out.append(Line(depth: 3, role: "button", name: A11y.fileImage(card.name)))
        }
        if images.count < split.images.count {
            out.append(
                Line(
                    depth: 3, role: "button",
                    name: FileWords.moreImages(split.images.count - images.count)))
        }
        let cards = MessageFiles.shown(split.cards, all: false)
        for card in cards {
            out.append(Line(depth: 3, role: "button", name: A11y.fileTile(card.name)))
        }
        if cards.count < split.cards.count {
            out.append(
                Line(
                    depth: 3, role: "button",
                    name: FileWords.moreFiles(split.cards.count - cards.count)))
        }
        return out
    }

    /// The card that waits, in the transcript (5.21): the group, then its preview and
    /// buttons.
    @MainActor static func card(_ pending: PendingView, _ approvals: ApprovalsModel) -> [Line] {
        switch pending {
        case .approval(let approval) where approval.kind != .meta:
            var out = [Line(depth: 1, role: "group", name: A11y.approvalCard(approval.title))]
            // A sub-agent's request: its from-line is a link (plan-parallel-agents 4.7); a
            // queue behind it, the "Next request" badge.
            if let from = approval.fromLine, approval.call != nil {
                out.append(Line(depth: 2, role: "button", name: from))
            }
            if approvals.moreWaiting > 0 {
                out.append(Line(depth: 2, role: "button", name: A11y.nextRequest))
            }
            if approval.previewKind == .diff {
                let path = ApprovalPrompt.of(title: approval.title).mono
                out.append(Line(depth: 2, role: "text-area", name: A11y.diff(path)))
            }
            out.append(Line(depth: 2, role: "button", name: A11y.allowOnce))
            out.append(
                Line(
                    depth: 2, role: approval.suggestedRule == nil ? "button" : "menu-button",
                    name: A11y.allowForSession))
            out.append(Line(depth: 2, role: "button", name: A11y.deny))
            out.append(Line(depth: 2, role: "button", name: A11y.stopTurn))
            return out
        case .approval(let plan):
            return [Line(depth: 1, role: "group", name: A11y.approvalCard(plan.title))]
        case .ask(let ask):
            var out = [Line(depth: 1, role: "group", name: A11y.questionCard(ask.question))]
            for (i, option) in ask.options.enumerated() {
                out.append(Line(depth: 2, role: "button", name: A11y.option(i + 1, option)))
            }
            return out
        case .unknown:
            return []
        }
    }

    /// The dock: the plan strip, the tray and its choice rows, the composer's text and
    /// controls, Stop and Send, the chat
    /// status line and the context meter.
    @MainActor static func dock(_ session: SessionModel) -> [Line] {
        let composer = session.composer
        let controls = composer.controls
        var out: [Line] = []
        for _ in composer.queued {
            // "Send now" steers the running turn with the row (F5-05).
            if composer.canSendNow {
                out.append(Line(depth: 0, role: "button", name: A11y.sendNow))
            }
            out.append(Line(depth: 0, role: "button", name: A11y.takeBack))
        }
        if PlanShelf.of(composer.todos) != nil {
            out.append(Line(depth: 0, role: "button", name: A11y.plan))
        }
        out += tray(composer)
        out.append(Line(depth: 0, role: "text-field", name: A11y.message))
        for name in [A11y.add, A11y.permissionMode, A11y.model] {
            out.append(Line(depth: 0, role: "menu-button", name: name))
        }
        if composer.effortChoices != nil {
            out.append(Line(depth: 0, role: "menu-button", name: A11y.reasoningEffort))
        }
        if controls.stop { out.append(Line(depth: 0, role: "button", name: A11y.stop)) }
        if controls.send != nil { out.append(Line(depth: 0, role: "button", name: A11y.send)) }
        let status = session.status
        if status.status != nil {
            if let hint = status.hint {
                out.append(Line(depth: 0, role: "status", name: A11y.text(hint)))
            } else if let line = status.line(at: Date()) {
                out.append(
                    Line(depth: 0, role: "status", name: StatusLineText.descriptor(line).name))
            }
            if status.meter != nil {
                out.append(Line(depth: 0, role: "button", name: A11y.context))
            }
        }
        return out
    }

    /// The tray (plan-attachments 7.14): its group, each tile and its close, then a group
    /// for each choice row shown with its buttons, named by their labels.
    @MainActor static func tray(_ composer: ComposerModel) -> [Line] {
        guard !composer.files.isEmpty else { return [] }
        var out = [Line(depth: 0, role: "group", name: A11y.attachments)]
        for file in composer.files {
            out.append(Line(depth: 1, role: "button", name: A11y.fileTile(file.name)))
            out.append(Line(depth: 1, role: "button", name: A11y.removeFile(file.name)))
        }
        for row in composer.choiceRows.prefix(ComposerFiles.choiceRows) {
            out.append(Line(depth: 0, role: "group", name: A11y.needsAChoice(row.name)))
            for offer in row.offers {
                out.append(Line(depth: 1, role: "button", name: ComposerFiles.spoken(offer.label)))
            }
        }
        return out
    }

    /// The inspector: its tab list and tabs, "Review mode" on the Review tab, then the
    /// panel of the tab on show.
    @MainActor static func inspector(_ model: InspectorModel, agents: AgentsModel? = nil)
        -> [Line]
    {
        let tabs = InspectorView.tabs(model)
        let described = TabBar<InspectorTab>.descriptor(
            name: A11y.inspector, tabs: tabs.map { ($0.label, $0.badgeValue) },
            selected: tabs.firstIndex { $0.value == model.shownTab })
        var out = nested([described.list] + described.tabs)
        if InspectorView.hasReviewMode(model) {
            out.append(Line(depth: 0, role: "toggle", name: A11y.reviewMode))
        }
        out.append(Line(depth: 0, role: "tab-panel", name: InspectorView.label(model.shownTab)))
        switch model.shownTab {
        case .changes: out += review(model)
        case .plan: out += plan(model)
        case .agents: out += agents.map { self.agents($0, now: nil) } ?? []
        case .context, .model: break
        }
        return out
    }

    /// The Agents tab (plan-parallel-agents 4.12, `outline-agents.txt`): the head, the tree
    /// as a list (a turn's sub-agents beside it, a sub-agent's steps nested in its row),
    /// then the selected row's detail as a group with its buttons and the foot's. Without a
    /// sub-agent, the empty state.
    @MainActor static func agents(_ model: AgentsModel, now: Int?) -> [Line] {
        guard model.hasAgents else {
            return [Line(depth: 1, role: "group", name: AgentWordsText.empty)]
        }
        var out = [
            Line(depth: 1, role: "heading", name: SessionListRow.shownTitle(model.title)),
            Line(depth: 1, role: "list", name: A11y.subAgents),
        ]
        for row in model.rows(nowMs: now) {
            let d = AgentTreeRowView.descriptor(row, isSelected: false)
            out.append(
                Line(
                    depth: row.kind == .step || row.kind == .earlier ? 3 : 2,
                    role: canonical(d.role), name: d.name))
        }
        guard let detail = model.detail(nowMs: now) else { return out }
        out.append(Line(depth: 1, role: "group", name: detail.name))
        if detail.needs != nil {
            out.append(Line(depth: 2, role: "button", name: AgentWordsText.reviewInChat))
        }
        if detail.step == nil {
            for (text, lines) in [
                (detail.task, Tokens.Limits.agentTaskLines),
                (detail.report, Tokens.Limits.agentReportLines),
            ] {
                if let text, AgentsPanel.isLong(text, lines: lines) {
                    out.append(Line(depth: 2, role: "button", name: AgentsPanel.showAll))
                }
            }
        }
        if detail.canStop {
            out.append(Line(depth: 2, role: "button", name: AgentWordsText.stopAgent))
        }
        if AgentFoot.opensTranscript(detail) {
            out.append(Line(depth: 2, role: "button", name: AgentSheetText.openTranscript))
        }
        out.append(Line(depth: 2, role: "button", name: AgentWordsText.showInChat))
        if detail.log != nil {
            out.append(Line(depth: 2, role: "button", name: AgentWordsText.openLog))
        }
        return out
    }

    /// The sub-agent sheet (ui-spec 6.18, `outline-agent-sheet.txt`), a dialog named
    /// "Sub-agent: {task}": the head's buttons (previous and next while its turn has other
    /// sub-agents, and the close), the body (its transcript as the list "Sub-agent
    /// conversation", or the notice's "Show in chat" when its log is gone; the skeleton and
    /// the notice's words are not listed), the strip's "Review in chat" while it waits, then
    /// the foot's buttons. The chip and "2 of 4" are text.
    @MainActor public static func agentSheet(_ sheet: AgentSheetModel, now: Date) -> [Line] {
        var out = [Line(depth: 0, role: "dialog", name: AgentSheetView.descriptor(sheet).name)]
        if sheet.positionWords != nil {
            out.append(Line(depth: 1, role: "button", name: A11y.previousSubAgent))
            out.append(Line(depth: 1, role: "button", name: A11y.nextSubAgent))
        }
        out.append(Line(depth: 1, role: "button", name: A11y.closeSubAgentTranscript))
        if let notice = sheet.notice {
            if sheet.phase == .missing && notice.glyph == nil {
                out.append(Line(depth: 1, role: "button", name: AgentWordsText.showInChat))
            }
        } else if let guest = sheet.transcript {
            out += transcript(guest, approvals: nil, now: now).map {
                Line(depth: $0.depth + 1, role: $0.role, name: $0.name)
            }
        }
        if sheet.needs != nil {
            out.append(Line(depth: 1, role: "button", name: AgentWordsText.reviewInChat))
        }
        if sheet.canStop {
            out.append(Line(depth: 1, role: "button", name: AgentWordsText.stopAgent))
        }
        out.append(Line(depth: 1, role: "button", name: AgentWordsText.showInChat))
        if sheet.log != nil {
            out.append(Line(depth: 1, role: "button", name: AgentWordsText.openLog))
        }
        return out
    }

    /// The Review tab (plan-design-pass 1.17, `outline-review.txt`), in the panel's reading
    /// order: the summary's button and the view menu; the file index with two files or
    /// more; each file's group (its name's button and "File actions", then a group per hunk
    /// with Keep and Revert and, while it is open, its lines; a new or deleted file's lines
    /// have no hunk of their own); then the send bar with drafts. A line's comment button
    /// shows only for the line under the pointer, so it is not here.
    @MainActor static func review(_ model: InspectorModel) -> [Line] {
        guard !model.changes.isEmpty else { return [] }
        var out = [
            Line(depth: 1, role: "button", name: A11y.nextHunkToReview),
            Line(depth: 1, role: "menu-button", name: A11y.reviewOptions),
        ]
        if model.changes.count >= 2 {
            out.append(Line(depth: 1, role: "list", name: A11y.files))
            for file in ReviewIndex.shown(model) {
                out.append(Line(depth: 2, role: "row", name: file.path))
            }
            if model.changes.count > Tokens.Limits.reviewIndexFiles {
                let all = model.expanded.contains(ReviewIndex.allFiles)
                out.append(
                    Line(
                        depth: 2, role: "button",
                        name: all ? "Show fewer files" : "Show all \(model.changes.count) files"))
            }
        }
        for file in model.changes {
            out.append(Line(depth: 1, role: "group", name: file.path))
            out.append(Line(depth: 2, role: "button", name: A11y.openPath(file.path)))
            out.append(Line(depth: 2, role: "menu-button", name: A11y.fileActions))
            guard !model.folded.contains(file.path) else { continue }
            let kind = FileKind.of(file)
            if kind == .binary { continue }
            if kind == .deleted, !model.expanded.contains(file.path) { continue }
            if case .failed = model.diffs[file.path] {
                out.append(Line(depth: 2, role: "button", name: ChangesPanel.tryAgain))
            }
            guard let diff = model.files[file.path], !diff.isBinary, diff.tooLarge == nil else {
                continue
            }
            if kind == .created || kind == .deleted {
                if !diff.hunks.isEmpty {
                    out.append(Line(depth: 2, role: "text-area", name: A11y.diff(file.path)))
                }
                continue
            }
            for hunk in diff.shown(showAll: model.expanded.contains(file.path)) {
                out.append(Line(depth: 2, role: "group", name: A11y.hunk(hunk.newStart)))
                out.append(Line(depth: 3, role: "button", name: A11y.keepHunk))
                out.append(Line(depth: 3, role: "button", name: A11y.revertHunk))
                if model.isOpen(file.path, hunk) && !model.isQueued(file.path, hunk) {
                    out.append(Line(depth: 3, role: "text-area", name: A11y.diff(file.path)))
                }
            }
        }
        if model.sendCount > 0 {
            out.append(Line(depth: 1, role: "button", name: A11y.sendComments))
            if !model.drafts.isEmpty {
                out.append(Line(depth: 1, role: "button", name: A11y.drafts))
            }
        }
        return out
    }

    /// The Plan tab (plan-frontier 5.2, D2-07; `outline-plan.txt`): the heading and the
    /// progress, the list of to-dos, each a button, a pending one followed by its "Step
    /// actions" menu, then "Add a step" and "Ask LOW to revise the plan".
    @MainActor static func plan(_ model: InspectorModel) -> [Line] {
        guard !model.todos.isEmpty else {
            return [Line(depth: 1, role: "button", name: A11y.addAStep)]
        }
        var out = [
            Line(depth: 1, role: "heading", name: A11y.plan),
            Line(depth: 1, role: "progress", name: A11y.plan),
            Line(depth: 1, role: "list", name: A11y.plan),
        ]
        for todo in model.todos {
            out.append(Line(depth: 2, role: "button", name: A11y.todo(todo.text)))
            if todo.status != .done && todo.status != .inProgress {
                out.append(Line(depth: 2, role: "menu-button", name: A11y.stepActions))
            }
        }
        out.append(Line(depth: 1, role: "button", name: A11y.addAStep))
        out.append(Line(depth: 1, role: "button", name: A11y.revisePlan))
        return out
    }

    /// The model manager: the sidebar toggle, the title and the view switch, then the
    /// view, as `ModelsOutline.parity` nests it.
    @MainActor static func models(_ model: ModelsModel, sidebar: Bool) -> [Line] {
        ModelsOutline.parity(model, sidebar: sidebar).map {
            Line(depth: $0.depth, role: canonical($0.descriptor.role), name: $0.descriptor.name)
        }
    }

    /// First run (6.3): the stepper and "Skip for now", then the step.
    @MainActor static func onboarding(_ model: OnboardingModel) -> [Line] {
        var out = [
            Line(depth: 0, role: "group", name: OnboardingNames.stepper(model.step)),
            Line(depth: 0, role: "button", name: OnboardingTopBand.skip),
        ]
        if model.step == .welcome {
            out.append(Line(depth: 0, role: "heading", name: WelcomeStep.title))
            out.append(Line(depth: 0, role: "button", name: model.primaryTitle))
        }
        return out
    }

    /// Settings on Providers (6.4), in its own window: the search field and the sections,
    /// then the page: the ChatGPT plan card, a group per provider with its controls, "Add a
    /// provider" with its tiles (`ProvidersPage.outline`), the defaults, where keys are kept
    /// and "Open config.toml".
    @MainActor static func settings(_ model: SettingsModel) -> [Line] {
        var out = [Line(depth: 0, role: "text-field", name: SettingsNav.searchName)]
        for section in SettingsSection.allCases {
            out.append(Line(depth: 0, role: "button", name: section.title))
        }
        out.append(Line(depth: 0, role: "heading", name: model.section.title))
        guard model.section == .providers else { return out }
        // The ChatGPT plan card, a card per provider, "Add a provider" (F4-14).
        out += ProvidersPage.outline(model)
        out.append(Line(depth: 0, role: "heading", name: ProvidersPage.defaults))
        for key in ["default_model", "default_effort"] {
            if let row = SettingsCatalog.row(key) {
                out.append(Line(depth: 0, role: "menu-button", name: row.label))
            }
        }
        // Where keys are kept: the keychain or a private file.
        if let store = SettingsCatalog.row("secrets.store") {
            out.append(Line(depth: 0, role: "heading", name: SettingsCatalog.whereKeys))
            out.append(Line(depth: 0, role: "radio-group", name: store.label))
            for choice in store.choices {
                out.append(Line(depth: 1, role: "radio", name: choice.label))
            }
            // The rest of its note, behind `info`.
            if SettingsNoteWords.note(store).more != nil {
                out.append(Line(depth: 0, role: "button", name: A11y.aboutRow(store.label)))
            }
        }
        if !model.files.isEmpty {
            out.append(Line(depth: 0, role: "button", name: ProvidersPage.openConfig))
        }
        return out
    }
}
