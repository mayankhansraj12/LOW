import Foundation
import LowClient
import LowProtocol
import Observation

/// The inspector's tabs (ui-spec 6.1.5): four in every session, and Agents (6.1.6), last,
/// in a session that has had a sub-agent or when the user asks for it.
public enum InspectorTab: String, CaseIterable, Codable, Hashable, Sendable {
    case changes
    case plan
    case context
    case model
    case agents
}

/// The diff of a changed file in the Review tab.
public enum DiffLoad: Equatable, Sendable {
    /// No file is selected.
    case none
    /// On its way; the view shows skeleton lines once it has taken 150 ms.
    case loading
    case loaded(Diff)
    /// "Could not load the diff.", with the reason for details.
    case failed(String)

    /// A diff is on screen.
    public var isLoaded: Bool {
        if case .loaded = self { return true }
        return false
    }
}

/// The inspector (ui-spec 6.1.5, 6.9, 6.10; plan-frontier 5.2): the Review tab (what the
/// session did to files, hunk by hunk, with Keep, Revert and line comments), the plan the
/// user can edit, what fills the model's context, and the model it runs on; reverting
/// files, and the rewind dialog. It follows `changes`, `todos`, `status`, `pins` and
/// `rewind_preview` from the session's updates, and remembers its tab and the kept marks
/// with the window state. The Review and Plan actions are in `InspectorModel+Review.swift`
/// and `InspectorModel+Plan.swift`.
@MainActor @Observable public final class InspectorModel: SessionPart {
    // MARK: What the session sends

    /// Files the session changed and has not reverted, in the order it first changed them.
    public private(set) var changes: [ChangedFile] = []
    /// The model's plan, or the user's edit of it until the engine answers.
    public internal(set) var todos: [Todo] = []
    /// The whole status: the meter, the model, the speeds, whether a turn runs.
    public private(set) var status: Status?
    /// The pinned notes; `nil` while the host does not send them (11.4, D7).
    public private(set) var pins: [Pin]?
    /// The Context tab's files, once the tab has shown with files in the chat.
    public internal(set) var contextFiles: ContextFiles?
    /// The files the conversation's messages carried, oldest first.
    public internal(set) var fileCards: [FileCard] = []
    /// The cell each file card is in, by handle.
    var fileCells: [String: Int] = [:]
    /// The index of the last divider cell (a compaction, a restart), or -1.
    var lastDivider = -1
    /// Set by the session: "Attach again" puts a stored file in the composer's tray.
    @ObservationIgnored public var onAttachAgain: (@MainActor (FileCard) -> Void)?
    /// Set by the session: scroll the transcript to a block, by its handle.
    @ObservationIgnored public var onReveal: (@MainActor (String) -> Void)?
    /// The project folder.
    public private(set) var cwd = ""

    // MARK: Tabs

    /// The tab shown. Remembered with the window state (4.6), so every session opens on it.
    public private(set) var tab: InspectorTab
    /// The inspector is on screen.
    public private(set) var isShown = false
    /// The views showing it now: the inspector's, review mode's.
    @ObservationIgnored private var hosts = 0

    // MARK: Review

    /// The file the keys act on: the one last clicked, or reached with N and P.
    public internal(set) var selectedPath: String?
    /// Each changed file's diff, asked for when its section neared the view.
    public internal(set) var diffs: [String: DiffLoad] = [:]
    /// The loaded diffs as the tab draws them: hunks with their keys and labels.
    public internal(set) var files: [String: ReviewFile] = [:]
    /// The hunks the user kept (A, "Keep", "Keep file", "Keep all"), by their text: a mark
    /// goes when the hunk's text changes or its file leaves the list. Kept with the window
    /// state.
    public internal(set) var kept: Set<HunkMark> = []
    /// Line comments not sent yet, in file order then by line.
    public internal(set) var drafts: [ReviewComment] = []
    /// The comment being written: its place, and its words so far.
    public internal(set) var composing: ReviewComment?
    /// Files whose revert waits for the running turn to end ("revert queued").
    public internal(set) var queuedReverts: Set<String> = []
    /// Hunks whose revert waits for the running turn to end.
    public internal(set) var queuedHunks: Set<HunkMark> = []
    /// What each file's counts filter its lines to.
    public internal(set) var filters: [String: ReviewFilter] = [:]
    /// Files whose section is folded to its header.
    public internal(set) var folded: Set<String> = []
    /// Kept hunks the user opened again, and hunks not kept that the user folded.
    public internal(set) var unfolded: Set<HunkMark> = []
    public internal(set) var closedHunks: Set<HunkMark> = []
    /// The hunk the keys act on (N, P, A, X, C).
    public internal(set) var focusedHunk: HunkMark?
    /// What the user asked to see whole: a deleted file's lines, a long new file, every
    /// file of the index (`"files"`).
    public internal(set) var expanded: Set<String> = []
    /// The lines clicked (and Shift-clicked to): lit, and what C comments on.
    public internal(set) var lineSelection: LineSelection?
    /// Where the tab's scroll should go next: a file's section or a hunk; the token
    /// changes with each request.
    public internal(set) var scrollRequest: ReviewScroll?
    /// Review mode: the tab in place of the chat, the diff side by side from 880 wide.
    public internal(set) var reviewMode = false
    /// The view prefs (W, trim, review mode's layout) where no window keeps them: the
    /// window's `WindowModel.review` wins when there is one.
    public var reviewPrefs = ReviewPrefs()
    /// The host answers: while it does not, Keep, Revert and Send are disabled with the
    /// reason (D2-18). The app keeps it in step with its connection to the host.
    public var connected = true
    /// Files whose diff on screen changed again since the user opened it: their section
    /// starts with "Changed since you opened it. Showing the new diff." for
    /// `changedSinceSeconds`, on a one-shot timer (D2-18).
    public internal(set) var changedSince: Set<String> = []
    /// Files that changed while the reader was scrolled away from the top, in the order
    /// they changed: the changes pill, "1 file changed · Show" (D2-18). Nothing moves under
    /// the reader.
    public internal(set) var unseenChanges: [String] = []
    /// The Review tab's scroll is away from its top (the view says so).
    public private(set) var scrolledAway = false

    // MARK: Plan

    /// What each to-do's steps did while it was in progress, by its id.
    public internal(set) var planActivity: [Int: PlanActivity] = [:]

    // MARK: Asking first

    /// The revert the user is asked to confirm, if any.
    public private(set) var revertScope: RevertConfirmation.Scope?
    /// The compaction or clearing the user is asked to confirm, if any.
    public private(set) var contextPrompt: ContextCommand?
    /// The rewind dialog, while it is open.
    public private(set) var rewind: RewindState?

    // MARK: Model tab

    /// Where a cloud model's key comes from, once asked (`keys.status`).
    public private(set) var key: KeyStatus?
    /// The last lines of the session's local model's server log (`server.log`), once
    /// asked; empty when it has none or the host does not serve it.
    public private(set) var serverLog: [String] = []

    // MARK: Hooks

    /// Puts text into the composer: a reference such as `@src/lexer.rs:40-47`, or "Ask LOW
    /// to revise the plan"'s words. Set by whoever composes the session's panes.
    @ObservationIgnored public var onComment: (@MainActor (String) -> Void)?
    /// A Plan row was clicked: scroll the transcript to this cell, its item's first step.
    /// Without it a click edits the row.
    @ObservationIgnored public var onShowCell: (@MainActor (Int) -> Void)?
    /// Runs `[app] editor` (a program and its arguments, not waited for); false when it
    /// could not start. Tests replace it.
    @ObservationIgnored public var runEditor: @MainActor (String, [String]) -> Bool =
        InspectorModel.spawn
    /// Whether a file is there to open; a missing one is said in a toast instead. Tests
    /// replace it.
    @ObservationIgnored public var fileExists: @MainActor (URL) -> Bool = {
        FileManager.default.fileExists(atPath: $0.path)
    }
    /// "Open the model manager". The button is hidden until it is set.
    @ObservationIgnored public var onOpenModels: (@MainActor () -> Void)?
    /// The running server of a local model id (`granite-4.2-3b`) in the app's model
    /// overview, for the Model tab's memory bar, KV cache type and queue (6.1.5, D8).
    /// Without it, or without a running server, the tab has none of them.
    @ObservationIgnored public var runningServer: (@MainActor (String) -> RunningServer?)?
    /// Whether the app has the model overview, so a local model it does not list as
    /// running is known to be stopped (bug 14). Without it the Model tab says "—".
    @ObservationIgnored public var overviewKnown: (@MainActor () -> Bool)?
    /// The Model tab came on screen for a local model: ask for the overview again. Server
    /// events keep it fresh after that; nothing asks on a timer.
    @ObservationIgnored public var onShowLocalModel: (@MainActor () async -> Void)?
    /// "Stop model", with the local model's id in config.toml. The button is hidden until
    /// it is set.
    @ObservationIgnored public var onStopModel: (@MainActor (String) -> Void)?
    /// A rewind took the conversation back before a message: its text, for the composer
    /// (6.10, "Afterwards").
    @ObservationIgnored public var onRewound: (@MainActor (String) -> Void)?
    /// Set by the app: a toast after a revert or a rewind ("Rewound · restored 2 files. …").
    @ObservationIgnored public var onToast: (@MainActor (String) -> Void)?
    /// Set by the app: a saved comment was deleted, so a toast offers to undo it.
    @ObservationIgnored public var onCommentDropped: (@MainActor (ReviewComment) -> Void)?

    @ObservationIgnored let session: SessionID
    @ObservationIgnored let client: any LowClient
    @ObservationIgnored let env: AppEnvironment
    @ObservationIgnored private let link: SessionLink
    @ObservationIgnored private var diffTasks: [String: Task<Void, Never>] = [:]
    /// Files whose diff on screen is being asked for again because the file changed.
    @ObservationIgnored private var reloading: Set<String> = []
    /// The one-shot timers that take "Changed since you opened it" away.
    @ObservationIgnored private var changedSinceTimers: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var diffTokens: [String: Int] = [:]
    @ObservationIgnored var work: [Task<Void, Never>] = []
    /// Files whose hunks are kept as soon as their diff arrives ("Keep file", "Keep all"
    /// before it was asked for).
    @ObservationIgnored var keepWhenLoaded: Set<String> = []
    /// The highest tool cell seen, so a call is counted for a to-do once.
    @ObservationIgnored var lastToolCell = -1
    @ObservationIgnored var scrollToken = 0
    /// The words typed into the comment field so far.
    @ObservationIgnored var typed: String?
    /// The comment field was opened and has not taken focus yet.
    @ObservationIgnored var composerWantsFocus = false
    /// The provider whose key was asked about.
    @ObservationIgnored private var keyAsked: String?

    /// How long "Changed since you opened it" stays (ui-spec 6.1.5's states: 4 s).
    public static let changedSinceSeconds = 4

    /// Where the tab is kept, for every session of the window.
    public static let tabKey = "low.inspector.tab"

    /// Where a session's kept marks are kept.
    public static func keptKey(_ session: SessionID) -> String {
        "low.inspector.kept.\(session.rawValue)"
    }

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        tab = env.defaults.value(InspectorTab.self, forKey: InspectorModel.tabKey) ?? .changes
        link = SessionLink.of(session, env: env)
        kept = Set(
            env.defaults.value([HunkMark].self, forKey: InspectorModel.keptKey(session)) ?? [])
    }

    // MARK: Derived

    /// The session's inspector has the Agents tab (plan-parallel-agents 4.3): it has had a
    /// sub-agent, or the user asked for the tab.
    public var hasAgentsTab: Bool { link.agents?.hasTab ?? false }

    /// The tabs, in order: Review, Plan, Context, Model, and Agents when the session has it.
    public var tabs: [InspectorTab] {
        hasAgentsTab ? InspectorTab.allCases : InspectorTab.allCases.filter { $0 != .agents }
    }

    /// A sub-agent is live: the Agents tab's dot after its label, and its value "live".
    public var agentsLive: Bool { link.agents?.isLive ?? false }

    /// The tab on screen: the window remembers Agents like any other, and a session without
    /// the tab shows Review.
    public var shownTab: InspectorTab { tab == .agents && !hasAgentsTab ? .changes : tab }

    /// A turn is running.
    public var busy: Bool { status?.busy ?? false }
    /// The local server behind the session.
    public var server: ServerStatus? { status?.server }
    /// The model runs on this computer.
    public var isLocal: Bool { status.map(ModelFacts.isLocal) ?? false }
    /// The Context tab's numbers.
    public var contextFacts: ContextFacts? {
        status.map { ContextFacts(meter: $0.meter, local: ModelFacts.isLocal($0)) }
    }
    /// The Model tab's facts.
    public var modelFacts: ModelFacts? {
        status.map {
            ModelFacts(
                status: $0, session: session, cwd: cwd, running: runningServer(of: $0),
                overviewKnown: overviewKnown?() ?? false)
        }
    }

    /// The overview's running server of the session's local model, if any.
    private func runningServer(of status: Status) -> RunningServer? {
        guard let local = ModelFacts.localID(status) else { return nil }
        return runningServer?(local)
    }

    /// "Stop model": the session's local model runs or loads.
    public var canStopModel: Bool {
        guard let status, ModelFacts.localID(status) != nil else { return false }
        return status.server != nil || status.loading != nil
    }

    /// "Stop model": the app asks first when other sessions use it.
    public func stopModel() {
        guard canStopModel, let status, let local = ModelFacts.localID(status) else { return }
        onStopModel?(local)
    }

    /// How many lines of the server log the Model tab shows (6.1.5).
    public static let serverLogLines = 50

    /// The disclosure "Server log" opened: read the local model's log's last lines.
    public func loadServerLog() async {
        guard let status, let local = ModelFacts.localID(status),
            let lines = try? await client.serverLog(local, lines: Self.serverLogLines)
        else { return }
        if lines != serverLog { serverLog = lines }
    }

    /// "Open the log file".
    public func openServerLog() {
        guard let status, let local = ModelFacts.localID(status),
            let url = ModelsModel.logURL(of: local, env: env)
        else { return }
        env.urls.open(url)
    }
    /// The session is in plan mode: the Plan tab says nothing changes until a plan is
    /// approved.
    public var planMode: Bool { status?.mode == .plan }

    /// The changed file whose diff is shown.
    public var selectedFile: ChangedFile? {
        selectedPath.flatMap { path in changes.first { $0.path == path } }
    }

    /// Lines added and removed over every changed file.
    public var totals: (added: Int, removed: Int) {
        changes.reduce((0, 0)) { ($0.0 + $1.added, $0.1 + $1.removed) }
    }

    /// The Changes tab's badge, "2"; `nil` with no changes.
    public var changesBadge: String? { changes.isEmpty ? nil : String(changes.count) }
    /// The badge in words, for assistive technology: "2 files".
    public var changesBadgeValue: String? {
        changes.isEmpty ? nil : InspectorModel.files(changes.count)
    }
    /// "2 files changed".
    public var changesSummary: String { "\(InspectorModel.files(changes.count)) changed" }

    /// To-dos done.
    public var doneCount: Int { todos.filter { $0.status == .done }.count }
    /// The Plan tab's badge, "3/5"; `nil` without a plan.
    public var planBadge: String? { todos.isEmpty ? nil : "\(doneCount)/\(todos.count)" }
    /// The badge in words: "3 of 5".
    public var planBadgeValue: String? { todos.isEmpty ? nil : "\(doneCount) of \(todos.count)" }
    /// "3 of 5 done".
    public var planSummary: String { "\(doneCount) of \(todos.count) done" }
    /// The share of the plan that is done, for the progress bar.
    public var planProgress: Double {
        todos.isEmpty ? 0 : Double(doneCount) / Double(todos.count)
    }

    /// The question of the context popover the user opened.
    public var contextPromptText: String? {
        contextPrompt.map {
            switch $0 {
            case .compact: ContextFacts.compactPrompt(reread: contextFacts?.reread)
            case .clear: ContextFacts.clearPrompt
            }
        }
    }

    /// The revert the user is asked to confirm, with its words for the turn's state now.
    public var revert: RevertConfirmation? {
        revertScope.map { RevertConfirmation($0, duringTurn: busy) }
    }

    /// The rewind dialog's main button can run: no turn is running.
    public var canRewind: Bool { rewind != nil && !busy }

    public static func files(_ n: Int) -> String { n == 1 ? "1 file" : "\(n) files" }

    // MARK: Tabs and visibility

    /// Show a tab. Changes selects its first file when none is selected; Model asks where a
    /// cloud model's key comes from.
    public func show(_ tab: InspectorTab) {
        if self.tab != tab {
            self.tab = tab
            env.defaults.setValue(tab, forKey: InspectorModel.tabKey)
        }
        prepare()
    }

    /// The inspector came on screen, for this session. It takes the tab the window shows
    /// now, which another session may have changed.
    public func appeared() {
        if let saved = env.defaults.value(InspectorTab.self, forKey: InspectorModel.tabKey),
            saved != tab
        {
            tab = saved
        }
        hosts += 1
        isShown = true
        prepare()
    }

    /// The inspector left the screen. Review mode shows the tab too while the inspector is
    /// closed: it is shown while either is.
    public func disappeared() {
        hosts = max(0, hosts - 1)
        isShown = hosts > 0
    }

    /// Wait for the work this model started (a diff, the key's source) to end. For tests
    /// and previews.
    public func settle() async {
        while true {
            let pending = work + Array(diffTasks.values)
            work = []
            diffTasks = [:]
            guard !pending.isEmpty else { return }
            for task in pending { await task.value }
        }
    }

    /// What the tab on screen needs: the first file's diff, or the key's source.
    private func prepare() {
        guard isShown else { return }
        switch tab {
        case .changes: selectFirst()
        case .model:
            loadKey()
            loadOverview()
        case .context: loadContextFiles()
        case .plan, .agents: break
        }
    }

    /// The Model tab is on screen for a local model: the overview is asked for once.
    private func loadOverview() {
        guard let status, ModelFacts.localID(status) != nil, let ask = onShowLocalModel else {
            return
        }
        work.append(Task { await ask() })
    }

    /// The Review tab is on screen without a selection: select its first file.
    private func selectFirst() {
        guard isShown, tab == .changes, selectedPath == nil, let first = changes.first else {
            return
        }
        select(first.path)
    }

    // MARK: Review: files and diffs

    /// Select a file: the keys act on it, its section scrolls into view and its diff is
    /// asked for (`session.diff`).
    public func select(_ path: String) {
        guard changes.contains(where: { $0.path == path }) else { return }
        selectedPath = path
        if focusedHunk?.path != path { focusedHunk = nil }
        folded.remove(path)
        needDiff(path)
        scroll(to: .file(path))
    }

    /// The selected file's diff.
    public var diff: DiffLoad { selectedPath.flatMap { diffs[$0] } ?? .none }

    /// "Mention": puts the reference to the selected file, and to a hunk of it if given,
    /// into the composer.
    public func comment(hunk: String? = nil) {
        guard let path = selectedPath else { return }
        onComment?(InspectorModel.reference(path: path, hunk: hunk))
    }

    /// A file's section neared the view: ask for its diff, once.
    public func needDiff(_ path: String) {
        guard changes.contains(where: { $0.path == path }) else { return }
        switch diffs[path] {
        case nil, .some(.none): loadDiff(path, keepShown: false)
        default: break
        }
    }

    /// "Try again" after a diff could not be loaded; the selected file's without a path.
    public func retryDiff(_ path: String? = nil) {
        guard let path = path ?? selectedPath else { return }
        loadDiff(path, keepShown: false)
    }

    /// The reference "Comment to the agent" puts into the composer: the lines of a hunk in
    /// the file as it is now, `@src/lexer.rs:40-49` for `@@ -40,8 +40,10 @@`, or just
    /// `@src/lexer.rs` without one.
    public static func reference(path: String, hunk: String? = nil) -> String {
        guard let hunk, let range = newRange(hunk) else { return "@\(path)" }
        return range.count > 1
            ? "@\(path):\(range.start)-\(range.start + range.count - 1)"
            : "@\(path):\(range.start)"
    }

    /// "Copy path": the path as the list shows it.
    public func copyPath(_ path: String) {
        env.clipboard.copy(path)
    }

    /// The Model tab's copy button beside the session's id.
    public func copySessionID() {
        env.clipboard.copy(session.rawValue)
    }

    /// "Copy resume command": `low --resume <id>`.
    public func copyResumeCommand() {
        env.clipboard.copy(ModelFacts.resumeCommand(session))
    }

    /// A path of the session's folder as a file URL: as it is when absolute.
    public func url(of path: String) -> URL {
        let base = URL(fileURLWithPath: cwd.isEmpty ? "/" : cwd, isDirectory: true)
        return URL(fileURLWithPath: path, relativeTo: base).absoluteURL
    }

    /// "Open the file" with the system's default application; a file no application opens,
    /// or a program that would run, is shown selected in the file manager.
    public func openFile(_ path: String) {
        let url = url(of: path)
        if env.urls.canOpen(url) {
            env.urls.openFile(url)
        } else {
            env.urls.reveal(url)
        }
    }

    // MARK: Reverting

    /// Ask before reverting one file (its row's or the header's `undo`).
    public func askRevert(_ path: String) {
        guard connected else { return }
        guard let file = changes.first(where: { $0.path == path }), ReviewWords.canRevert(file)
        else { return }
        revertScope = .file(file)
    }

    /// "Revert all…": ask before reverting every file.
    public func askRevertAll() {
        // A file too large to keep has no revert (plan-windows-shell 2.4).
        let files = changes.filter(ReviewWords.canRevert)
        guard connected, !files.isEmpty else { return }
        revertScope = .all(files)
    }

    public func cancelRevert() {
        revertScope = nil
    }

    /// The user said yes: one `revert_file` per file, in the list's order. During a turn
    /// each waits for the turn to end, and its row reads "revert queued" until then.
    public func confirmRevert() async {
        guard let confirmation = revert else { return }
        revertScope = nil
        let listed = Set(changes.map(\.path))
        var reverted: [String] = []
        for file in confirmation.files
        where listed.contains(file.path) && !queuedReverts.contains(file.path) {
            let queued = busy
            if queued { queuedReverts.insert(file.path) }
            do {
                try await client.op(session, .revertFile(path: file.path))
                if !queued { reverted.append(file.path) }
            } catch {
                queuedReverts.remove(file.path)
            }
        }
        if let toast = Self.revertedToast(reverted) { onToast?(toast) }
    }

    /// The toast after a revert (6.9): "Reverted src/lexer.rs", or how many files.
    public nonisolated static func revertedToast(_ paths: [String]) -> String? {
        switch paths.count {
        case 0: nil
        case 1: "Reverted \(paths[0])"
        default: "Reverted \(paths.count) files"
        }
    }

    /// The toast after a rewind (6.10), in the engine's notice's words
    /// (`low_view::words::REWOUND_RESTORED_*`): "Rewound · restored 2 files. What they held
    /// is kept with this session.", or "Rewound" when no file was put back.
    public nonisolated static func rewoundToast(files: Int) -> String {
        switch files {
        case 0: "Rewound"
        case 1: "Rewound · restored 1 file. What it held is kept with this session."
        default: "Rewound · restored \(files) files. What they held is kept with this session."
        }
    }

    // MARK: Context

    /// Open the "Compact…" or "Clear…" popover.
    public func ask(_ command: ContextCommand) {
        contextPrompt = command
    }

    public func cancelContextPrompt() {
        contextPrompt = nil
    }

    /// The user said yes: `Command::Compact` or `Command::Clear`.
    public func confirmContextPrompt() async {
        guard let command = contextPrompt else { return }
        contextPrompt = nil
        await send(.command(command.command))
    }

    /// "Reload memory files".
    public func reloadMemory() async {
        await send(.command(.memoryReload))
    }

    /// "Full report": the report arrives as a block in the transcript.
    public func fullReport() async {
        await send(.command(.contextReport))
    }

    /// "Unpin" a pinned note, by its number.
    public func unpin(_ id: Int) async {
        await send(.command(.unpin(id: id)))
    }

    /// Why the context commands' tooltips say they wait: a turn is running.
    public static let waitsForTurn = "Runs when the current turn ends"

    // MARK: Rewind

    /// Open the rewind dialog for a user message, and ask which files a rewind to it would
    /// put back (`rewind_preview`). The answer arrives in a later update.
    public func beginRewind(to item: ItemID, message: String) async {
        rewind = RewindState(to: item, message: message)
        await requestPreview(item)
    }

    /// Choose one of the dialog's radios.
    public func chooseRewind(_ choice: RewindChoice) {
        rewind?.choice = choice
    }

    public func cancelRewind() {
        rewind = nil
    }

    /// "Rewind": `rewind` with the flags of the chosen radio. Does nothing during a turn,
    /// when the button is disabled.
    public func confirmRewind() async {
        guard let state = rewind, !busy else { return }
        rewind = nil
        let op = Op.rewind(
            to: state.to, conversation: state.choice.conversation, files: state.choice.files)
        guard (try? await client.op(session, op)) != nil else { return }
        if state.choice.conversation { onRewound?(state.text) }
        onToast?(Self.rewoundToast(files: state.choice.files ? state.files?.count ?? 0 : 0))
    }

    /// "Stop turn", beside the disabled "Rewind".
    public func stopTurn() async {
        await send(.interrupt)
    }

    private func requestPreview(_ item: ItemID) async {
        do {
            try await client.op(session, .rewindPreview(to: item))
        } catch {
            if rewind?.to == item, rewind?.files == nil { rewind?.previewFailed = true }
        }
    }

    // MARK: SessionPart

    public func reset(_ state: SessionState) {
        cwd = state.cwd
        todos = state.todos
        lastToolCell = max(
            lastToolCell, state.cells.filter { $0.kind == .tool }.map(\.index).max() ?? -1)
        status = state.status
        pins = state.pins
        takeFiles(state.cells, reset: true)
        rebuildPlan(state)
        queuedReverts = []
        follow(state.changes)
        // An answer the host sent while the session was attaching again is lost: ask again.
        if let open = rewind, open.files == nil, !open.previewFailed {
            work.append(Task { await self.requestPreview(open.to) })
        }
    }

    public func apply(_ update: SessionUpdate) {
        let wasBusy = busy
        let wasLocal = status.flatMap(ModelFacts.localID)
        if let status = update.status {
            self.status = status
            // Another local model on the Model tab: as if the tab came on screen again.
            let local = ModelFacts.localID(status)
            if local != wasLocal, local != nil, isShown, tab == .model { loadOverview() }
        }
        followPlan(update)
        takeFiles(update.cells.compactMap { if case .put(let c) = $0 { c } else { nil } })
        if let todos = update.todos { self.todos = todos }
        if let pins = update.pins { self.pins = pins }
        if let changes = update.changes { follow(changes) }
        // A whole update after the turn ended: any revert still marked has been taken.
        if !wasBusy, !busy, !queuedReverts.isEmpty { queuedReverts = [] }
        if !wasBusy, !busy, !queuedHunks.isEmpty { queuedHunks = [] }
        if let preview = update.rewindPreview, rewind?.to == preview.to {
            rewind?.files = preview.files
            rewind?.notes = preview.notes ?? []
            rewind?.previewFailed = false
        }
    }

    // MARK: Private

    /// Take a new list of changes: drop what belonged to files that left, ask again for
    /// the diffs of files that changed (keeping them on screen until the answer), follow
    /// the selection.
    private func follow(_ new: [ChangedFile]) {
        let before = Dictionary(changes.map { ($0.path, $0) }) { first, _ in first }
        let hadList = !changes.isEmpty
        changes = new
        let rows = Dictionary(new.map { ($0.path, $0) }) { first, _ in first }
        // While the reader is scrolled away, what changed waits behind the pill.
        if hadList, scrolledAway, isShown, tab == .changes {
            let moved = new.map(\.path).filter { rows[$0] != before[$0] }
            let unseen =
                unseenChanges.filter { rows[$0] != nil }
                + moved.filter { !unseenChanges.contains($0) }
            if unseen != unseenChanges { unseenChanges = unseen }
        } else if unseenChanges.contains(where: { rows[$0] == nil }) {
            unseenChanges = unseenChanges.filter { rows[$0] != nil }
        }
        for path in changedSince where rows[path] == nil { clearChangedSince(path) }

        let marks = kept.filter { rows[$0.path] != nil }
        if marks != kept {
            kept = marks
            saveMarks()
        }
        let queued = queuedReverts.filter { rows[$0] != nil }
        if queued != queuedReverts { queuedReverts = queued }
        for path in diffs.keys {
            if rows[path] == nil {
                diffs[path] = nil
                files[path] = nil
                diffTokens[path, default: 0] += 1
            } else if rows[path] != before[path] {
                if diffs[path]?.isLoaded == true { reloading.insert(path) }
                loadDiff(path, keepShown: true)
            }
        }
        if let path = selectedPath, rows[path] == nil { selectedPath = nil }
        if let hunk = focusedHunk, rows[hunk.path] == nil { focusedHunk = nil }
        if let place = composing, rows[place.path] == nil { composing = nil }
        // A question about a file that is gone has no answer left.
        switch revertScope {
        case .file(let file) where rows[file.path] == nil: revertScope = nil
        case .all where new.isEmpty: revertScope = nil
        default: break
        }
        selectFirst()
    }

    /// Ask for a file's diff. `keepShown`: the file changed again, so its diff stays on
    /// screen (and where it was scrolled) until the new one arrives.
    func loadDiff(_ path: String, keepShown: Bool) {
        diffTokens[path, default: 0] += 1
        let token = diffTokens[path] ?? 0
        if !(keepShown && diffs[path]?.isLoaded == true) { diffs[path] = .loading }
        diffTasks[path] = Task { [weak self, client, session] in
            let result: DiffLoad
            var file: ReviewFile?
            do {
                let diff = try await client.diff(session, path: path)
                // Hunks, keys, labels and word marks are worked out off the main thread
                // (L-05), so a big change set does not hold up the tab's frames.
                file = await Task.detached(priority: .userInitiated) { ReviewFile(diff) }.value
                result = .loaded(diff)
            } catch {
                result = .failed("\(error)")
            }
            guard let self, self.diffTokens[path] == token else { return }
            self.took(result, file: file, for: path)
        }
    }

    /// A diff arrived: its hunks were parsed once, the kept marks of hunks it no longer has
    /// go, and a waiting "Keep file" is carried out.
    private func took(_ result: DiffLoad, file parsed: ReviewFile?, for path: String) {
        guard changes.contains(where: { $0.path == path }) else { return }
        let shown = files[path]
        let reloaded = reloading.remove(path) != nil
        if case .loaded(let diff) = result {
            let file = parsed ?? ReviewFile(diff)
            if reloaded, let shown, shown.hunks.map(\.key) != file.hunks.map(\.key),
                isShown, tab == .changes
            {
                markChangedSince(path)
            }
            files[path] = file
            let keys = Set(file.hunks.map(\.key))
            let marks = kept.filter { $0.path != path || keys.contains($0.key) }
            if keepWhenLoaded.remove(path) != nil {
                kept = marks.union(file.hunks.map { HunkMark(path: path, key: $0.key) })
                saveMarks()
            } else if marks != kept {
                kept = marks
                saveMarks()
            }
            queuedHunks = queuedHunks.filter { $0.path != path || keys.contains($0.key) }
            if let focus = focusedHunk, focus.path == path, !keys.contains(focus.key) {
                focusedHunk = nil
            }
        } else {
            files[path] = nil
        }
        diffs[path] = result
    }

    /// "Changed since you opened it" at the top of a file's section, taken away after
    /// `changedSinceSeconds` by a one-shot timer; a later change starts it again.
    private func markChangedSince(_ path: String) {
        changedSince.insert(path)
        changedSinceTimers[path]?.cancel()
        let ticker = env.ticker
        let due = ticker.now() + .seconds(InspectorModel.changedSinceSeconds)
        changedSinceTimers[path] = Task { [weak self] in
            await ticker.sleep(until: due)
            guard !Task.isCancelled, let self else { return }
            self.changedSinceTimers[path] = nil
            self.changedSince.remove(path)
        }
    }

    private func clearChangedSince(_ path: String) {
        changedSinceTimers.removeValue(forKey: path)?.cancel()
        changedSince.remove(path)
    }

    /// The Review tab's scroll left its top, or came back: back at the top, the pill goes,
    /// since what changed is in view.
    public func reviewScrolled(away: Bool) {
        if scrolledAway != away { scrolledAway = away }
        if !away, !unseenChanges.isEmpty { unseenChanges = [] }
    }

    /// The changes pill's "Show": the first file that changed is scrolled to, and the pill
    /// goes.
    public func showUnseenChanges() {
        guard let first = unseenChanges.first(where: { p in changes.contains { $0.path == p } })
        else {
            unseenChanges = []
            return
        }
        unseenChanges = []
        select(first)
    }

    /// Ask once per provider where a cloud model's key comes from.
    private func loadKey() {
        guard let status, !ModelFacts.isLocal(status) else { return }
        guard let provider = ModelRef(status.model)?.provider, keyAsked != provider else {
            return
        }
        keyAsked = provider
        work.append(
            Task { [weak self, client] in
                guard let keys = try? await client.keyStatus() else { return }
                guard let self, ModelRef(self.status?.model ?? "")?.provider == provider
                else { return }
                self.key = keys.first { $0.provider == provider }
            })
    }

    func send(_ op: Op) async {
        try? await client.op(session, op)
    }

    func saveMarks() {
        env.defaults.setValue(
            kept.isEmpty ? nil : kept.sorted(), forKey: InspectorModel.keptKey(session))
    }

    /// The new file's lines of a hunk header, `@@ -40,8 +40,10 @@`: start 40, count 10.
    static func newRange(_ hunk: String) -> (start: Int, count: Int)? {
        guard let plus = hunk.range(of: " +") else { return nil }
        let rest = hunk[plus.upperBound...].prefix { $0.isNumber || $0 == "," }
        let parts = rest.split(separator: ",", omittingEmptySubsequences: false)
        guard let start = parts.first.flatMap({ Int($0) }) else { return nil }
        let count = parts.count > 1 ? Int(parts[1]) ?? 1 : 1
        return (start, max(count, 1))
    }
}
