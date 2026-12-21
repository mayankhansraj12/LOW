import Foundation
import LowClient
import LowProtocol
import Observation

/// Whether the app has a host to talk to.
public enum HostState: Equatable, Sendable {
    case connecting
    case connected
    /// `stderrTail`: the host's last lines of output, for the banner.
    case disconnected(reason: String, stderrTail: [String])
}

/// A short message at the bottom right of the window (ui-spec 5.15).
public struct Toast: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable {
        case info
        case success
        case warning
        case error
    }

    /// The one thing a toast offers (6.7).
    public enum Action: Hashable, Sendable {
        /// "Show": open the session.
        case show(SessionID)
        /// "Undo": bring an archived session back.
        case unarchive(OpenRef)
        /// "New session" in a project just added.
        case newSession(ProjectID)
        /// "Start a session": a model just downloaded.
        case startSession
        /// "Show": the model manager, for a download that failed.
        case showDownloads
        /// "Insert the old message": a rewound message, into its session's composer, which
        /// held a draft (6.10).
        case insertMessage(SessionID, String)
        /// "Use in this session": a model just made the default, for the session on screen.
        case useModel(SessionID, String)
        /// "Undo": a review comment just deleted, back among the session's drafts.
        case restoreComment(SessionID, ReviewComment)

        /// The button's words.
        public var label: String {
            switch self {
            case .show, .showDownloads: "Show"
            case .unarchive, .restoreComment: "Undo"
            case .newSession: "New session"
            case .startSession: "Start a session"
            case .insertMessage: "Insert the old message"
            case .useModel: "Use in this session"
            }
        }
    }

    public let id: Int
    public var kind: Kind
    public var title: String
    /// At most three lines under the title.
    public var message: String?
    public var action: Action?

    public init(
        id: Int, kind: Kind, title: String, message: String? = nil, action: Action? = nil
    ) {
        self.id = id
        self.kind = kind
        self.title = title
        self.message = message
        self.action = action
    }

    /// A toast that only says something, by a notice's level.
    public init(id: Int, level: Level, text: String) {
        let kind: Kind =
            switch level {
            case .warn: .warning
            case .error: .error
            case .info, .unknown: .info
            }
        self.init(id: id, kind: kind, title: text)
    }

    /// The title, as earlier code reads it.
    public var text: String { title }

    /// The kind as a notice level.
    public var level: Level {
        switch kind {
        case .info, .success: .info
        case .warning: .warn
        case .error: .error
        }
    }

    /// An error stays until it is closed; any other toast goes after five seconds, or
    /// longer while the pointer is on it.
    public var staysUntilClosed: Bool { kind == .error }
}

/// How the engine (the host process) has been stopping (6.11).
public struct EngineHealth: Hashable, Sendable {
    /// Restarts the supervisor makes within a minute (`Supervisor.limit`).
    public static let restartLimit = 3
    /// When the engine stopped, within a minute of the last stop.
    public var stops: [Date] = []
    /// Why it stopped last, and the last lines it printed.
    public var reason: String?
    public var tail: [String] = []

    public init() {}

    /// The restart under way, 1 to 3.
    public var attempt: Int { min(stops.count, EngineHealth.restartLimit) }

    /// It stopped more often in a minute than the supervisor restarts it: it waits now.
    public var keepsStopping: Bool { stops.count > EngineHealth.restartLimit }

    mutating func stopped(at date: Date, reason: String, tail: [String]) {
        stops = stops.filter { date.timeIntervalSince($0) < 60 } + [date]
        self.reason = reason
        self.tail = tail
    }
}

/// A banner across the top of the chat area for the whole app (5.15, 6.11).
public enum AppBanner: Hashable, Sendable {
    /// "LOW's engine stopped. Restarting (attempt 2 of 3)." Error.
    case engineStopped(attempt: Int, limit: Int)
    /// "No model is set up." with "Set up a model". Neutral.
    case noModel
    /// "config.toml has an error on line 14: expected a string." with Open config.toml and
    /// Reload. Error; LOW runs on defaults.
    case configProblem(ConfigProblem)
}

/// A banner across the top of the chat area for the session on screen (6.11).
public enum SessionBanner: Hashable, Sendable {
    /// "The folder ~/code/api-server was not found." Warning; the composer is disabled.
    case folderMissing(path: String)
    /// "bonsai-2.5-27b could not be loaded." Error.
    case couldNotLoad(model: String)
    /// The session could not be opened; the host's words. Error.
    case openFailed(String)
    /// The model onboarding chose is still downloading (6.3, "Finishing"). Neutral.
    case downloading(name: String, percent: Int)
    /// The session's own problem (`Status.problem`): its words and buttons (6.11).
    case problem(ProblemBanner)
}

/// Why the selected session is not shown.
public enum OpenProblem: Hashable, Sendable {
    /// Open in another LOW process (`locked`): "It is in use by low in a terminal (process
    /// 4242).", from the error's data; the host's words when it names no process.
    case elsewhere(String)
    /// A local model could not be loaded (`open_failed`).
    case couldNotLoad(String)
    /// Anything else; the host's words.
    case failed(String)

    init(_ error: Error) {
        let text = "\(error)"
        switch (error as? LowError)?.kind {
        case .locked:
            let data = (error as? LowError)?.data
            self = .elsewhere(data.flatMap(ProblemWords.elsewhere) ?? text)
        case .openFailed: self = .couldNotLoad(text)
        default: self = .failed(text)
        }
    }
}

/// What the chat area shows (6.1, 6.11, 6.12).
public enum ChatArea: Hashable, Sendable {
    /// The engine keeps stopping, or never started: the error state.
    case engineFailure
    /// "Open a project folder".
    case noProjects
    /// "Start a session in api-server": nothing is selected.
    case pickSession(ProjectID?)
    /// The session is on its way (opening a local model, attaching).
    case opening(SessionID)
    /// The session cannot be shown.
    case problem(SessionID, OpenProblem)
    case session(SessionID)
}

/// What the header shows for the session on screen (6.1.2).
public struct HeaderInfo: Hashable, Sendable {
    public var session: SessionID
    public var project: ProjectID?
    public var projectName: String?
    public var projectPath: String?
    /// As the host has it; empty until the session has a title.
    public var title: String
    /// A new session that has not started yet.
    public var isPlaceholder: Bool
}

/// A question the app asks before it acts (4.3: archiving a working session, removing a
/// project).
public enum Confirmation: Hashable, Sendable, Identifiable {
    case archiveWorking(SessionID)
    /// Archiving (closing) an idle session whose background commands run: closing stops
    /// them (plan-windows-shell 2.3).
    case archiveWithProcesses(SessionID, running: Int)
    case removeProject(ProjectID, name: String)
    /// Stopping a local model (its id in config.toml) that open sessions use.
    case stopModel(String, sessions: Int)
    /// Removing a local model and deleting its file, of `bytes` (0: not known).
    case removeModel(String, bytes: Int)

    public var id: String {
        switch self {
        case .archiveWorking(let s): "archive:" + s.rawValue
        case .archiveWithProcesses(let s, _): "archive-processes:" + s.rawValue
        case .removeProject(let p, _): "remove:" + p.rawValue
        case .stopModel(let m, _): "stop:" + m
        case .removeModel(let m, _): "remove-model:" + m
        }
    }

    public var title: String {
        switch self {
        case .archiveWorking: AppModel.stillWorking(1)
        case .archiveWithProcesses(_, let n): ProcessWordsText.close(n)
        case .removeProject(_, let name): "Remove \(name) from LOW?"
        case .stopModel(_, let n):
            n == 1 ? "1 session uses this model." : "\(n) sessions use this model."
        case .removeModel(let m, _): "Remove \(m)?"
        }
    }

    public var message: String {
        switch self {
        case .archiveWorking: "It stops now and can be resumed later."
        case .archiveWithProcesses: ""
        case .removeProject: "The folder and its files are not touched."
        case .stopModel(_, let n):
            n == 1
                ? "If it is answering, it stops; otherwise it loads the model again on its next message."
                : "One that is answering stops; the others load it again on their next message."
        case .removeModel(_, let bytes):
            bytes > 0
                ? "The \(ModelsFormat.bytes(bytes)) file is deleted from this computer."
                : "Its file is deleted from this computer."
        }
    }

    /// The button that acts; "Cancel" is the other.
    public var actionLabel: String {
        switch self {
        case .archiveWorking: "Archive"
        case .archiveWithProcesses: ProcessWordsText.closeAndStop
        case .removeProject, .removeModel: "Remove"
        case .stopModel: "Stop"
        }
    }
}

/// Text size and density: `app.text_scale` (a percent) and `app.density` of config.toml,
/// read when the app starts and written back when the shell changes them (⌘=, ⌘−, ⌘0,
/// Compact Density) or Settings does.
public struct DisplayPrefs: Codable, Hashable, Sendable {
    /// The six steps of the text size setting (3.5), as `Tokens.TextScale.steps`.
    public static let textScaleSteps: [Double] = [0.85, 0.92, 1, 1.1, 1.25, 1.5]
    /// The keys of config.toml.
    public static let textScaleKey = "app.text_scale"
    public static let densityKey = "app.density"
    public var textScale: Double = 1
    public var compact = false

    public init(textScale: Double = 1, compact: Bool = false) {
        self.textScale = textScale
        self.compact = compact
    }

    /// From config.toml: the text size in percent and the density's name. A missing value
    /// keeps its default.
    public init(percent: Double?, density: String?) {
        self.init(
            textScale: percent.map { DisplayPrefs.nearest($0 / 100) } ?? 1,
            compact: density == "compact")
    }

    /// `app.text_scale`'s value: the size in percent.
    public var percent: Int { Int((textScale * 100).rounded()) }
    /// `app.density`'s value.
    public var density: String { compact ? "compact" : "comfortable" }

    /// The step nearest a factor.
    public static func nearest(_ scale: Double) -> Double {
        textScaleSteps.min { abs($0 - scale) < abs($1 - scale) } ?? 1
    }

    /// The next step up or down (⌘= and ⌘−), stopping at the ends.
    public static func step(_ scale: Double, up: Bool) -> Double {
        let steps = textScaleSteps
        if up { return steps.first { $0 > scale + 0.001 } ?? steps.last! }
        return steps.last { $0 < scale - 0.001 } ?? steps.first!
    }
}

/// The whole app: the route, the selection, the attached sessions, the window's layout and
/// the app-level parts. One per window.
@MainActor @Observable public final class AppModel {
    public var route: Route = .workspace {
        didSet {
            window.setRoute(route)
            // The sub-agent sheet has no place over another page.
            if route != .workspace { closeAgentSheet() }
        }
    }
    public private(set) var selection: SessionID?
    public let sessions: SessionStore
    public let sidebar: SidebarModel
    public let window: WindowModel
    public let jobs: JobsModel
    /// Every model to choose (`models.list`), for the pickers, the foot and Settings.
    public let modelChoices: ModelChoices
    public let models: ModelsModel
    /// The Usage screen's (6.13).
    public let usage: UsageModel
    public let onboarding: OnboardingModel
    public let settings: SettingsModel
    public let notifications: NotificationPolicy
    /// "Trust this folder?" before the first session of an undecided folder (`Trust.swift`).
    public let trust: TrustModel
    /// The question before a chat works in a very broad folder (the home folder).
    public let broad: BroadModel
    /// Allow everything's confirmation and "Forget confirmations" (`AllowAll.swift`).
    public let allowAll: AllowAllModel
    public var palette: PaletteModel? {
        // One modal at a time (4.3): the palette opening closes the sub-agent sheet.
        didSet { if palette != nil { closeAgentSheet() } }
    }
    /// The sub-agent sheet that is open (ui-spec 6.18): one at a time, a modal like the
    /// palette (`openAgentSheet`, `closeAgentSheet`). Leaving its session, the palette, a
    /// disconnect and a rewind that drops its sub-agent close it.
    public internal(set) var agentSheet: AgentSheetModel? {
        didSet { sessions.agentSheet = agentSheet }
    }
    public private(set) var toasts: [Toast] = []
    public private(set) var host: HostState = .connecting {
        didSet {
            guard host != oldValue else { return }
            let up = host == .connected
            for model in sessions.models.values { model.inspector.connected = up }
        }
    }
    /// New sessions with nothing said in them yet: nothing of them is saved, and leaving
    /// one (another session, New session elsewhere, closing, quitting) discards it. The
    /// first message, command or turn makes it a session ([`SessionModel.talked`]).
    public private(set) var drafts: Set<SessionID> = []
    public private(set) var engine = EngineHealth()
    /// config.toml does not read, so the host runs on defaults (6.11).
    public internal(set) var configProblem: ConfigProblem?
    /// The first message, typed while the first session's model downloads (6.3, 12.5):
    /// the chat area's own composer until the session opens.
    public internal(set) var firstMessage: ComposerModel?
    /// Why a session could not be shown, while it is selected.
    public private(set) var problems: [SessionID: OpenProblem] = [:]
    /// A question waiting in a dialog.
    public var confirmation: Confirmation?
    /// The session whose title is edited in the header.
    public var renaming: SessionID?
    public private(set) var display: DisplayPrefs
    /// Settings › Appearance › "Tool steps" (`app.tool_steps`), for every transcript.
    public private(set) var toolSteps: ToolStepsMode = .grouped
    /// Settings › Appearance › "Motion" (`app.motion`) as config.toml has it: `auto`,
    /// `full`, `balanced` or `reduced`. The window's look turns it into a tier.
    public private(set) var motionSetting = "auto"
    /// `[app] reduce_motion` in config.toml: true reduces motion as the system's setting
    /// does (3.8), whatever that says.
    public private(set) var reduceMotionSetting = false
    /// Changes when the window gains focus, so relative times are drawn again (5.13).
    public private(set) var clockTick = 0
    /// Ask the sidebar to focus its search field (⇧⌘F) or open the projects menu (⇧⌘N).
    public private(set) var searchFocusSerial = 0
    public private(set) var projectMenuSerial = 0
    /// LOW is the front application; the main window is key; it is on screen.
    public private(set) var isFrontmost = true
    public private(set) var isKeyWindow = true
    public private(set) var isVisible = true

    @ObservationIgnored public let client: any LowClient
    @ObservationIgnored public let env: AppEnvironment
    /// Set by the window's palette: what it does with the choices the app model leaves to
    /// it, for a palette the composer opens (`/help`, `/theme`).
    @ObservationIgnored public var paletteHandOff: (@MainActor (PaletteItem.Target) -> Void)?
    /// The terminal views may show the terminal's launch animation (ui-spec 6.14); the app
    /// turns it on outside the self-test and the demo. Set before sessions open.
    @ObservationIgnored public var terminalIntro = false
    /// Set by the app's scenes: bring the main window forward, for Settings' "Run setup
    /// again" and "Open the model manager".
    @ObservationIgnored public var showMainWindow: (@MainActor () -> Void)?
    /// Event batches applied so far (one per main-actor hop); the self-test counts them.
    @ObservationIgnored public private(set) var batchesApplied = 0
    @ObservationIgnored public private(set) var eventsApplied = 0
    /// Sees every batch before it is applied; the self-test names what came while idle.
    @ObservationIgnored public var eventTap: (@MainActor ([HostEvent]) -> Void)?
    @ObservationIgnored private var started = false
    @ObservationIgnored private var everConnected = false
    @ObservationIgnored private var restored = false
    @ObservationIgnored private var nextToast = 1
    /// Projects with a `session.open` of ours under way: its failure is ours to show.
    @ObservationIgnored private var opening: [ProjectID: Int] = [:]
    /// Requests from other LOW processes (`host.external`) that arrived before the start
    /// finished; `AppModel+External.swift` serves them.
    @ObservationIgnored var pendingExternal: [ExternalRequest] = []
    /// The start has finished, so requests are served as they come. Kept on the model: a set
    /// of started models by `ObjectIdentifier` matched a later model at a freed one's
    /// address, which then served an early request before its hello and lost it.
    @ObservationIgnored var servingExternal = false
    @ObservationIgnored private var focusedPane: Pane?
    /// `config_problem` events applied so far.
    @ObservationIgnored private var configEvents = 0

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        sessions = SessionStore(client: client, env: env)
        sidebar = SidebarModel(client: client, env: env)
        window = WindowModel(defaults: env.defaults)
        // Before the parts that read it, so they find this one.
        modelChoices = ModelChoices(client: client, env: env)
        jobs = JobsModel(client: client, env: env)
        // The manager shares the app's jobs, which get their events from the app.
        models = ModelsModel(client: client, env: env, jobs: jobs)
        usage = UsageModel(client: client, env: env)
        onboarding = OnboardingModel(client: client, env: env)
        settings = SettingsModel(client: client, env: env)
        notifications = NotificationPolicy(client: client, env: env)
        trust = TrustModel(client: client)
        broad = BroadModel(client: client)
        allowAll = AllowAllModel(client: client)
        display = DisplayPrefs()
        settings.activeProject = { [weak self] in
            guard let self, let id = self.selection else { return nil }
            return self.project(of: id)
        }
        usage.onOpenSession = { [weak self] id in
            guard let self else { return }
            self.route = .workspace
            Task { await self.select(id) }
        }
        models.onStop = { [weak self] local in await self?.requestStopModel(local) }
        models.onDefaultChanged = { [weak self] model in self?.defaultModelChanged(to: model) }
        models.onRemove = { [weak self] card in
            let bytes = self?.models.overview?.installed.first { $0.id == card.id }?.bytes ?? 0
            self?.confirmation = .removeModel(card.id, bytes: bytes)
        }
        let window = window
        sessions.didMake = { [weak self] model in
            model.viewMode = window.view(for: model.id)
            model.transcript.toolSteps = self?.toolSteps ?? .grouped
            let draft = window.draft(for: model.id)
            if !draft.isEmpty { model.composer.draft = draft }
            model.inspector.connected = self?.host == .connected
            // The Model tab's "Open the model manager", on Running, and "Stop model".
            model.inspector.onOpenModels = { [weak self] in self?.openModels(on: .library) }
            // Its memory bar, KV cache and queue: the overview's running server (D8).
            model.inspector.runningServer = { [weak self] local in
                self?.jobs.overview?.running.first { $0.model == local }
            }
            // Whether a local model with no server is known to be stopped (bug 14).
            model.inspector.overviewKnown = { [weak self] in self?.jobs.overview != nil }
            model.inspector.onShowLocalModel = { [weak self] in await self?.jobs.refreshOverview() }
            model.inspector.onStopModel = { [weak self] local in
                Task { await self?.requestStopModel(local) }
            }
            model.onOpenInspector = { [weak self, id = model.id] tab in
                self?.openInspector(on: tab, for: id)
            }
            // The approval's from-line: that sub-agent in the Agents tab.
            model.approvals.onShowAgent = { [weak self, id = model.id] call in
                self?.showAgent(call, for: id)
            }
            model.onFork = { [weak self, id = model.id] item in
                Task { await self?.fork(id, at: item) }
            }
            // `/rewind n`, the plan strip, and the model picker.
            model.composer.onIntent = { [weak self, weak model, id = model.id] intent in
                switch intent {
                case .rewind(let turns): model?.rewindLast(turns: turns)
                case .openPlan: self?.openInspector(on: .plan, for: id)
                case .openAgents: self?.openInspector(on: .agents, for: id)
                case .chooseModel(let chosen):
                    guard let ref = ModelRef(chosen) else { return }
                    Task { await self?.setModel(ref, for: id) }
                case .manageModels: self?.openModels()
                case .allowEverything: Task { await self?.chooseAllowAll(for: id) }
                case .toggleThinking: break
                case .help, .pickTheme, .note, .quit, .switchView, .openUsage, .openSettings,
                    .openModels:
                    self?.composerIntent(intent, for: id)
                }
            }
            let leftOut: @MainActor (Int) -> Void = { [weak self] n in
                self?.toast(Toast(id: 0, kind: .info, title: ComposerModel.leftOut(n)))
            }
            model.composer.onLeftOut = leftOut
            model.composer.onToast = { [weak self] text in
                self?.toast(Toast(id: 0, kind: .info, title: text))
            }
            model.terminal.onLeftOut = leftOut
            model.terminal.introAllowed = self?.terminalIntro ?? false
            model.inspector.onToast = { [weak self] text in
                self?.toast(Toast(id: 0, kind: .success, title: text))
            }
            model.transcript.onToast = { [weak self] text in
                self?.toast(Toast(id: 0, kind: .warning, title: text))
            }
            // A sub-agent's line in the chat, and the Agents tab's "Open transcript".
            model.transcript.onOpenAgent = { [weak self, id = model.id] call in
                self?.openAgentSheet(call, in: id)
            }
            model.agents.onOpenTranscript = { [weak self, id = model.id] call in
                self?.openAgentSheet(call, in: id)
            }
            // A running `bash` cell's call, for "Keep running in the background"
            // (`low_view::procs::can_background`).
            model.agents.callOfCell = { [weak transcript = model.transcript] index in
                guard let cell = transcript?.cell(at: index), cell.kind == .tool, cell.streaming
                else { return nil }
                return cell.call
            }
            model.inspector.onCommentDropped = { [weak self, id = model.id] comment in
                self?.toast(
                    Toast(
                        id: 0, kind: .info, title: "Comment deleted",
                        action: .restoreComment(id, comment)))
            }
            model.onSessionRequest = { [weak self] request in
                Task { await self?.request(request) }
            }
            model.onProblem = { [weak self, id = model.id] action in
                Task { await self?.perform(action, for: id) }
            }
            model.composer.appUnavailable = { [weak self, id = model.id] in
                self?.composerUnavailable(for: id)
            }
            model.onOldMessage = { [weak self, id = model.id] text in
                self?.toast(
                    Toast(
                        id: 0, kind: .info, title: "Your draft was kept",
                        message: RewindState.firstLine(text), action: .insertMessage(id, text)))
            }
        }
        // An idle row's second line: "1 background command running".
        sidebar.runningProcesses = { [weak self] id in
            self?.sessions.model(for: id)?.agents.runningProcesses ?? 0
        }
        sessions.willLeave = { model in
            window.setDraft(model.composer.draft, for: model.id)
            window.setView(model.viewMode, for: model.id)
        }
        onboarding.handoff = { [weak self] in await self?.applyOnboardingHandoff($0) }
        settings.hooks.changed = { [weak self] in self?.settingChanged($0) }
        settings.hooks.runSetup = { [weak self] in
            self?.reopenOnboarding(at: .welcome)
            self?.showMainWindow?()
        }
        settings.hooks.openModelManager = { [weak self] in
            self?.openModels()
            self?.showMainWindow?()
        }
        if client is HostConnection {
            settings.hooks.restartEngine = { [weak self] in self?.restartEngine() }
        }
        settings.hooks.notificationsTurnedOff = { [weak self] in
            self?.notifications.turnedOff ?? false
        }
        settings.hooks.toast = { [weak self] in self?.toast($0) }
        // An update that is ready restarts LOW by itself only when nothing would be lost.
        settings.update.hooks.working = { [weak self] in self?.workingCount ?? 0 }
        settings.update.hooks.unsentText = { [weak self] in self?.hasUnsentText ?? false }
        // Providers, "Usage this month" (F4-14).
        settings.hooks.openUsage = { [weak self] provider in
            guard let self, self.route != .onboarding else { return }
            self.usage.openProvider(provider)
            self.route = .usage
            // Settings is its own window: Usage shows in the main one.
            self.showMainWindow?()
        }
    }

    /// A row of config.toml changed in Settings: what the app keeps of it follows.
    private func settingChanged(_ key: String) {
        if key == "default_model", settings.writeError == nil, let model = settings.string(key) {
            defaultModelChanged(to: model)
        }
        // A server removed: its models leave the pickers.
        if key == "providers" { modelChoices.refresh() }
        if key.hasPrefix("app.notify.") {
            notifications.prefs = NotifyPrefs(
                Settings(file: "", exists: true, config: settings.config))
        }
        if key == DisplayPrefs.textScaleKey, let percent = settings.int(key) {
            display.textScale = DisplayPrefs.nearest(Double(percent) / 100)
        }
        if key == DisplayPrefs.densityKey, let density = settings.string(key) {
            display.compact = density == "compact"
        }
        if key == Self.toolStepsKey { setToolSteps(Self.toolSteps(settings.string(key))) }
        if key == Self.motionKey { motionSetting = settings.string(key) ?? "auto" }
        if key == Self.reduceMotionKey { reduceMotionSetting = settings.bool(key) }
    }

    /// Every app-level part, in the order events reach them.
    public var parts: [any AppPart] {
        [sessions, sidebar, modelChoices, jobs, models, usage, onboarding, settings, notifications]
    }

    /// The client's version, sent in `hello`.
    public static var clientVersion: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1.0"
    }

    // MARK: Projects and sessions, for code written before the sidebar model

    public var projects: [Project] { sidebar.projects }
    public var sessionsByProject: [ProjectID: [SessionRow]] { sidebar.sessionsByProject }

    /// The project a listed session belongs to.
    public func project(of session: SessionID) -> ProjectID? {
        sidebar.project(of: session)
    }

    // MARK: Starting

    /// Start event delivery, say hello, list projects and sessions, and restore the window's
    /// selection. Call once.
    public func start() async {
        guard !started else { return }
        started = true
        client.start { [weak self] events in self?.apply(events) }
        await connect()
        await restore()
        await serveExternal()
    }

    @discardableResult
    private func connect() async -> Bool {
        do {
            let info = ClientInfo(name: "LOW.app", version: Self.clientVersion)
            let events = configEvents
            let hello = try await client.hello(client: info)
            env.info.update(hello)
            // A `config_problem` event that came while hello was answered is newer.
            if configEvents == events { configProblem = hello.configProblem }
            host = .connected
            // Onboarding opens once, after the first hello; a restarted engine says hello
            // again without it.
            if !everConnected && OnboardingModel.isNeeded(hello) { route = .onboarding }
            if !everConnected { tellLowMemoryOnce(hello) }
            // Once after an update: "Updated to LOW 0.3.0." (the host says it once).
            if let update = hello.update { toast(UpdateModel.toast(update)) }
            everConnected = true
            await refreshProjects()
            await loadDisplay()
            // The models to choose, once; events keep them current. The overview is the
            // model manager's: it reads every model file, so launch never asks for it.
            await modelChoices.load()
            return true
        } catch {
            host = .disconnected(reason: "\(error)", stderrTail: [])
            return false
        }
    }

    /// Low-memory mode is on: a neutral toast says so, once (10.3).
    private func tellLowMemoryOnce(_ hello: Hello) {
        guard hello.lowMemory, env.defaults.data(forKey: Self.lowMemoryToldKey) == nil else {
            return
        }
        env.defaults.set(Data([1]), forKey: Self.lowMemoryToldKey)
        toast(Self.lowMemoryNote)
    }

    /// What the toast says (10.3).
    public static let lowMemoryNote =
        "Low-memory mode is on to leave room for the model. Change it in Settings."
    static let lowMemoryToldKey = "app.lowMemoryTold"

    /// The selection and the route the window had when the app last quit.
    private func restore() async {
        guard !restored, host == .connected else { return }
        restored = true
        let savedRoute = window.savedRoute
        if let saved = window.savedSelection, sidebar.row(saved.id) != nil {
            await select(saved.id)
        }
        if savedRoute == "models" && route == .workspace { route = .models }
    }

    public func refreshProjects() async {
        do {
            try await sidebar.refresh()
        } catch {
            toast(error)
        }
        seedNotifications()
    }

    /// The Dock badge from the listing, before any status event (6.7).
    private func seedNotifications() {
        notifications.seed(sidebar.allSessions.map { ($0.id, $0.status, $0.title) })
    }

    public func refreshSessions(_ project: ProjectID) async {
        do {
            try await sidebar.refreshSessions(project)
        } catch {
            toast(error)
        }
    }

    // MARK: Selecting

    /// Select a session (4.2): the selection changes first, so its kept screen (or its own
    /// screen with skeletons) shows on the next frame; the session left behind is parked
    /// at once, without waiting for the host; then the new one is shown (a kept one only
    /// told it is visible again, another opened if the host does not have it open and
    /// attached), and marked seen without waiting. Only what the new session needs is
    /// awaited. A draft left behind is discarded. `nil` clears the selection.
    public func select(_ id: SessionID?) async {
        // The sheet of a session left closes; it does not open again on return.
        if let sheet = agentSheet, sheet.parent != id { closeAgentSheet() }
        let previous = selection
        selection = id
        renaming = nil
        // A session clicked while a page (Local models, Usage) is up goes back to the chat.
        if route == .models || route == .usage, id != nil { route = .workspace }
        if let id { withdrawToasts(for: id) }
        var draft: SessionID?
        if let previous, previous != id, !sidebar.isPlaceholder(previous) {
            if isDraft(previous) {
                draft = previous
            } else {
                sessions.leaving(previous)
            }
        }
        if let id, !sidebar.isPlaceholder(id) {
            let project = sidebar.project(of: id)
            window.setSelection(project.map { OpenRef(project: $0, id: id) })
            if let project {
                problems[id] = nil
                // A saved session of an undecided folder waits for "Trust this folder?".
                await trust.ensureAnswered(sidebar.project(project)) { toast($0) }
                do {
                    _ = try await sessions.show(id, project: project)
                    if selection == id { Task { try? await client.seen(id) } }
                } catch {
                    if selection == id { problems[id] = OpenProblem(error) }
                }
            }
        } else if id == nil {
            window.setSelection(nil)
        }
        if let draft { await discard(draft) }
    }

    // MARK: The sub-agent sheet

    /// "Open transcript" (the Agents tab's foot, a double-click on a sub-agent's row, `T`)
    /// and a click on a sub-agent's line in the chat: the sub-agent `call` of `parent` (the
    /// session on screen when `nil`) in the sub-agent sheet. A sheet open on the same
    /// session moves to it; one open on another closes first, and so does the palette.
    /// Nothing for a session without a model.
    @discardableResult public func openAgentSheet(_ call: String, in parent: SessionID? = nil)
        -> AgentSheetModel?
    {
        guard let parent = parent ?? selection, sessions.model(for: parent) != nil else {
            return nil
        }
        if let sheet = agentSheet, sheet.isOpen, sheet.parent == parent {
            sheet.show(call)
            return sheet
        }
        closeAgentSheet()
        palette?.close()
        let sheet = AgentSheetModel(parent: parent, call: call, client: client, env: env)
        sheet.onClose = { [weak self, weak sheet] in
            guard let self, let sheet, self.agentSheet === sheet else { return }
            self.agentSheet = nil
        }
        agentSheet = sheet
        sheet.open()
        return sheet
    }

    /// Close the sub-agent sheet (Esc, the scrim, its close button): its view is detached.
    public func closeAgentSheet() {
        guard let sheet = agentSheet else { return }
        agentSheet = nil
        sheet.close()
    }

    /// Whether a session is a draft: opened by New session, with nothing said in it yet.
    /// One something was said in stops being one.
    public func isDraft(_ id: SessionID) -> Bool {
        guard drafts.contains(id) else { return false }
        if sessions.model(for: id)?.talked == true {
            drafts.remove(id)
            return false
        }
        return true
    }

    /// Leave a draft for good: the host closes it, and its row goes. Nothing of it was
    /// saved.
    private func discard(_ id: SessionID) async {
        drafts.remove(id)
        await sessions.close(id)
        sidebar.drop(id)
        window.forget(id)
    }

    /// Show the session again after a problem ("Try again").
    public func retry() async {
        guard let selection else { return }
        problems[selection] = nil
        await select(selection)
    }

    /// The session on screen in the focused window: no notification, and a finished turn
    /// counts as seen.
    public func isOnScreen(_ id: SessionID) -> Bool {
        selection == id && route == .workspace && isKeyWindow && isVisible
    }

    // MARK: New sessions and projects

    /// "New session" (⌘N): in the project of the selected session, else in the most
    /// recently used one; with no project, the folder chooser first. `model` replaces the
    /// default model ("Start a session" after a download). It opens as a draft: on a draft
    /// of the same project already, New session only shows it, and a draft left behind is
    /// discarded. Returns the session opened (or shown), `nil` when none did.
    ///
    /// A very broad folder (`Project.broad`, the home folder) is never worked in without
    /// asking: when it is the project New session would use, a new scratch folder is used
    /// instead; when it is the project named, `BroadModel` asks first.
    @discardableResult public func newSession(
        in project: ProjectID? = nil, model chosen: String? = nil
    ) async -> SessionID? {
        guard host == .connected else { return nil }
        var target =
            project ?? selection.flatMap { sidebar.project(of: $0) }
            ?? sidebar.mostRecentProject?.id
        guard let named = target else {
            await addProject(thenStartSession: true)
            return nil
        }
        if chosen == nil, let current = selection, isDraft(current),
            sidebar.project(of: current) == named
        {
            route = .workspace
            return current
        }
        if broad.needsAnswer(sidebar.project(named)) != nil {
            let choice: BroadModel.Choice =
                project == nil
                ? .scratch : await broad.ask(sidebar.project(named)) { toast($0) } ?? .workHere
            switch choice {
            case .cancel: return nil
            case .workHere: break
            case .scratch:
                guard let scratch = await scratchProject() else { return nil }
                target = scratch
            }
        }
        guard let target else { return nil }
        // An undecided folder with its own settings asks first; the session opens with the
        // answer applied.
        await trust.ensureAnswered(sidebar.project(target)) { toast($0) }
        let model = chosen ?? env.info.hello?.defaultModel ?? ""
        let placeholder = sidebar.addPlaceholder(project: target, model: model, now: now)
        route = .workspace
        await select(placeholder.id)
        opening[target, default: 0] += 1
        defer { opening[target, default: 1] -= 1 }
        do {
            let opened = try await client.openSession(.new(project: target, model: chosen))
            sessions.markOpened(opened.id)
            drafts.insert(opened.id)
            sidebar.addOpened(opened.id, project: opened.project, model: opened.model, now: now)
            sidebar.removePlaceholder(placeholder.id)
            if selection == placeholder.id {
                await select(opened.id)
            } else {
                // The user went elsewhere while it opened: a draft no one sees.
                await discard(opened.id)
                return nil
            }
            return opened.id
        } catch {
            sidebar.removePlaceholder(placeholder.id)
            if selection == placeholder.id { selection = nil }
            toast(error)
            return nil
        }
    }

    /// "Fork from here", "Fork" (F5-08): a new session from `id`'s log up to and including
    /// the item `at` (`nil`: all of it), which opens once the host has made it.
    public func fork(_ id: SessionID, at item: ItemID? = nil) async {
        guard host == .connected, let project = sidebar.project(of: id) else { return }
        do {
            let row = try await client.forkSession(id, in: project, at: item)
            await refreshProjects()
            route = .workspace
            await select(row.id)
        } catch {
            toast(error)
        }
    }

    /// A new scratch folder (`projects.scratch`), listed under "No project"; `nil` (and a
    /// toast) when the host could not make one.
    private func scratchProject() async -> ProjectID? {
        do {
            let project = try await client.scratchProject()
            await refreshProjects()
            return project.id
        } catch {
            toast(error)
            return nil
        }
    }

    /// A new session in a new scratch folder: "No project"'s New session here.
    @discardableResult public func newScratchSession() async -> SessionID? {
        guard host == .connected, let project = await scratchProject() else { return nil }
        return await newSession(in: project)
    }

    /// ⇧⌘N: the sidebar opens its menu of projects.
    public func newSessionIn() {
        window.setSidebar(true)
        projectMenuSerial += 1
    }

    /// "Add a project…": the folder chooser, then `projects.add`.
    public func addProject(thenStartSession: Bool = false) async {
        guard let url = await env.folders.pickFolder(prompt: "Add project") else { return }
        await addProject(path: url.path, thenStartSession: thenStartSession)
    }

    /// A folder chosen or dropped becomes a project (7.4). A very broad folder (the home
    /// folder) asks first; one added only for this is removed again unless the answer is
    /// "Work here", and "Use a scratch folder" starts a session in a new scratch folder.
    public func addProject(path: String, thenStartSession: Bool = false) async {
        let known = Set(sidebar.projects.map(\.id))
        do {
            let project = try await sidebar.add(path: path)
            if let choice = await broad.ask(project, failed: { toast($0) }), choice != .workHere {
                if !known.contains(project.id) {
                    try? await sidebar.remove(project.id)
                }
                if choice == .scratch { await newScratchSession() }
                return
            }
            sidebar.setOpen(project.id, true)
            if thenStartSession {
                await newSession(in: project.id)
            } else {
                toast(
                    Toast(
                        id: 0, kind: .success, title: "Added \(project.name)",
                        action: .newSession(project.id)))
            }
        } catch {
            toast(error)
        }
    }

    // MARK: Acting on sessions and projects

    public func startRename(_ id: SessionID) async {
        if selection != id { await select(id) }
        renaming = id
    }

    /// Enter in the header's title field: rename through the host. Esc cancels.
    public func commitRename(_ title: String) async {
        guard let id = renaming else { return }
        renaming = nil
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !title.isEmpty, title != sidebar.row(id)?.title else { return }
        do {
            try await sidebar.rename(id, to: title)
            sessions.model(for: id)?.title = title
        } catch {
            toast(error)
        }
    }

    public func cancelRename() {
        renaming = nil
    }

    /// "Archive" (and Backspace on a row): a working session asks first (7.8).
    public func requestArchive(_ id: SessionID) async {
        let running = sessions.model(for: id)?.agents.runningProcesses ?? 0
        if sidebar.row(id)?.status.isActive == true {
            confirmation = .archiveWorking(id)
        } else if running > 0 {
            confirmation = .archiveWithProcesses(id, running: running)
        } else {
            await archive(id)
        }
    }

    public func requestRemove(_ project: ProjectID) {
        guard let p = sidebar.project(project) else { return }
        confirmation = .removeProject(project, name: p.name)
    }

    /// The dialog's action button: the question asked, or the one the dialog showed (which
    /// may have been dismissed by the time its button runs).
    public func confirm(_ asked: Confirmation? = nil) async {
        guard let confirmation = asked ?? confirmation else { return }
        self.confirmation = nil
        switch confirmation {
        case .archiveWorking(let id):
            try? await client.closeSession(id)
            await archive(id)
        case .archiveWithProcesses(let id, let n):
            // Closing the session stops its commands: "Stopped 2 background commands."
            try? await client.closeSession(id)
            toast(Toast(id: 0, kind: .info, title: ProcessWordsText.stoppedN(n)))
            await archive(id)
        case .stopModel(let local, _):
            await stopModel(local)
        case .removeModel(let local, _):
            await models.remove(local)
        case .removeProject(let project, _):
            do {
                let gone = sidebar.sessionsByProject[project]?.map(\.id) ?? []
                try await sidebar.remove(project)
                if let selection, gone.contains(selection) { await select(nil) }
                for id in gone { window.forget(id) }
            } catch {
                toast(error)
            }
        }
    }

    private func archive(_ id: SessionID) async {
        // A draft has nothing saved to archive: it is only discarded.
        if isDraft(id) {
            if selection == id { await select(nil) } else { await discard(id) }
            return
        }
        guard let project = sidebar.project(of: id) else { return }
        do {
            try await sidebar.archive(id)
            if selection == id { await select(nil) }
            toast(
                Toast(
                    id: 0, kind: .info, title: "Session archived",
                    action: .unarchive(OpenRef(project: project, id: id))))
        } catch {
            toast(error)
        }
    }

    public func unarchive(_ ref: OpenRef) async {
        do {
            try await client.archiveSession(ref.id, in: ref.project, archived: false)
            try await sidebar.refreshSessions(ref.project)
        } catch {
            toast(error)
        }
    }

    public func setPinned(_ project: ProjectID, _ pinned: Bool) async {
        do {
            try await sidebar.setPinned(project, pinned)
        } catch {
            toast(error)
        }
    }

    /// "Copy resume command": `low --resume <id>`.
    public func copyResumeCommand(_ id: SessionID) {
        copy("low --resume \(id.rawValue)")
    }

    public func copyPath(_ project: ProjectID) {
        guard let p = sidebar.project(project) else { return }
        copy(p.path)
    }

    /// "Show in the file manager".
    public func reveal(_ project: ProjectID) {
        guard let p = sidebar.project(project) else { return }
        env.urls.open(URL(fileURLWithPath: p.path, isDirectory: true))
    }

    private func copy(_ text: String) {
        env.clipboard.copy(text)
        toast(Toast(id: 0, kind: .success, title: "Copied"))
    }

    /// Session › Stop.
    public func stopTurn() async {
        guard let model = selection.flatMap({ sessions.model(for: $0) }) else { return }
        try? await model.composer.interrupt()
    }

    /// Session › Next Mode: the next permission mode, as Shift+Tab in the composer.
    public func nextMode() async {
        guard let model = selection.flatMap({ sessions.model(for: $0) }),
            let mode = model.status.status?.mode
        else { return }
        let auto = model.status.status?.autoAllowed ?? env.info.hello?.autoAllowed ?? false
        let next = ModeCycle.next(after: mode, autoAllowed: auto)
        do {
            try await client.op(model.id, .setMode(next))
        } catch {
            toast(error)
        }
    }

    /// Choose Allow everything for `session`, else the session on screen: at once in a
    /// confirmed project, else after the dialog (`allowAll.asking`). The mode picker, the
    /// palette, `/mode allow-all` and `ComposerModel.setMode` all come here.
    public func chooseAllowAll(for session: SessionID? = nil) async {
        guard let id = session ?? selection, let project = project(of: id) else { return }
        do {
            try await allowAll.choose(session: id, project: project)
        } catch {
            toast(error)
        }
    }

    /// Session › Model…, Effort…, Compact… and Rewind Last Turn…, and the palette's session
    /// actions, for the session on screen.
    public func request(_ request: SessionRequest) async {
        guard let id = selection, let model = sessions.model(for: id) else { return }
        switch request {
        case .chooseModel, .chooseEffort:
            // The pickers are the composer's, in the rich view.
            if model.viewMode != .rich { setView(.rich, for: id) }
            model.composer.openPicker(request == .chooseModel ? .model : .effort)
        case .compact:
            model.askCompact()
        case .rewindLastTurn:
            model.rewindLast()
        case .toggleReasoning:
            model.transcript.toggleThinking()
            try? await client.setPrefs(showThinking: env.info.showThinking)
        case .toggleLastTool:
            model.transcript.toggleLastTool()
        case .latest:
            model.transcript.jumpToLatest()
        case .previousUserMessage:
            await model.transcript.previousUserMessage()
        case .nextUserMessage:
            model.transcript.nextUserMessage()
        case .copyReply:
            let transcript = model.transcript
            guard let end = transcript.latestReplyEnd ?? transcript.replyEnds.max() else { return }
            await transcript.copyReply(endingAt: end)
            toast(Toast(id: 0, kind: .success, title: "Copied"))
        case .allowOnce:
            _ = model.approvals.key(.allowOnce, ApprovalKeyContext())
        case .allowAlways:
            _ = model.approvals.key(.allowAlways, ApprovalKeyContext())
        case .deny:
            _ = model.approvals.key(.deny, ApprovalKeyContext())
        case .sendQueuedNow:
            model.composer.sendFirstNow()
        case .attachFiles:
            // The chooser is a window's: the session screen and the palette open it.
            break
        case .goToFiles:
            model.composer.focusTray()
        }
    }

    /// The palette's "Change model": the session on screen moves to another model.
    public func setModel(_ ref: ModelRef) async {
        guard let id = selection else { return }
        await setModel(ref, for: id)
    }

    /// The model picker: a session moves to another model in place (`Op::SetModel`); the
    /// engine says what it carried over and what reading it again costs.
    public func setModel(_ ref: ModelRef, for id: SessionID) async {
        do {
            try await client.op(id, .setModel(ref))
        } catch {
            toast(error)
        }
    }

    // MARK: Running and stopping local models

    /// "Run": start a local model's server (its id in config.toml). The reply comes once
    /// the load has started; `server` events say the rest.
    public func runModel(_ local: String) async {
        do {
            try await client.runModel(local)
        } catch {
            toast(error)
        }
    }

    /// "Stop" in the model manager, the inspector or the sidebar foot: sessions that use
    /// the model are asked about first (6.5).
    public func requestStopModel(_ local: String) async {
        let users = sessionsUsing(local: local)
        if users > 0 {
            confirmation = .stopModel(local, sessions: users)
        } else {
            await stopModel(local)
        }
    }

    /// Stop a local model's server, or its load, without asking.
    public func stopModel(_ local: String) async {
        do {
            try await client.stopModel(local)
        } catch {
            toast(error)
        }
        await jobs.refreshOverviewIfLoaded()
    }

    /// How many open sessions use a local model: those the overview's server lists, and
    /// those the app knows of.
    func sessionsUsing(local: String) -> Int {
        let model = JobsModel.localPrefix + local
        var ids = sessions.sessions(using: model)
        let server = jobs.overview?.running.first { $0.model == local }
        ids.formUnion(server?.sessions ?? [])
        return ids.count
    }

    // MARK: Moving between sessions

    /// The session rows as the sidebar draws them, top to bottom.
    public var sessionOrder: [SessionID] {
        sidebar.content(now: now, connected: host == .connected, selection: selection)
            .sessions.filter { !$0.isPlaceholder }.map(\.id)
    }

    /// ⇧⌘[ and ⇧⌘]: the session above or below.
    public func selectAdjacent(_ delta: Int) async {
        guard let id = SessionNavigation.step(sessionOrder, from: selection, by: delta) else {
            return
        }
        await select(id)
    }

    /// ⌘1 to ⌘9.
    public func selectNumber(_ n: Int) async {
        guard let id = SessionNavigation.nth(sessionOrder, n) else { return }
        await select(id)
    }

    /// ⇧⌘A: the next session that needs the user.
    public func selectNextWaiting() async {
        let order = sidebar.allSessions.map { (id: $0.id, waits: RowState($0.status).needsUser) }
        guard let id = SessionNavigation.nextWaiting(order, after: selection) else { return }
        await select(id)
    }

    /// A quick ⌃Tab: the session used before this one.
    public func selectPrevious() async {
        let recent = window.recent.map(\.id).filter { $0 != selection && sidebar.row($0) != nil }
        guard let id = recent.last else { return }
        await select(id)
    }

    // MARK: The window's panes and views

    public func toggleSidebar() { window.toggleSidebar() }
    public func toggleInspector() { window.toggleInspector() }

    /// The changes chip and ⇧⌘D.
    public func toggleChanges() { window.toggleChanges(for: selection) }

    /// The sub-agents chip and ⇧⌘G (plan-parallel-agents 4.2, 4.12): the inspector on
    /// Agents; again, it closes. The tab is there from then on, empty or not.
    public func toggleAgents() {
        if let id = selection { sessions.model(for: id)?.agents.ask() }
        window.toggleAgents(for: selection)
        if window.inspectorOpen, let id = selection {
            sessions.model(for: id)?.inspector.show(.agents)
        }
    }

    /// "Show in Agents" and the approval's from-line: a sub-agent selected in the Agents
    /// tab, the inspector open on it.
    public func showAgent(_ call: String, for id: SessionID) {
        sessions.model(for: id)?.agents.reveal(call: call)
        openInspector(on: .agents, for: id)
    }

    /// ⇧⌘F: the sidebar's search field.
    public func focusSearch() {
        window.setSidebar(true)
        searchFocusSerial += 1
    }

    /// F6 and Shift+F6: the next open region.
    public func focusPane(forward: Bool) {
        var open: [Pane] = [.transcript]
        if window.sidebarOpen { open.insert(.sidebar, at: 0) }
        if selection.flatMap({ sessions.model(for: $0) })?.viewMode != .terminal {
            open.append(.composer)
        }
        if window.inspectorOpen { open.append(.inspector) }
        guard let pane = PaneCycle.next(after: focusedPane, open: open, forward: forward) else {
            return
        }
        focusedPane = pane
        window.requestFocus(pane)
    }

    /// The view switch and F2.
    public func setView(_ mode: ViewMode, for id: SessionID) {
        guard let model = sessions.model(for: id) else { return }
        model.viewMode = mode
        window.setView(mode, for: id)
    }

    public func toggleTerminalView() {
        guard let id = selection, let model = sessions.model(for: id) else { return }
        setView(model.viewMode == .rich ? .terminal : .rich, for: id)
    }

    public func setInspectorTab(_ tab: InspectorTab) {
        window.setTab(tab, for: selection)
    }

    /// Open the inspector on a tab, for a session: the window's tab and the session's
    /// inspector both move to it.
    public func openInspector(on tab: InspectorTab, for id: SessionID) {
        if tab == .agents { sessions.model(for: id)?.agents.ask() }
        sessions.model(for: id)?.inspector.show(tab)
        window.setTab(tab, for: id)
        window.setInspector(true)
    }

    /// ⇧⌘M: the model manager, on `tab` or on the view it showed last.
    public func openModels(on tab: ModelsModel.Tab? = nil) {
        guard route != .onboarding else { return }
        if let tab { models.tab = tab }
        route = .models
    }

    /// The Usage screen (Mod+Shift+U, View › Usage, the palette, `/usage`): `arg` is the
    /// range `/usage` was given, or `session` for the drill-down of the session on screen.
    public func openUsage(_ arg: String? = nil) {
        guard route != .onboarding else { return }
        usage.open(arg, current: selection)
        route = .usage
    }

    /// Esc on another route: back to the sessions.
    public func back() {
        if route == .models || route == .usage { route = .workspace }
    }

    // MARK: Text size and density

    public func zoom(in up: Bool) {
        setDisplay(
            DisplayPrefs(
                textScale: DisplayPrefs.step(display.textScale, up: up), compact: display.compact))
    }

    public func zoomReset() {
        setDisplay(DisplayPrefs(textScale: 1, compact: display.compact))
    }

    /// The palette's "Text size" (6.6): one of the six steps.
    public func setTextScale(_ scale: Double) {
        setDisplay(DisplayPrefs(textScale: DisplayPrefs.nearest(scale), compact: display.compact))
    }

    public func setCompact(_ compact: Bool) {
        setDisplay(DisplayPrefs(textScale: display.textScale, compact: compact))
    }

    /// Show the new size or density at once, and write what changed to config.toml, which
    /// keeps them.
    private func setDisplay(_ prefs: DisplayPrefs) {
        guard prefs != display else { return }
        let old = display
        display = prefs
        var writes: [(String, JSONValue)] = []
        if prefs.percent != old.percent {
            writes.append((DisplayPrefs.textScaleKey, .number(Double(prefs.percent))))
        }
        if prefs.compact != old.compact {
            writes.append((DisplayPrefs.densityKey, .string(prefs.density)))
        }
        for (key, value) in writes {
            Task { [settings] in await settings.set(key, value) }
        }
    }

    /// Text size and density as config.toml has them, when the app starts.
    private func loadDisplay() async {
        guard let config = try? await client.settings() else { return }
        display = DisplayPrefs(
            percent: SettingsJSON.number(config.value(DisplayPrefs.textScaleKey)),
            density: config.value(DisplayPrefs.densityKey)?.stringValue)
        setToolSteps(Self.toolSteps(config.value(Self.toolStepsKey)?.stringValue))
        motionSetting = config.value(Self.motionKey)?.stringValue ?? "auto"
        reduceMotionSetting = config.value(Self.reduceMotionKey)?.boolValue ?? false
    }

    /// The key of config.toml for "Tool steps".
    public static let toolStepsKey = "app.tool_steps"
    /// The key of config.toml for "Motion".
    public static let motionKey = "app.motion"
    /// The key of config.toml for "Reduce motion".
    public static let reduceMotionKey = "app.reduce_motion"

    /// "Tool steps" from its value in config.toml: `grouped` (the default), `each` or
    /// `open`.
    public nonisolated static func toolSteps(_ value: String?) -> ToolStepsMode {
        switch value {
        case "each", "separate": .separate
        case "open": .open
        default: .grouped
        }
    }

    private func setToolSteps(_ mode: ToolStepsMode) {
        guard mode != toolSteps else { return }
        toolSteps = mode
        for model in sessions.models.values { model.transcript.toolSteps = mode }
        agentSheet?.transcript?.toolSteps = mode
    }

    // MARK: The window and the app

    /// The main window became key or stopped being key.
    public func windowFocusChanged(_ key: Bool) {
        guard key != isKeyWindow else { return }
        isKeyWindow = key
        if key {
            clockTick += 1
            markSeenIfFinished()
            // A kept session screen returns without `session.attach`, so the host hears
            // that it is on screen again here (L-06: its local model pre-warms).
            if let id = selection, isOnScreen(id), sidebar.row(id)?.status != .finished {
                Task { try? await client.seen(id) }
            }
        }
    }

    /// LOW became the front application, or another one did.
    public func appActiveChanged(_ active: Bool) {
        notifications.setFrontmost(active)
        guard active != isFrontmost else { return }
        isFrontmost = active
    }

    /// The window was covered or minimised, or is on screen again: the host stops or
    /// resumes sending updates (10.4).
    public func windowVisibilityChanged(_ visible: Bool) {
        guard visible != isVisible else { return }
        isVisible = visible
        Task { try? await client.setVisible(visible) }
        if visible { markSeenIfFinished() }
    }

    /// The window's content width changed.
    public func windowResized(to width: Double) {
        window.resized(to: width)
    }

    private func markSeenIfFinished() {
        guard let id = selection, isOnScreen(id), sidebar.row(id)?.status == .finished else {
            return
        }
        Task { try? await client.seen(id) }
    }

    /// Sessions with a turn at work, for the question before quitting (7.8).
    public var workingCount: Int { sidebar.workingCount }

    /// The background commands that run in the sessions open in the app: quitting stops
    /// them, so it asks first (plan-windows-shell 2.3).
    public var runningProcesses: Int {
        sessions.models.values.reduce(0) { $0 + $1.agents.runningProcesses }
    }

    /// A composer holds text that was not sent: an update waits for "Restart now" then.
    public var hasUnsentText: Bool {
        let composers = sessions.models.values.map(\.composer) + [firstMessage].compactMap { $0 }
        return composers.contains {
            !$0.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
    }

    /// "2 sessions are still working." (7.8)
    public nonisolated static func stillWorking(_ count: Int) -> String {
        count == 1 ? "1 session is still working." : "\(count) sessions are still working."
    }

    // MARK: What the window shows

    public var chatArea: ChatArea {
        if case .disconnected = host, engine.keepsStopping || !everConnected {
            return .engineFailure
        }
        if sidebar.projectsLoaded && sidebar.projects.isEmpty { return .noProjects }
        guard let selection else {
            return .pickSession(sidebar.mostRecentProject?.id)
        }
        if let problem = problems[selection] { return .problem(selection, problem) }
        if sessions.model(for: selection) != nil { return .session(selection) }
        return .opening(selection)
    }

    public var header: HeaderInfo? {
        guard let selection else { return nil }
        let project = sidebar.project(of: selection).flatMap { sidebar.project($0) }
        let title = sidebar.row(selection)?.title ?? sessions.model(for: selection)?.title ?? ""
        return HeaderInfo(
            session: selection, project: project?.id, projectName: project?.name,
            projectPath: project?.path, title: title,
            isPlaceholder: sidebar.isPlaceholder(selection))
    }

    public var appBanner: AppBanner? {
        switch host {
        case .disconnected, .connecting:
            if !engine.stops.isEmpty && !engine.keepsStopping && everConnected {
                return .engineStopped(attempt: engine.attempt, limit: EngineHealth.restartLimit)
            }
            return nil
        case .connected:
            // An error outranks the neutral banner (5.15).
            if let configProblem { return .configProblem(configProblem) }
            // After "Skip for now", until a model is set up (6.12).
            return onboarding.banner == .noModel ? .noModel : nil
        }
    }

    /// Why every composer is disabled: after "Skip for now", until a model is set up
    /// (6.3, "Finishing"). While the chosen model downloads there is no session yet: the
    /// first one opens when it is ready.
    public var composerUnavailable: String? {
        onboarding.banner == .noModel ? AppModel.noModelReason : nil
    }

    /// The composer's placeholder without a model (5.17).
    public static let noModelReason = "Set up a model to start"

    public func sessionBanner(for id: SessionID) -> SessionBanner? {
        if let problem = problems[id] {
            switch problem {
            case .couldNotLoad:
                return .couldNotLoad(model: RowText.modelName(sidebar.row(id)?.model ?? ""))
            case .failed(let text):
                return .openFailed(text)
            case .elsewhere:
                return nil
            }
        }
        if let problem = sessionProblem(of: id), let banner = problem.banner {
            return .problem(banner)
        }
        if let project = sidebar.project(of: id), sidebar.missing.contains(project),
            let p = sidebar.project(project)
        {
            return .folderMissing(path: p.path)
        }
        if case .downloading(let name, let percent) = onboarding.banner {
            return .downloading(name: name, percent: percent)
        }
        return nil
    }

    /// "Try again" in the engine's error state: start a new host now.
    public func restartEngine() {
        (client as? HostConnection)?.restart()
    }

    /// "Copy details" in the engine's error state.
    public func copyEngineDetails() {
        let lines = [engine.reason ?? hostReason].compactMap { $0 } + engine.tail
        copy(lines.joined(separator: "\n"))
    }

    /// "Open the logs folder": `<state>/logs`.
    public func openLogs() {
        guard let state = env.info.hello?.paths.state else { return }
        env.urls.open(URL(fileURLWithPath: state, isDirectory: true).appendingPathComponent("logs"))
    }

    private var hostReason: String? {
        if case .disconnected(let reason, _) = host { return reason }
        return nil
    }

    /// What the engine printed last, for the error state.
    public var engineTail: [String] {
        if case .disconnected(_, let tail) = host, !tail.isEmpty { return tail }
        return engine.tail
    }

    // MARK: Toasts

    public func toast(_ text: String, level: Level = .info) {
        toast(Toast(id: 0, level: level, text: text))
    }

    /// Show a toast; its `id` is replaced. Three are shown at most: a fourth removes the
    /// oldest.
    public func toast(_ toast: Toast) {
        var toast = toast
        toast = Toast(
            id: nextToast, kind: toast.kind, title: toast.title, message: toast.message,
            action: toast.action)
        nextToast += 1
        toasts.append(toast)
        if toasts.count > 3 { toasts.removeFirst(toasts.count - 3) }
    }

    func toast(_ error: Error) {
        toast(Toast(id: 0, kind: .error, title: "\(error)"))
    }

    public func dismissToast(_ id: Toast.ID) {
        toasts.removeAll { $0.id == id }
    }

    /// The toast's button.
    public func perform(_ action: Toast.Action, from toast: Toast.ID) async {
        dismissToast(toast)
        switch action {
        case .show(let id):
            route = .workspace
            await select(id)
        case .unarchive(let ref):
            await unarchive(ref)
        case .newSession(let project):
            await newSession(in: project)
        case .startSession:
            route = .workspace
            await newSession()
        case .showDownloads:
            openModels(on: .activity)
        case .insertMessage(let id, let text):
            sessions.model(for: id)?.composer.insertText(text)
        case .useModel(let id, let model):
            if let ref = ModelRef(model) { await setModel(ref, for: id) }
        case .restoreComment(let id, let comment):
            sessions.model(for: id)?.inspector.restoreComment(comment)
        }
    }

    /// "Make default" or Settings › Default model: new sessions use `model`. The session on
    /// screen keeps its own; when that is another, the toast offers to move it too (1.3).
    public func defaultModelChanged(to model: String) {
        var action: Toast.Action?
        if let id = selection, let current = sessions.model(for: id)?.composer.model,
            !current.isEmpty, current != model
        {
            action = .useModel(id, model)
        }
        toast(
            Toast(
                id: 0, kind: .success,
                title: "\(ModelPlace.name(model)) is the default for new sessions.",
                action: action))
    }

    /// The notification policy, with what it says while LOW is in front drawn as the
    /// window's toasts and their buttons (6.7). Call once, right after `start()`.
    public func startNotifications() {
        connectNotifications()
        notifications.onToast = { [weak self] note in self?.showNote(note) }
    }

    /// A note as a toast (6.7, "In the app"): "Show" opens its session, "Start a session"
    /// follows a model that is ready, "Show" opens the model manager after a failed
    /// download. A later note about a session replaces the earlier one.
    public func showNote(_ note: InAppNote) {
        let action: Toast.Action?
        if let session = note.note.session {
            action = .show(session)
            toasts.removeAll { $0.action == action }
        } else {
            switch note.kind {
            case .modelReady: action = .startSession
            case .downloadFailed: action = .showDownloads
            default: action = nil
            }
        }
        let kind: Toast.Kind =
            switch note.kind {
            case .modelReady: .success
            case .failed, .downloadFailed: .error
            default: .warning
            }
        toast(
            Toast(
                id: 0, kind: kind, title: note.note.title, message: note.note.body,
                action: action))
    }

    /// Viewing a session withdraws what was said about it (6.7 rule 3).
    private func withdrawToasts(for id: SessionID) {
        toasts.removeAll { $0.action == .show(id) }
    }

    // MARK: Host events

    /// Apply one batch of host events (what `LowClient.start` delivers).
    public func apply(_ events: [HostEvent]) {
        batchesApplied += 1
        eventTap?(events)
        for event in events {
            eventsApplied += 1
            let before: SessionRow? =
                if case .app(.status(let id, _, _, _)) = event { sidebar.row(id) } else { nil }
            switch event {
            case .app(let e):
                apply(e)
            case .disconnected(let reason, let tail):
                closeAgentSheet()
                host = .disconnected(reason: reason, stderrTail: tail)
                engine.stopped(at: env.clock.now(), reason: reason, tail: tail)
            case .reconnected:
                closeAgentSheet()
                host = .connecting
                Task { await reconnect() }
            case .termExit(let exit):
                // The session store shows the rich view again; the window remembers it.
                window.setView(.rich, for: exit.id)
            case .external(let request):
                receiveExternal(request)
            case .attachProgress(let progress):
                // Tokens are the app's own: the composer that staged it takes it.
                for session in sessions.models.values { session.composer.progress(progress) }
            case .session, .term, .job:
                break
            }
            if case .app(.status(let id, let status, _, _)) = event, before?.status != status {
                // A word about it in a toast still shown is out of date (6.7 rule 3); the
                // notification policy, below, says what is new.
                toasts.removeAll { $0.action == .show(id) }
            }
            for part in parts { part.apply(event) }
            if case .app(.status(let id, .finished, _, _)) = event, isOnScreen(id) {
                // A turn that ends on screen has been seen.
                Task { try? await client.seen(id) }
            }
        }
    }

    private func apply(_ event: AppEvent) {
        switch event {
        case .titled(let id, let title):
            sessions.model(for: id)?.title = title
        case .sessionsChanged(let project):
            Task { await refreshSessions(project) }
        case .projectsChanged:
            Task { await refreshProjects() }
        case .notice(let level, let text):
            toast(text, level: level)
        case .openFailed(let project, let error):
            // The `session.open` that failed reports it too; ours are shown where they were
            // asked for.
            if opening[project, default: 0] == 0 { toast(error, level: .error) }
        // The model list follows `server` and `models_changed` itself (`ModelChoices`).
        case .configProblem(let problem):
            configEvents += 1
            configProblem = problem
        case .sandbox(let status):
            env.info.sandbox = status
        case .sessionClosed(let id):
            if agentSheet?.parent == id { closeAgentSheet() }
        case .status, .sessionOpened, .server, .modelsChanged, .queue, .mcpChanged, .unknown:
            break
        }
    }

    private func reconnect() async {
        await sessions.hostRestarted()
        guard await connect() else { return }
        toast(
            Toast(
                id: 0, kind: .success, title: "Engine restarted. Your sessions were resumed."))
        if let selection { await select(selection) }
    }

    private var now: Int { Int(env.clock.now().timeIntervalSince1970) }
}
