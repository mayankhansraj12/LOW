import Foundation
import LowClient
import LowProtocol
import Observation

/// Where the user writes (ui-spec 5.17): the draft and its caret, completion for `/` and
/// `@`, sending and answering, the history Up brings back, the messages waiting for the
/// turn to end, and the mode, model and effort pickers.
///
/// The text view reports every change of text and caret with `edited(_:caret:)` and asks
/// `key(_:_:)` what a key does. When the model changes the text itself (sending, a
/// completion, the history) it bumps `revision`, and the text view takes `draft` and
/// `caret` from it.
@MainActor @Observable public final class ComposerModel: SessionPart {
    // MARK: The text

    /// What is typed.
    public var draft = ""
    /// The caret, as a UTF-16 offset into `draft` (what the text view reports).
    public var caret = 0
    /// The text has keyboard focus; the text view reports it.
    public var isFocused = false
    /// Files dragged over the chat: what dropping them would do, by their names (plan 7.5).
    public internal(set) var dropping: ComposerDrop?
    /// Bumped each time the model changes `draft` or `caret` itself.
    public private(set) var revision = 0
    /// Bumped to ask the text view to take focus (Mod+L, the add menu).
    public private(set) var focusRequest = 0
    /// Bumped to open the model or the effort picker (Session › Model…, Effort…).
    public internal(set) var modelPickerRequest = 0
    public private(set) var effortPickerRequest = 0

    // MARK: Sending

    public private(set) var sending = false
    /// A turn is running: a message sent now waits for it.
    public private(set) var busy = false
    /// What the last `session.send` did.
    public private(set) var lastResult: SendResult?
    /// Why the last thing the composer did failed, for the app to show.
    public private(set) var lastError: String?

    // MARK: The session

    public private(set) var status: Status?
    /// Approvals and questions waiting, oldest first: a question takes the composer's text
    /// as its answer.
    public private(set) var pending: [PendingView] = []
    public private(set) var todos: [Todo] = []
    /// Messages sent during the turn that wait for it to end, oldest first. When the host
    /// sends its queue (`queued`, D9) this is that list, with the engine's ids, and a row
    /// can be taken back (`Op::Unqueue`); when it does not, the composer lists what it sent
    /// during a turn and drops each when it appears in the transcript.
    public private(set) var queued: [ComposerQueuedRow] = []
    /// The host sends the queue: the composer does not keep its own, and its rows can be
    /// taken back.
    public private(set) var hostQueue = false
    /// The session has had a turn.
    public private(set) var hasTurns = false
    /// The user said something here: a message, a command they ran, files sent. A new
    /// session is a draft until then (`AppModel.drafts`), and this is known at once,
    /// before the host's updates come back.
    public private(set) var said = false
    /// The project folder: the history is the project's.
    public private(set) var cwd = ""
    /// Every model to choose (`models.list`), which the app keeps; the model picker lists
    /// it.
    public let modelChoices: ModelChoices
    /// The ChatGPT accounts whose models use the plan (`keys.status`), read with the
    /// models when the session's model may be one of theirs.
    public private(set) var planAccounts: Set<String> = []
    /// The completion popup, while it is open.
    public internal(set) var completion: ComposerCompletion?
    /// The files that go with the message (plan-attachments 7.3), as tiles above the text,
    /// oldest first.
    public internal(set) var files: [TrayFile] = []
    /// What the tray costs in all, as `attach.plan` last said.
    public internal(set) var fileTotal: FileTotal?
    /// Why the last file was not added ("clip.mp4 is a video. LOW does not read audio or
    /// video."), for the status line at the `warn` level until the draft or the tray
    /// changes.
    public internal(set) var fileNote: String?
    /// Bumped to move focus to the tray (Tab from the text, `composer.files`).
    public internal(set) var trayFocusRequest = 0
    /// The last announcement for assistive technology ("Attached Pasted image").
    public internal(set) var announcement: String?
    /// A mode asked for and not yet confirmed by the host, so Shift+Tab pressed twice
    /// quickly moves on twice.
    private var requestedMode: PermissionMode?

    // MARK: Set by the app

    /// Why the box is disabled ("Set up a model to start"), or nil. The engine being down,
    /// no model or a session locked elsewhere are known to the app, not to this part.
    public var unavailable: String?
    /// The app's own reason, read each time the box is drawn so it follows the app's state
    /// (no model set up, 6.3); `unavailable` comes first.
    @ObservationIgnored public var appUnavailable: (@MainActor () -> String?)?
    /// Settings › General › "Send with".
    public var sendKey: ComposerSendKey = .enter
    /// How long a file query waits after the last keystroke.
    public var fileDelay = ComposerModel.fileDebounce
    /// Carries out what the composer cannot: help, the theme picker, rewinding, a new
    /// session with another model, and so on.
    @ObservationIgnored public var onIntent: (@MainActor (ComposerIntent) -> Void)?
    /// Told when the host took a message: the transcript follows the end again.
    @ObservationIgnored public var onSent: (@MainActor () -> Void)?
    /// Where a pasted image is written before it is sent (`<cache>/paste/`); `nil` takes
    /// the host's cache folder from `hello`.
    @ObservationIgnored public var pasteFolder: URL?

    // MARK: Limits

    /// Messages of a project that Up brings back (`[limits] composer_history`).
    public static let historyLimit = 50
    /// File items asked for (5.17: "best 50").
    public static let fileLimit = 50
    /// How long a file query waits (`[motion] completion_debounce_ms`).
    public static let fileDebounce = Duration.milliseconds(80)
    /// Files one drop mentions at most (`[limits] mentions_per_drop`).
    public static let mentionLimit = 10
    /// Where the history is kept: per project folder, newest last.
    static let historyKey = "low.composer.history"

    @ObservationIgnored let session: SessionID
    @ObservationIgnored let client: any LowClient
    @ObservationIgnored let env: AppEnvironment
    @ObservationIgnored private let link: SessionLink
    @ObservationIgnored private var history: [String] = []
    /// Up and Down are walking the history: the entry shown and its text.
    @ObservationIgnored private var walk: (index: Int, text: String)?
    /// The start of a word whose popup Esc closed: it stays closed for that word.
    @ObservationIgnored private var dismissed: Int?
    /// Tab on a command no one has: the popup lists every command for this first word.
    @ObservationIgnored var showAllFor: String?
    /// The draft Enter was pressed on with a command no one has: the status line says how
    /// to send it as text until the draft changes.
    public internal(set) var triedCommand: String?
    @ObservationIgnored private var fileTask: Task<Void, Never>?
    @ObservationIgnored private var work: [Int: Task<Void, Never>] = [:]
    @ObservationIgnored private var nextWork = 0
    /// The last send or op started: the next one waits for it.
    @ObservationIgnored private var lastOrdered: Task<Void, Never>?
    @ObservationIgnored private var userCells: Set<Int> = []
    @ObservationIgnored private var nextQueued = 1
    /// User cells that arrived while a `session.send` was on its way.
    @ObservationIgnored private var arrivedWhileSending: [String]?
    @ObservationIgnored private var refTask: Task<Void, Never>?
    /// The tray's plans asked for: an answer to an older one is dropped.
    @ObservationIgnored var planRound = 0

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        link = SessionLink.of(session, env: env)
        modelChoices = ModelChoices.of(env, client: client)
        link.composer = self
    }

    // MARK: - What the composer shows

    /// Slash commands for completion and help: the host's, then the user's own this
    /// session can run (`SessionState.commands`).
    public var commands: [CommandInfo] { env.info.commands + userCommands }
    /// The user's own commands (`<config>/commands`, and the folder's when trusted).
    public private(set) var userCommands: [CommandInfo] = []

    /// The permission mode, as last asked for.
    public var mode: PermissionMode { requestedMode ?? status?.mode ?? .ask }

    /// Beside the mode picker, in every mode: how the session runs its commands ("sandbox
    /// on", "sandbox off"), its own sandbox, never the one Settings has now. `nil` from a
    /// host that does not say.
    public var sandboxChip: SessionSandboxWords.Chip? {
        status?.sandbox.flatMap(SessionSandboxWords.chip)
    }

    /// The chip's tooltip: what the state means for the session's commands, and that a
    /// change in Settings applies to new sessions.
    public var sandboxTip: String {
        guard let sandbox = status?.sandbox else { return "" }
        return SessionSandboxWords.tip(sandbox, mode: mode, now: env.info.sandbox)
    }

    /// Auto may be chosen: the session's `Status.auto_allowed` first, then
    /// `Hello.auto_allowed`.
    public var autoAllowed: Bool { status?.autoAllowed ?? env.info.hello?.autoAllowed ?? false }

    /// `provider/model`.
    public var model: String { status?.model ?? "" }

    /// Where the model runs: a session with a local server runs on this computer; else
    /// where the list says its model comes from, or what its provider says.
    public var place: ModelPlace {
        if status?.server != nil { return .computer }
        switch modelChoices.row(model)?.source {
        case .local?: return .computer
        case .chatgptPlan?, .apiKey?: return .cloud
        case .server?: return .server
        case .unknown?, nil: return ModelPlace.of(model)
        }
    }

    /// The model picker's menu: every model to choose, by group, with the price of moving
    /// to a local one.
    public var modelSections: [ComposerModelSection] {
        ComposerModels.sections(
            rows: modelChoices.rows, current: model, tokens: hasTurns ? status?.meter.used ?? 0 : 0)
    }

    /// The reasoning level; nil is the provider's default.
    public var reasoning: ReasoningLevel? { status?.reasoning }

    /// The effort picker's items, as the model's `reasoning_control` allows; `nil` hides
    /// the picker.
    public var effortChoices: [ReasoningLevel?]? {
        ComposerEfforts.choices(for: status?.reasoningControl)
    }

    /// What changing the effort costs, the line under the effort picker's items.
    public var effortPrice: String {
        ComposerEfforts.price(place: place, rereadSecs: status?.meter.fullRereadSecs ?? 0)
    }

    /// The question that waits, if the first thing pending is one.
    public var question: PendingView.Ask? {
        if case .ask(let ask) = pending.first { return ask }
        return nil
    }

    public var situation: ComposerSituation {
        ComposerSituation(
            newSession: !hasTurns, running: busy, question: question != nil,
            planMode: mode == .plan, disabled: unavailable ?? appUnavailable?(), text: draft,
            hasFiles: !files.isEmpty, filesWait: filesWait)
    }

    /// The placeholder and buttons of 5.17.
    public var controls: ComposerControls { ComposerControls.of(situation) }

    public var canSend: Bool { !sending && (controls.send?.enabled ?? false) }

    /// What the status line says instead of its own text while it applies.
    public var statusHint: String? {
        if let dropping { return dropping.words }
        if let fileNote { return fileNote }
        if let commandHint { return commandHint }
        if let hint = controls.hint { return hint }
        return filesLine
    }

    /// The status line's hint is a warning: a file was not added, or one waits for a
    /// choice (the `alert` glyph before it).
    public var statusAlerts: Bool {
        if dropping == nil, fileNote == nil, commandHint != nil { return true }
        guard dropping == nil, controls.hint == nil else { return false }
        return fileNote != nil || files.contains { $0.choice != nil && $0.staged != nil }
    }

    /// A local model reading the prompt: the line on the box's top edge.
    public var reading: ReadProgressInfo? {
        guard let r = status?.reading, r.total > 0, status?.phase == .reading else { return nil }
        return r
    }

    /// The history of this project, oldest first.
    public var historyEntries: [String] { history }

    // MARK: - The text view's reports

    /// The text or the caret changed in the text view.
    public func edited(_ text: String, caret: Int) {
        if text != draft, let walk, walk.text != text { self.walk = nil }
        if text != draft, fileNote != nil { fileNote = nil }
        draft = text
        self.caret = min(max(caret, 0), text.utf16.count)
        refreshCompletion()
    }

    /// Ask the text view for focus: Mod+L, or `/` typed while focus is outside any field.
    public func requestFocus() {
        focusRequest += 1
    }

    // MARK: - Keys

    /// What a key does in the composer's text (5.17). The popup takes Up, Down, Enter, Tab
    /// and Esc while it is open.
    public func key(_ key: ComposerKey, _ context: ComposerKeyContext = ComposerKeyContext())
        -> ComposerKeyResult
    {
        let popup = completion?.isVisible == true ? completion : nil
        switch key {
        case .enter(let modifiers):
            if let popup, modifiers.isEmpty, popup.current != nil {
                // A command typed in full runs; one typed in part is put in.
                if !runsChosenCommand(popup) {
                    acceptCompletion()
                    return .handled
                }
                closeCompletion()
            }
            if !modifiers.isDisjoint(with: [.shift, .option, .control]) { return .newline }
            if modifiers.contains(.command) || sendKey == .enter {
                submit()
                return .handled
            }
            return .newline
        case .lineFeed:
            return .newline
        case .tab:
            // Tab on a command no one has lists them all.
            if (popup == nil || popup?.items.isEmpty == true), commandValidity == .unknown {
                showAllCommands()
                return .handled
            }
            guard let popup else {
                // To the tray when it has files, then to the controls (plan 7.14).
                guard files.isEmpty else {
                    focusTray()
                    return .handled
                }
                return .focusNext
            }
            if popup.current != nil { acceptCompletion() }
            return .handled
        case .backtab:
            cycleMode()
            return .handled
        case .escape:
            // Esc closes the popup; else, with an empty box, stops the turn. It never
            // clears text, and the text view's own Esc (completion) is not wanted.
            if completion != nil {
                dismissCompletion()
            } else if busy && draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                stopTurn()
            }
            return .handled
        case .up:
            if popup != nil {
                completion?.move(by: -1)
                return .handled
            }
            if draft.isEmpty || (walk != nil && context.caretOnFirstLine) {
                return recall(older: true) ? .handled : .ignored
            }
            return .ignored
        case .down:
            if popup != nil {
                completion?.move(by: 1)
                return .handled
            }
            if walk != nil && context.caretOnLastLine {
                return recall(older: false) ? .handled : .ignored
            }
            return .ignored
        case .character(let c):
            // A digit picks an option of a question when the composer is empty (5.21).
            if draft.isEmpty, let ask = question, let n = c.wholeNumberValue, (1...9).contains(n),
                n <= ask.options.count
            {
                answer(ask.options[n - 1])
                return .handled
            }
            return .ignored
        }
    }

    // MARK: - Sending

    /// Enter: answer the question that waits, or send the draft. Nothing happens while the
    /// box is disabled, empty, or a send is on its way.
    public func submit() {
        guard canSubmit else { return }
        run { [self] in
            do {
                try await send()
            } catch {
                lastError = "\(error)"
            }
        }
    }

    private var canSubmit: Bool {
        controls.enabled && !sending
            && (!draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                || (!files.isEmpty && question == nil))
            && (question != nil || filesWait == nil)
    }

    /// Send the draft, or answer the question that waits with it. The draft is cleared once
    /// the host took it, unless the host only had a note to show ("unknown command").
    @discardableResult
    public func send() async throws -> SendResult? {
        guard canSubmit else { return nil }
        // A command no one has stays in the box, and the status line says so.
        if commandValidity.map({ $0 != .known }) == true {
            triedCommand = draft
            return nil
        }
        let sent = draft
        let text = sent.trimmingCharacters(in: .whitespacesAndNewlines)
        if let ask = question {
            try await reply(ask.id, text)
            clear(sent)
            return nil
        }
        let attached = files
        let result = try await send(text, files: attached.compactMap(\.send))
        if !text.isEmpty { remember(text) }
        if result.action != .note && result.action != .unknown {
            clear(sent)
            let ids = Set(attached.map(\.id))
            files.removeAll { ids.contains($0.id) }
            fileNote = nil
            if files.isEmpty { fileTotal = nil }
        }
        return result
    }

    /// Send a text through `session.send` and carry out what the host hands back. A
    /// message sent during a turn is listed as queued until it appears in the transcript.
    @discardableResult
    public func send(_ text: String, files: [FileSend] = []) async throws -> SendResult {
        if holdsMessage {
            // No session yet: the message waits here, in the box, until one opens.
            held = text
            return SendResult(action: .unknown)
        }
        if ComposerModel.isAllowAllCommand(text), let onIntent {
            // Through the mode picker's way: the confirmation first (3.1.3).
            onIntent(.allowEverything)
            return SendResult(action: .sent)
        }
        let wasBusy = busy
        sending = true
        arrivedWhileSending = []
        defer {
            sending = false
            arrivedWhileSending = nil
        }
        let result =
            files.isEmpty
            ? try await client.send(session, text: text)
            : try await client.send(session, text: text, files: files)
        lastResult = result
        if result.action == .sent {
            let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if !files.isEmpty || ComposerModel.isMessage(t) || t.hasPrefix("!") { said = true }
            onSent?()
        }
        let arrived = arrivedWhileSending ?? []
        if !hostQueue, result.action == .sent, wasBusy, ComposerModel.isMessage(text),
            !arrived.contains(where: { $0 == text || $0.hasPrefix(text) })
        {
            queued.append(ComposerQueuedRow(id: nextQueued, text: text))
            nextQueued += 1
        }
        await perform(result)
        return result
    }

    /// `/mode allow-all` (or one of its other words: `allow_all`, `allowall`, `bypass`,
    /// `yolo`, in any case), which asks for Allow everything's confirmation instead of
    /// going to the host as typed.
    public static func isAllowAllCommand(_ text: String) -> Bool {
        let words = text.trimmingCharacters(in: .whitespacesAndNewlines)
            .split(whereSeparator: \.isWhitespace)
        guard words.count == 2, words[0] == "/mode" else { return false }
        return ["allow-all", "allow_all", "allowall", "bypass", "yolo"]
            .contains(words[1].lowercased())
    }

    /// A plain message: not a slash command, a `# ` note or a `!` command.
    static func isMessage(_ text: String) -> Bool {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.hasPrefix("/") && !t.hasPrefix("//") { return false }
        return !t.hasPrefix("# ") && !t.hasPrefix("!")
    }

    /// Answer the question that waits with one of its options (a digit, or a click).
    public func answer(_ option: String) {
        guard let ask = question else { return }
        run { [self] in
            do {
                try await reply(ask.id, option)
            } catch {
                lastError = "\(error)"
            }
        }
    }

    private func reply(_ request: RequestID, _ text: String) async throws {
        sending = true
        defer { sending = false }
        try await client.op(session, .askAnswer(request: request, answer: text))
    }

    /// Esc with an empty box: stop the running turn.
    public func stopTurn() {
        run { [self] in
            do {
                try await interrupt()
            } catch {
                lastError = "\(error)"
            }
        }
    }

    /// Stop the running turn (`Op::Interrupt`).
    public func interrupt() async throws {
        try await client.op(session, .interrupt)
    }

    /// Carry out an action `session.send` handed back.
    private func perform(_ result: SendResult) async {
        switch result.action {
        case .sent, .unknown:
            break
        // `/fork`: "Fork from here" carries it out once the session lanes build it
        // (plan-finish F5-08).
        case .fork:
            break
        // `/agents`: the inspector opens on the Agents tab.
        case .agents:
            link.agents?.ask()
            onIntent?(.openAgents)
        // `/skills` opens Settings where the skills are.
        case .usage, .settings, .models, .skills:
            openLink(result)
        case .help:
            onIntent?(.help)
        case .theme:
            if let name = result.arg {
                await switchTheme(name)
            } else {
                onIntent?(.pickTheme)
            }
        case .toggleThinking:
            env.info.showThinking.toggle()
            try? await client.setPrefs(showThinking: env.info.showThinking)
            onIntent?(.toggleThinking)
        case .rewind:
            onIntent?(.rewind(turns: Int(result.arg ?? "") ?? 1))
        case .note:
            onIntent?(.note(result.arg ?? ""))
        case .quit:
            onIntent?(.quit)
        case .switchUi:
            onIntent?(.switchView)
        }
    }

    /// `/theme name`: the theme in effect, remembered for the terminal program too.
    private func switchTheme(_ name: String) async {
        do {
            env.info.theme = try await client.theme(named: name)
            try await client.setPrefs(theme: name)
        } catch {
            onIntent?(.note("\(error)"))
        }
    }

    /// The draft once what was sent left it: empty, or what was typed after it meanwhile.
    private func clear(_ sent: String) {
        if draft == sent {
            setText("", caret: 0)
        } else if draft.hasPrefix(sent) {
            let rest = String(draft.dropFirst(sent.count))
            setText(rest, caret: rest.utf16.count)
        }
    }

    // MARK: - History

    private func loadHistory() {
        history =
            env.defaults.value([String: [String]].self, forKey: ComposerModel.historyKey)?[cwd]
            ?? []
        walk = nil
    }

    /// Keep a sent message for Up, the newest last, at most 50 per project.
    private func remember(_ text: String) {
        walk = nil
        guard history.last != text else { return }
        history.append(text)
        if history.count > ComposerModel.historyLimit {
            history.removeFirst(history.count - ComposerModel.historyLimit)
        }
        var all =
            env.defaults.value([String: [String]].self, forKey: ComposerModel.historyKey) ?? [:]
        all[cwd] = history
        env.defaults.setValue(all, forKey: ComposerModel.historyKey)
    }

    /// Up brings back the previous message; Down walks forward, and past the newest back to
    /// an empty box.
    private func recall(older: Bool) -> Bool {
        if older {
            let index: Int
            if let walk {
                guard walk.index > 0 else { return true }
                index = walk.index - 1
            } else {
                guard !history.isEmpty else { return false }
                index = history.count - 1
            }
            show(history: index)
            return true
        }
        guard let walk else { return false }
        if walk.index + 1 < history.count {
            show(history: walk.index + 1)
        } else {
            self.walk = nil
            setText("", caret: 0)
        }
        return true
    }

    private func show(history index: Int) {
        let text = history[index]
        walk = (index, text)
        setText(text, caret: text.utf16.count)
    }

    // MARK: - Completion

    func refreshCompletion() {
        if refreshAllCommands() { return }
        guard controls.enabled, let trigger = ComposerTrigger.find(in: draft, caret: caret) else {
            dismissed = nil
            closeCompletion()
            return
        }
        guard dismissed != trigger.start else {
            closeCompletion()
            return
        }
        dismissed = nil
        let old =
            completion?.trigger.kind == trigger.kind && completion?.trigger.start == trigger.start
            ? completion : nil
        switch trigger.kind {
        case .commands:
            let items = ComposerCompletion.commands(commands, matching: trigger.query)
                .map { ComposerCompletionItem(.command($0)) }
            // An alias the popup does not list (`/ask`) is a command: no popup.
            if items.isEmpty, commandValidity == .known {
                closeCompletion()
                return
            }
            let selected = old?.trigger.query == trigger.query ? old?.selected ?? 0 : 0
            completion = ComposerCompletion(
                trigger: trigger, items: items, selected: min(selected, max(0, items.count - 1)))
        case .files, .refs:
            let fetch = trigger.kind == .files ? fetchFiles : fetchRefs
            if var old {
                let changed = old.trigger.query != trigger.query
                old.trigger = trigger
                if changed { old.isLoading = true }
                completion = old
                if changed { fetch(trigger.query) }
            } else {
                completion = ComposerCompletion(
                    trigger: trigger, items: [], isLoading: true, isVisible: false)
                fetch(trigger.query)
            }
        }
    }

    func closeCompletion() {
        completion = nil
        fileTask?.cancel()
        fileTask = nil
        refTask?.cancel()
        refTask = nil
    }

    /// Turns and tool results asked for at most.
    public static let refLimit = 20

    /// Ask the host for turns and tool results by handle, `fileDelay` after the last
    /// keystroke. The popup shows only when something matches: `#` also starts ordinary
    /// words ("#hashtag"), and those should not open an empty list.
    private func fetchRefs(_ query: String) {
        refTask?.cancel()
        let delay = fileDelay
        refTask = run(ordered: false) { [self] in
            if delay > .zero { try? await Task.sleep(for: delay) }
            guard !Task.isCancelled else { return }
            let found =
                (try? await client.completeRefs(
                    session, query: query, limit: ComposerModel.refLimit)) ?? []
            guard !Task.isCancelled, var c = completion, c.kind == .refs,
                c.trigger.query == query
            else { return }
            c.items = found.map { ComposerCompletionItem(.ref($0)) }
            c.selected = 0
            c.isLoading = false
            c.isVisible = !found.isEmpty
            completion = c
        }
    }

    /// Ask the host for files, `fileDelay` after the last keystroke.
    private func fetchFiles(_ query: String) {
        fileTask?.cancel()
        let delay = fileDelay
        fileTask = run(ordered: false) { [self] in
            if delay > .zero { try? await Task.sleep(for: delay) }
            guard !Task.isCancelled else { return }
            let found =
                (try? await client.completeFiles(
                    session, query: query, limit: ComposerModel.fileLimit)) ?? []
            guard !Task.isCancelled, var c = completion, c.kind == .files,
                c.trigger.query == query
            else { return }
            c.items = found.map { ComposerCompletionItem(.file($0)) }
            c.selected = 0
            c.isLoading = false
            c.isVisible = true
            completion = c
        }
    }

    /// Enter or Tab: the item replaces the word, followed by a space.
    public func acceptCompletion(_ item: ComposerCompletionItem? = nil) {
        guard let c = completion, let item = item ?? c.current else { return }
        let units = Array(draft.utf16)
        let end = min(c.trigger.end, units.count)
        let spaceFollows = end < units.count && ComposerTrigger.isSpace(units[end])
        closeCompletion()
        // A space that already follows the word is stepped over, not doubled.
        replace(
            c.trigger.start..<end, with: item.insert + (spaceFollows ? "" : " "),
            stepOver: spaceFollows ? 1 : 0)
    }

    /// Esc: the popup closes and the text stays.
    public func dismissCompletion() {
        guard let c = completion else { return }
        showAllFor = nil
        dismissed = c.trigger.start
        closeCompletion()
    }

    /// The pointer over an item makes it the current one.
    public func selectCompletion(_ index: Int) {
        guard let c = completion, c.items.indices.contains(index) else { return }
        completion?.selected = index
    }

    // MARK: - The add menu and dropped files

    /// An item of the add menu: its character at the caret, opening the popup where it
    /// applies. A command and a note start the message, so in an empty box they are typed
    /// at its start ("/", "# ").
    public func insert(_ what: ComposerInsert) {
        let units = Array(draft.utf16)
        let at = min(caret, units.count)
        switch what {
        case .file:
            let space = at > 0 && !ComposerTrigger.isSpace(units[at - 1]) ? " " : ""
            replace(at..<at, with: space + "@")
        case .command:
            replace(at..<at, with: "/")
        case .note:
            replace(at..<at, with: draft.isEmpty ? "# " : "#")
        }
        requestFocus()
    }

    /// The chat area's composer while the first session waits for its model's download
    /// (6.3, 6.12): a message sent is held, not sent, until the session opens.
    @ObservationIgnored public var holdsMessage = false
    /// The message held; the composer takes no more.
    public private(set) var held: String?

    /// Set by the app: files dropped past the ten taken, for the toast (7.4).
    @ObservationIgnored public var onLeftOut: (@MainActor (Int) -> Void)?
    /// Set by the app: a toast about attached files ("A message takes at most 10 files; 3
    /// were left out.").
    @ObservationIgnored public var onToast: (@MainActor (String) -> Void)?
    /// The files the conversation's messages carried, oldest first, for the model picker.
    public internal(set) var conversationFiles: [FileCard] = []
    /// What choosing each model does with the chat's files ("Sends this chat's 3 files to
    /// OpenAI"), by model, while the picker is open (plan 7.10).
    public internal(set) var pickerFileLines: [String: String] = [:]

    /// The toast's words for dropped files left out (7.4, 12.5): "3 files were left out".
    public nonisolated static func leftOut(_ n: Int) -> String {
        n == 1 ? "1 file was left out" : "\(n) files were left out"
    }

    /// Files dropped on the composer: `@path` mentions at the caret, relative to the
    /// project when inside it, absolute otherwise; ten at most. Returns how many were left
    /// out.
    @discardableResult
    public func mention(_ paths: [String]) -> Int {
        let taken = paths.prefix(ComposerModel.mentionLimit).map(relative)
        guard !taken.isEmpty else { return 0 }
        if paths.count > taken.count { onLeftOut?(paths.count - taken.count) }
        let units = Array(draft.utf16)
        let at = min(caret, units.count)
        let space = at > 0 && !ComposerTrigger.isSpace(units[at - 1]) ? " " : ""
        replace(at..<at, with: space + taken.map { "@" + $0 }.joined(separator: " ") + " ")
        requestFocus()
        return paths.count - taken.count
    }

    /// Text from elsewhere in the window (a diff comment's `@src/lexer.rs:40-47`, a
    /// suggestion) at the caret, after a space when a word comes before it, then focus.
    public func insertText(_ text: String) {
        guard !text.isEmpty else { return }
        let units = Array(draft.utf16)
        let at = min(caret, units.count)
        let space = at > 0 && !ComposerTrigger.isSpace(units[at - 1]) ? " " : ""
        replace(at..<at, with: space + text)
        requestFocus()
    }

    /// Put text in an empty box, with the caret at its end, then focus (a rewound message,
    /// 6.10). False when a draft is there: it stays.
    @discardableResult
    public func fillIfEmpty(_ text: String) -> Bool {
        guard draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        setText(text, caret: text.utf16.count)
        requestFocus()
        return true
    }

    // MARK: - Attached files: see ComposerModel+Files.swift

    // MARK: - Steering (F5-05)

    /// "Send now" can steer the running turn: the host's queued rows, while a turn runs.
    public var canSendNow: Bool { hostQueue && busy }

    /// "Send now" on a queued row: the running turn takes it after the current step's tool
    /// results (`Op::Steer` with the row's id), and it leaves the queue.
    public func sendNow(_ id: Int) {
        guard canSendNow, let row = queued.first(where: { $0.id == id }) else { return }
        run { [self] in
            do {
                try await client.op(session, .steer(text: row.text, queued: id))
            } catch {
                lastError = "\(error)"
            }
        }
    }

    /// `queued.send_now`: "Send now" on the oldest queued row.
    public func sendFirstNow() {
        if let first = queued.first { sendNow(first.id) }
    }

    /// A path relative to the project when it is inside it.
    func relative(_ path: String) -> String {
        guard !cwd.isEmpty else { return path }
        let root = cwd.hasSuffix("/") ? cwd : cwd + "/"
        return path.hasPrefix(root) ? String(path.dropFirst(root.count)) : path
    }

    // MARK: - Pickers

    /// The mode picker, or Shift+Tab. Allow everything goes through its confirmation
    /// (3.1.3), which switches the session itself once the folder is confirmed; the engine
    /// takes it from no other way, so the picker never shows it before the engine does.
    public func setMode(_ mode: PermissionMode) {
        if mode == .allowAll {
            onIntent?(.allowEverything)
            return
        }
        requestedMode = mode
        run { [self] in
            do {
                try await client.op(session, .setMode(mode))
            } catch {
                requestedMode = nil
                lastError = "\(error)"
            }
        }
    }

    /// Open the model or the effort picker's menu.
    public func openPicker(_ picker: ComposerPicker) {
        switch picker {
        case .model: modelPickerRequest += 1
        case .effort: effortPickerRequest += 1
        }
    }

    /// Shift+Tab: the next permission mode.
    public func cycleMode() {
        setMode(ComposerModes.next(after: mode, autoAllowed: autoAllowed))
    }

    /// The effort picker; nil is the provider's default.
    public func setReasoning(_ level: ReasoningLevel?) {
        run { [self] in
            do {
                try await client.op(session, .setReasoning(level))
            } catch {
                lastError = "\(error)"
            }
        }
    }

    /// A queued row's take-back button: `Op::Unqueue`. The row leaves when the host's queue
    /// no longer holds it. Only the host's rows have the engine's ids.
    public func unqueue(_ id: Int) {
        guard hostQueue else { return }
        run { [self] in
            do {
                try await client.op(session, .unqueue(id: id))
            } catch {
                lastError = "\(error)"
            }
        }
    }

    /// Learn whether the model uses a ChatGPT plan. The models to choose are the app's,
    /// asked once (`ModelChoices`); a composer on its own asks for them here, once.
    public func loadModels() async {
        if !modelChoices.isLoaded { await modelChoices.load() }
        if ComposerModel.mayUsePlan(model), modelChoices.row(model)?.source != .chatgptPlan,
            let keys = try? await client.keyStatus()
        {
            planAccounts = SignIn.planAccounts(keys)
        }
    }

    /// The model is not one of the providers that take a key or run locally, so it may be
    /// a ChatGPT account's.
    nonisolated static func mayUsePlan(_ model: String) -> Bool {
        guard let slash = model.firstIndex(of: "/") else { return false }
        let provider = model[..<slash]
        return !["anthropic", "openai", "openrouter", "venice", "ollama", "local"].contains(
            provider)
    }

    /// "Using ChatGPT plan · Manage usage" shows beside the model picker.
    public var usesChatGPTPlan: Bool {
        modelChoices.row(model)?.source == .chatgptPlan
            || SignIn.usesPlan(model, accounts: planAccounts)
    }

    /// "Manage usage": ChatGPT's usage settings in the browser.
    public func openUsage() {
        env.urls.open(SignIn.usageURL)
    }

    /// Another model in the model picker: the app moves the session to it. It becomes the
    /// most recent of the picker's recent models.
    public func chooseModel(_ model: String) {
        guard model != self.model else { return }
        remember(model: model)
        onIntent?(.chooseModel(model))
    }

    /// Where the picker's recent models are kept: the app's, most recent first.
    static let recentKey = "low.composer.recentModels"
    /// Recent models the picker lists first.
    public static let recentLimit = 5

    /// The models chosen last, most recent first; the session's own model leads.
    public var recentModels: [String] {
        let kept = env.defaults.value([String].self, forKey: ComposerModel.recentKey) ?? []
        let all = (model.isEmpty ? [] : [model]) + kept.filter { $0 != model }
        return Array(all.prefix(ComposerModel.recentLimit))
    }

    private func remember(model: String) {
        var kept = env.defaults.value([String].self, forKey: ComposerModel.recentKey) ?? []
        kept.removeAll { $0 == model }
        kept.insert(model, at: 0)
        env.defaults.setValue(
            Array(kept.prefix(ComposerModel.recentLimit)), forKey: ComposerModel.recentKey)
    }

    /// The model picker's rows (plan-frontier 5.4): the recent models first, then the rest,
    /// narrowed by the filter field.
    public func pickerRows(filter: String = "") -> [PickerRow] {
        modelChoices.pickerRows(recents: recentModels, filter: filter)
    }

    /// What moving to a local model costs, by its id ("Re-reads 18K tokens · about 2.5
    /// min"), for the picker's rows.
    public var modelPrices: [String: String] {
        var out: [String: String] = [:]
        for section in modelSections {
            for item in section.items { if let price = item.price { out[item.model] = price } }
        }
        return out
    }

    /// "Manage models".
    public func manageModels() {
        onIntent?(.manageModels)
    }

    /// The plan strip.
    public func openPlan() {
        onIntent?(.openPlan)
    }

    // MARK: - Work

    /// Wait for everything the composer started (sends, ops, file queries) to finish.
    public func settle() async {
        while let (id, task) = work.first {
            await task.value
            work[id] = nil
        }
    }

    /// Start work that talks to the host. Sends and ops go out one after another, in the
    /// order they were asked for (Shift+Tab pressed three times sends three modes in turn);
    /// file queries (`ordered: false`) do not wait behind them.
    @discardableResult
    func run(ordered: Bool = true, _ body: @escaping @MainActor () async -> Void)
        -> Task<Void, Never>
    {
        nextWork += 1
        let id = nextWork
        let previous = ordered ? lastOrdered : nil
        let task = Task { [weak self] in
            await previous?.value
            await body()
            self?.work[id] = nil
        }
        work[id] = task
        if ordered { lastOrdered = task }
        return task
    }

    // MARK: - Editing the text from here

    private func setText(_ text: String, caret: Int) {
        draft = text
        self.caret = min(max(caret, 0), text.utf16.count)
        revision += 1
        refreshCompletion()
    }

    /// Replace a range of UTF-16 offsets, with the caret after the new text and
    /// `stepOver` more units.
    func replace(_ range: Range<Int>, with text: String, stepOver: Int = 0) {
        var units = Array(draft.utf16)
        let lower = min(max(range.lowerBound, 0), units.count)
        let upper = min(max(range.upperBound, lower), units.count)
        units.replaceSubrange(lower..<upper, with: Array(text.utf16))
        setText(
            String(decoding: units, as: UTF16.self),
            caret: lower + text.utf16.count + stepOver)
    }

    // MARK: - SessionPart

    public func reset(_ state: SessionState) {
        status = state.status
        busy = state.status.busy
        pending = state.pending
        todos = state.todos
        cwd = state.cwd
        userCommands = state.commands ?? []
        userCells = Set(state.cells.filter { $0.kind == .user }.map(\.index))
        conversationFiles = state.cells.flatMap { $0.files ?? [] }
        hasTurns =
            state.status.stats.turns > 0 || !userCells.isEmpty
            || state.totalCells > state.cells.count
        setQueue(state.queued)
        requestedMode = nil
        loadHistory()
    }

    public func apply(_ update: SessionUpdate) {
        if let n = update.truncate { userCells = userCells.filter { $0 < n } }
        for case .put(let cell) in update.cells {
            for card in cell.files ?? [] {
                if let i = conversationFiles.firstIndex(where: { $0.handle == card.handle }) {
                    conversationFiles[i] = card
                } else {
                    conversationFiles.append(card)
                }
            }
        }
        // A mode the engine refused comes back as a notice with no status: show the mode
        // it has, never the one asked for.
        if update.status == nil,
            update.cells.contains(where: {
                if case .put(let c) = $0 { return c.kind == .notice }
                return false
            })
        {
            requestedMode = nil
        }
        for case .put(let cell) in update.cells
        where cell.kind == .user && !userCells.contains(cell.index) {
            userCells.insert(cell.index)
            hasTurns = true
            userCellArrived(cell.text)
        }
        if let status = update.status {
            let before = self.status?.model
            self.status = status
            // Another model takes files otherwise: plan the tray again.
            if before != status.model, !files.isEmpty { replan() }
            busy = status.busy
            requestedMode = nil
            if status.stats.turns > 0 { hasTurns = true }
        }
        if let pending = update.pending { self.pending = pending }
        if let todos = update.todos { self.todos = todos }
        if let queue = update.queued { setQueue(queue) }
    }

    /// The host's queue, when it sends one; else start over with the composer's own.
    private func setQueue(_ queue: [QueuedMessage]?) {
        hostQueue = queue != nil
        queued = queue?.map { ComposerQueuedRow(id: $0.id, text: $0.text) } ?? []
    }

    /// A message appeared in the transcript: the oldest queued row that it is leaves.
    private func userCellArrived(_ text: String) {
        arrivedWhileSending?.append(text)
        guard !hostQueue, !queued.isEmpty else { return }
        let i = queued.firstIndex { text == $0.text || text.hasPrefix($0.text) } ?? 0
        queued.remove(at: i)
    }
}
