import Foundation
import LowClient
import LowProtocol
import Observation

/// The inspector's four tabs (ui-spec 6.1.5).
public enum InspectorTab: String, CaseIterable, Codable, Hashable, Sendable {
    case changes
    case plan
    case context
    case model
}

/// The diff of the file selected in the Changes tab.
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

/// The inspector (ui-spec 6.1.5, 6.9, 6.10): what the session did to files, its plan, what
/// fills the model's context, and the model it runs on; reverting files, and the rewind
/// dialog. It follows `changes`, `todos`, `status`, `pins` and `rewind_preview` from the
/// session's updates, and remembers its tab and the reviewed marks with the window state.
@MainActor @Observable public final class InspectorModel: SessionPart {
    // MARK: What the session sends

    /// Files the session changed and has not reverted, in the order it first changed them.
    public private(set) var changes: [ChangedFile] = []
    /// The model's plan.
    public private(set) var todos: [Todo] = []
    /// The whole status: the meter, the model, the speeds, whether a turn runs.
    public private(set) var status: Status?
    /// The pinned notes; `nil` while the host does not send them (11.4, D7).
    public private(set) var pins: [Pin]?
    /// The project folder.
    public private(set) var cwd = ""

    // MARK: Tabs

    /// The tab shown. Remembered with the window state (4.6), so every session opens on it.
    public private(set) var tab: InspectorTab
    /// The inspector is on screen.
    public private(set) var isShown = false

    // MARK: Changes

    /// The file whose diff is shown.
    public private(set) var selectedPath: String?
    public private(set) var diff: DiffLoad = .none
    /// The rows the user marked as reviewed, as each was when marked. A mark goes when its
    /// file changes again (its row is no longer the same) or leaves the list.
    public private(set) var reviewed: [String: ChangedFile] = [:]
    /// Files whose revert waits for the running turn to end ("revert queued").
    public private(set) var queuedReverts: Set<String> = []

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

    /// "Comment to the agent": puts a reference such as `@src/lexer.rs:40-47` into the
    /// composer. Set by whoever composes the session's panes; the button is hidden until.
    @ObservationIgnored public var onComment: (@MainActor (String) -> Void)?
    /// "Open the model manager". The button is hidden until it is set.
    @ObservationIgnored public var onOpenModels: (@MainActor () -> Void)?
    /// The running server of a local model id (`granite-4.2-3b`) in the app's model
    /// overview, for the Model tab's memory bar, KV cache type and queue (6.1.5, D8).
    /// Without it, or without a running server, the tab has none of them.
    @ObservationIgnored public var runningServer: (@MainActor (String) -> RunningServer?)?
    /// The Model tab came on screen for a local model: ask for the overview again. Server
    /// events keep it fresh after that; nothing asks on a timer.
    @ObservationIgnored public var onShowLocalModel: (@MainActor () async -> Void)?
    /// "Stop model", with the local model's id in config.toml. The button is hidden until
    /// it is set.
    @ObservationIgnored public var onStopModel: (@MainActor (String) -> Void)?
    /// A rewind took the conversation back before a message: its text, for the composer
    /// (6.10, "Afterwards").
    @ObservationIgnored public var onRewound: (@MainActor (String) -> Void)?
    /// Set by the app: a toast after a revert or a rewind ("Rewound · 2 files restored").
    @ObservationIgnored public var onToast: (@MainActor (String) -> Void)?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    @ObservationIgnored private var diffTask: Task<Void, Never>?
    @ObservationIgnored private var diffToken = 0
    @ObservationIgnored private var work: [Task<Void, Never>] = []
    /// The provider whose key was asked about.
    @ObservationIgnored private var keyAsked: String?

    /// Where the tab is kept, for every session of the window.
    public static let tabKey = "low.inspector.tab"

    /// Where a session's reviewed marks are kept.
    public static func reviewedKey(_ session: SessionID) -> String {
        "low.inspector.reviewed.\(session.rawValue)"
    }

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        tab = env.defaults.value(InspectorTab.self, forKey: InspectorModel.tabKey) ?? .changes
        reviewed =
            env.defaults.value(
                [String: ChangedFile].self, forKey: InspectorModel.reviewedKey(session)) ?? [:]
    }

    // MARK: Derived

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
            ModelFacts(status: $0, session: session, cwd: cwd, running: runningServer(of: $0))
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
    /// "0 of 2 reviewed".
    public var reviewedSummary: String {
        "\(changes.filter { isReviewed($0.path) }.count) of \(changes.count) reviewed"
    }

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
        isShown = true
        prepare()
    }

    /// The inspector left the screen.
    public func disappeared() {
        isShown = false
    }

    /// Wait for the work this model started (a diff, the key's source) to end. For tests
    /// and previews.
    public func settle() async {
        while true {
            let pending = work + [diffTask].compactMap { $0 }
            work = []
            diffTask = nil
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
        case .plan, .context: break
        }
    }

    /// The Model tab is on screen for a local model: the overview is asked for once.
    private func loadOverview() {
        guard let status, ModelFacts.localID(status) != nil, let ask = onShowLocalModel else {
            return
        }
        work.append(Task { await ask() })
    }

    /// The Changes tab is on screen without a selection: select its first file.
    private func selectFirst() {
        guard isShown, tab == .changes, selectedPath == nil, let first = changes.first else {
            return
        }
        select(first.path)
    }

    // MARK: Changes

    /// Select a file and ask for its diff (`session.diff`).
    public func select(_ path: String) {
        guard changes.contains(where: { $0.path == path }) else { return }
        selectedPath = path
        loadDiff(keepShown: false)
    }

    /// "Try again" after the diff could not be loaded.
    public func retryDiff() {
        loadDiff(keepShown: false)
    }

    /// Whether the user marked a file as reviewed, and it has not changed since.
    public func isReviewed(_ path: String) -> Bool {
        guard let mark = reviewed[path] else { return false }
        return changes.contains { $0 == mark }
    }

    /// Tick or untick "Mark as reviewed" for a file. The mark is the user's own note, kept
    /// with the window state.
    public func setReviewed(_ path: String, _ on: Bool) {
        if on {
            guard let row = changes.first(where: { $0.path == path }) else { return }
            reviewed[path] = row
        } else {
            reviewed[path] = nil
        }
        saveMarks()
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

    /// "Comment to the agent" for the selected file, and the hunk under the pointer or with
    /// focus, if any.
    public func comment(hunk: String? = nil) {
        guard let path = selectedPath else { return }
        onComment?(InspectorModel.reference(path: path, hunk: hunk))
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

    /// "Open the file" with the system's default application.
    public func openFile(_ path: String) {
        let base = URL(fileURLWithPath: cwd.isEmpty ? "/" : cwd, isDirectory: true)
        env.urls.open(URL(fileURLWithPath: path, relativeTo: base).absoluteURL)
    }

    // MARK: Reverting

    /// Ask before reverting one file (its row's or the header's `undo`).
    public func askRevert(_ path: String) {
        guard let file = changes.first(where: { $0.path == path }) else { return }
        revertScope = .file(file)
    }

    /// "Revert all…": ask before reverting every file.
    public func askRevertAll() {
        guard !changes.isEmpty else { return }
        revertScope = .all(changes)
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

    /// The toast after a rewind (6.10): "Rewound · 2 files restored", or "Rewound" when no
    /// file was put back.
    public nonisolated static func rewoundToast(files: Int) -> String {
        switch files {
        case 0: "Rewound"
        case 1: "Rewound · 1 file restored"
        default: "Rewound · \(files) files restored"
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
        status = state.status
        pins = state.pins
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
        if let todos = update.todos { self.todos = todos }
        if let pins = update.pins { self.pins = pins }
        if let changes = update.changes { follow(changes) }
        // A whole update after the turn ended: any revert still marked has been taken.
        if !wasBusy, !busy, !queuedReverts.isEmpty { queuedReverts = [] }
        if let preview = update.rewindPreview, rewind?.to == preview.to {
            rewind?.files = preview.files
            rewind?.previewFailed = false
        }
    }

    // MARK: Private

    /// Take a new list of changes: drop the marks of files that changed or left, follow
    /// the selection, and ask again for the shown diff when its file changed.
    private func follow(_ new: [ChangedFile]) {
        let before = Dictionary(changes.map { ($0.path, $0) }) { first, _ in first }
        changes = new
        let rows = Dictionary(new.map { ($0.path, $0) }) { first, _ in first }

        let marks = reviewed.filter { rows[$0.key] == $0.value }
        if marks != reviewed {
            reviewed = marks
            saveMarks()
        }
        let queued = queuedReverts.filter { rows[$0] != nil }
        if queued != queuedReverts { queuedReverts = queued }

        if let path = selectedPath {
            if let row = rows[path] {
                if row != before[path] { loadDiff(keepShown: true) }
            } else {
                selectedPath = nil
                diff = .none
            }
        }
        // A question about a file that is gone has no answer left.
        switch revertScope {
        case .file(let file) where rows[file.path] == nil: revertScope = nil
        case .all where new.isEmpty: revertScope = nil
        default: break
        }
        selectFirst()
    }

    /// Ask for the selected file's diff. `keepShown`: the file changed again, so its diff
    /// stays on screen (and where it was scrolled) until the new one arrives.
    private func loadDiff(keepShown: Bool) {
        guard let path = selectedPath else {
            diff = .none
            return
        }
        diffToken += 1
        let token = diffToken
        if !(keepShown && diff.isLoaded) { diff = .loading }
        diffTask = Task { [weak self, client, session] in
            let result: DiffLoad
            do {
                result = .loaded(try await client.diff(session, path: path))
            } catch {
                result = .failed("\(error)")
            }
            guard let self, self.diffToken == token else { return }
            self.diff = result
        }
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

    private func send(_ op: Op) async {
        try? await client.op(session, op)
    }

    private func saveMarks() {
        env.defaults.setValue(
            reviewed.isEmpty ? nil : reviewed, forKey: InspectorModel.reviewedKey(session))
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
