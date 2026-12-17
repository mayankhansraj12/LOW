import Foundation
import LowClient
import LowProtocol
import Observation

/// The Settings window (ui-spec 6.4): every page's values as the host sends them, and every
/// change written at once to the place its row names: `settings.set` for config.toml,
/// `prefs.set` for ui.toml, `keys.*` for API keys, `projects.*` for projects. There is no
/// Save button. A write that fails puts the host's reason in `writeError`, for the banner
/// at the top of the page, and the control returns to the value the host last accepted.
/// (Package M7; the page actions are in the other files of this folder.)
@MainActor @Observable public final class SettingsModel: AppPart {
    // MARK: What the host sent

    /// `settings.get`: the file, whether it exists, and why it does not parse.
    public internal(set) var settings: Settings?
    /// The configuration with every change applied: what the controls show.
    public internal(set) var config: JSONValue = .object([:])
    public internal(set) var keys: [KeyStatus] = []
    /// `themes.list`: built-in themes first, then the custom ones.
    public private(set) var themeNames: [String] = []
    /// Each theme `themes.get` answered, by name.
    public internal(set) var themes: [String: Theme] = [:]
    /// The host's message for a custom theme that does not parse.
    public private(set) var themeErrors: [String: String] = [:]
    public internal(set) var projects: [Project] = []
    /// The llama-server LOW would start, from `models.overview`.
    public private(set) var serverBinary: String?
    public private(set) var isLoaded = false
    /// Why something could not be read.
    public private(set) var loadError: String?

    // MARK: Navigation and search

    public var section: SettingsSection = .general
    /// The search field's text. Sections without a match are dimmed and matching rows are
    /// highlighted for as long as it stands.
    public var query = "" {
        didSet {
            if query != oldValue { refreshSearch() }
        }
    }
    public private(set) var search = SettingsSearchResult.none
    /// A row the palette opened: highlighted until the section or the query changes.
    public private(set) var revealed: String?

    // MARK: Saving

    /// The last failed write, for the error banner.
    public internal(set) var writeError: String?

    // MARK: Allow everything

    /// How many projects have their Allow everything confirmation (`permissions.acks`),
    /// once asked.
    public internal(set) var acks: Int?
    /// "Forget confirmations" is under way.
    public internal(set) var forgettingAcks = false

    // MARK: Pages

    /// The MCP servers page's model, once the page has made one: `mcp_changed` reaches it.
    @ObservationIgnored public internal(set) var mcp: McpModel?
    /// The Permissions page's sandbox status, kept to hear another window's check.
    @ObservationIgnored public internal(set) var sandbox: SandboxModel?
    /// The project of the session on screen (the app sets it): the MCP page lists its
    /// servers too, as the egui page does.
    @ObservationIgnored public var activeProject: @MainActor () -> ProjectID? = { nil }

    /// The text of each rule card's field, by its list's key.
    public var ruleDrafts: [String: String] = [:]
    /// The parser's message for a rule that does not parse, by its list's key.
    public internal(set) var ruleErrors: [String: String] = [:]
    /// The field under the memory files.
    public var memoryFileDraft = ""
    /// Settings › Context, "Skills" (F5-04), once asked.
    public internal(set) var skills: [SkillInfo] = []
    /// "Fixed" was chosen for the port and no port is set yet.
    public internal(set) var portDraftFixed = false

    /// The provider whose row is open for a new key.
    public internal(set) var editingKey: String?
    /// The key being typed. Never logged or shown back; cleared once saved or cancelled.
    public var keyDraft = ""
    /// The host's message when a key could not be saved.
    public internal(set) var keyError: String?
    /// Each provider's last key check this run.
    public internal(set) var keyTests: [String: SettingsKeyTest] = [:]
    /// Models a key check listed, by provider, for the default model picker.
    public internal(set) var cloudModels: [String: [String]] = [:]
    /// The account whose first-time dialog is up ("You're using your ChatGPT plan").
    public internal(set) var welcome: String?
    /// The open "Add another ChatGPT account" row.
    public var accountDraft: SettingsAccountDraft?
    /// Each account row's sign-in or sign-out under way, or how the last one ended.
    public internal(set) var signIns: [String: SettingsSignIn] = [:]
    /// Ollama and the custom servers, asked for their models.
    public internal(set) var servers: [String: SettingsServerProbe] = [:]
    /// The open "Add an OpenAI-compatible server" row, or a server being edited.
    public var serverDraft: SettingsServerDraft?

    /// Settings › Keybindings.
    public let keybindings = SettingsKeybindings()
    /// The in-app update ("Update", "Restart now"): UpdateModel.swift.
    public let update: UpdateModel

    /// The project being renamed, and its new name.
    public var renaming: ProjectID?
    public var renameDraft = ""
    /// A project waiting for "Trust" or "Remove from LOW" to be confirmed.
    public var confirmingTrust: ProjectID?
    public var confirmingRemoval: ProjectID?

    /// The host answers; false after it stopped, until a new one answers.
    public private(set) var engineRunning = true

    /// What Settings asks of the rest of the app.
    @ObservationIgnored public var hooks = SettingsHooks()
    /// What Settings reads from this computer besides the host.
    @ObservationIgnored public var system = SettingsSystem.live

    @ObservationIgnored let client: any LowClient
    @ObservationIgnored public let env: AppEnvironment
    /// What the host last accepted for each key written since the last load.
    @ObservationIgnored private var confirmed: [String: JSONValue] = [:]
    /// Keys with a write on the way, and the newest value waiting behind it.
    @ObservationIgnored private var writing: Set<String> = []
    @ObservationIgnored private var waiting: [String: JSONValue] = [:]
    /// Jobs this window started, and events of key checks and model lists that came before
    /// their `jobs.start` returned.
    @ObservationIgnored private var jobs: [JobID: JobPurpose] = [:]
    @ObservationIgnored private var early: [JobID: [Job]] = [:]
    @ObservationIgnored var probed = false
    /// Sign-in jobs whose page was opened already: once per job.
    @ObservationIgnored var openedPages: Set<JobID> = []
    /// `keys.status` read again after a sign-in or sign-out.
    @ObservationIgnored var accountRefresh: Task<Void, Never>?

    enum JobPurpose {
        case keyTest(String)
        case serverList(String)
        case signIn(String)
        case signOut(String)
    }

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        update = UpdateModel(client: client)
        modelList = ModelChoices.of(env, client: client)
        keybindings.write = { [weak self] action, chords in
            self?.writeKeymap(action, chords)
        }
    }

    /// Writes of `[keys]`, in order, one at a time.
    @ObservationIgnored private var keymapWrites: Task<Void, Never>?

    /// A shortcut changed in Settings › Keybindings: `keymap.set` writes it to `[keys]`,
    /// and the app's keymap (menus, keycaps) follows at once.
    private func writeKeymap(_ action: String, _ chords: [String]?) {
        if var hello = info.hello {
            hello.keymap = keybindings.applied(to: hello.keymap)
            let (theme, showThinking) = (info.theme, info.showThinking)
            info.update(hello)
            info.theme = theme
            info.showThinking = showThinking
        }
        let before = keymapWrites
        keymapWrites = Task { [weak self, client] in
            await before?.value
            do {
                try await client.setKeymap(action: action, chords: chords)
            } catch {
                self?.writeError = Self.message(error)
            }
        }
    }

    /// Wait for the shortcut writes sent so far (tests).
    public func keymapWritten() async {
        await keymapWrites?.value
    }

    /// Every model to choose (`models.list`), which the app keeps: the "Default model"
    /// picker lists it as the composer's model picker does.
    @ObservationIgnored public let modelList: ModelChoices

    /// The "Default model" picker's menu: the models to choose by their group, the default
    /// marked. Until the host lists them, the models config.toml and the key checks name.
    public var defaultModelSections: [ComposerModelSection] {
        let current = string("default_model") ?? ""
        if !modelList.rows.isEmpty {
            return ComposerModels.sections(rows: modelList.rows, current: current, tokens: 0)
        }
        let choices = modelChoices
        return SettingsModelChoice.Group.allCases.compactMap { group in
            let items = choices.filter { $0.group == group }.map {
                ComposerModelItem(model: $0.model, name: $0.model, isCurrent: $0.model == current)
            }
            return items.isEmpty ? nil : ComposerModelSection(title: group.rawValue, items: items)
        }
    }

    /// What the host said in `hello`, shared with every model.
    public var info: HostInfo { env.info }

    // MARK: - Loading

    /// Read everything the pages show: the configuration, the keys, the themes and the
    /// projects. Called when the window opens; each part that fails says why.
    public func load() async {
        var problems: [String] = []
        do {
            let settings = try await client.settings()
            self.settings = settings
            config = settings.config
            keybindings.load(settings.config["keys"])
            confirmed = [:]
            portDraftFixed = false
        } catch {
            problems.append(Self.message(error))
        }
        do {
            keys = try await client.keyStatus()
        } catch {
            problems.append(Self.message(error))
        }
        await loadThemes(&problems)
        do {
            projects = try await client.projects()
        } catch {
            problems.append(Self.message(error))
        }
        loadError = problems.isEmpty ? nil : problems.joined(separator: " ")
        isLoaded = true
        probed = false
        refreshSearch()
    }

    /// The window closed: a key typed and not saved is dropped, not kept in memory.
    public func windowClosed() {
        cancelKey()
        serverDraft = nil
        accountDraft = nil
    }

    private func loadThemes(_ problems: inout [String]) async {
        do {
            themeNames = try await client.themes()
        } catch {
            problems.append(Self.message(error))
            return
        }
        for name in themeNames {
            do {
                themes[name] = try await client.theme(named: name)
                themeErrors[name] = nil
            } catch {
                themeErrors[name] = Self.message(error)
            }
        }
    }

    /// Read `models.overview` for the llama-server program LOW would start.
    public func loadOverview() async {
        serverBinary = try? await client.modelsOverview().machine.serverBinary
    }

    // MARK: - Host events

    public func apply(_ event: HostEvent) {
        switch event {
        case .job(let job) where job.spec == .update:
            // One update at a time, whichever window started it.
            update.follow(job)
        case .job(let job):
            if jobs[job.id] != nil {
                follow(job)
            } else {
                keepEarly(job)
            }
        case .app(.projectsChanged):
            // Only once the window has shown them; opening it reads them anyway.
            if isLoaded { Task { await refreshProjects() } }
        case .app(.mcpChanged):
            // The MCP page lists again, when it has listed before.
            if let mcp { Task { await mcp.apply(event) } }
        case .app(.sandbox(let status)):
            // A check from any window (or the host's own at start) updates the page.
            sandbox?.apply(status)
        case .disconnected:
            engineRunning = false
        case .reconnected:
            engineRunning = true
        default:
            break
        }
    }

    // MARK: - Values

    /// The value of a config.toml key, with the changes made here.
    public func value(_ key: String) -> JSONValue? {
        SettingsJSON.value(config, key)
    }

    public func bool(_ key: String) -> Bool {
        value(key)?.boolValue ?? false
    }

    public func string(_ key: String) -> String? {
        value(key)?.stringValue
    }

    public func int(_ key: String) -> Int? {
        SettingsJSON.number(value(key)).map { Int($0.rounded()) }
    }

    public func list(_ key: String) -> [String] {
        SettingsJSON.strings(value(key))
    }

    /// The value a row's control shows.
    public func current(_ row: SettingRow) -> JSONValue? {
        switch row.store {
        case .config(let key): value(key) ?? row.defaultValue
        case .prefsTheme: .string(info.theme.name)
        case .prefsShowThinking: .bool(info.showThinking)
        case .none, .unavailable: nil
        }
    }

    /// The "Default mode" cards: the row's choices, and the mode config.toml holds when
    /// the row does not list it (`auto`), so a card is always the one selected.
    public func defaultModeChoices(_ row: SettingRow) -> [SettingChoice] {
        guard case .string(let held)? = current(row),
            !row.choices.contains(where: {
                $0.value == .string(held)
            }), let mode = PermissionMode(rawValue: held), mode != .unknown
        else { return row.choices }
        return row.choices + [
            SettingChoice(
                .string(held), ComposerModes.label(mode), detail: ComposerModes.about(mode))
        ]
    }

    /// Whether a row's toggle is on.
    public func isOn(_ row: SettingRow) -> Bool {
        guard case .toggle(let on, _) = row.control else { return false }
        return current(row) == on
    }

    /// Why a row cannot be changed, when it cannot.
    public func unavailableReason(_ row: SettingRow) -> String? {
        guard case .unavailable(let name) = row.store else { return nil }
        return "\(name) is not in config.toml yet, so this cannot be changed here."
    }

    // MARK: - Changing a row

    /// Change a row's control to `value` and write it where the row says.
    public func change(_ row: SettingRow, to value: JSONValue) async {
        switch row.store {
        case .config(let key):
            await set(key, value)
            // The list marks nothing as the default, but a new default can bring a model
            // the list did not have.
            if key == "default_model" { modelList.refresh() }
            hooks.changed?(key)
        case .prefsTheme:
            if let name = value.stringValue { await chooseTheme(name) }
        case .prefsShowThinking:
            if let on = value.boolValue { await setShowThinking(on) }
        case .none, .unavailable:
            break
        }
    }

    /// Change a row of the catalog, by its id.
    public func change(_ id: String, to value: JSONValue) async {
        guard let row = SettingsCatalog.row(id) else { return }
        await change(row, to: value)
    }

    /// Turn a row's toggle on or off.
    public func toggle(_ row: SettingRow, _ isOn: Bool) async {
        guard case .toggle(let on, let off) = row.control else { return }
        await change(row, to: isOn ? on : off)
    }

    /// Set one key of config.toml. It shows at once and the host writes it in place, keeping
    /// the file's comments. Writes of one key go one at a time with the newest value last,
    /// so typing into a number field ends with the number typed.
    public func set(_ key: String, _ value: JSONValue) async {
        if confirmed[key] == nil {
            confirmed[key] = settings?.value(key) ?? .null
        }
        config = SettingsJSON.setting(config, key, value)
        writeError = nil
        if key == "local.port", value != .null { portDraftFixed = false }
        guard !writing.contains(key) else {
            waiting[key] = value
            return
        }
        writing.insert(key)
        defer { writing.remove(key) }
        var next: JSONValue? = value
        while let sent = next {
            do {
                // nil ("Default", "Automatic"): the key leaves config.toml, comments kept.
                if sent == .null {
                    try await client.unsetSetting(key)
                } else {
                    try await client.setSetting(key, sent)
                }
                confirmed[key] = sent
            } catch {
                waiting[key] = nil
                config = SettingsJSON.setting(config, key, confirmed[key] ?? .null)
                writeError = Self.message(error)
                return
            }
            next = waiting.removeValue(forKey: key)
        }
    }

    /// Choose a theme (Appearance › Theme): kept in ui.toml, which the terminal program
    /// shares, and in effect at once through `HostInfo.theme`.
    public func chooseTheme(_ name: String) async {
        let before = info.theme
        if let theme = themes[name] { info.theme = theme }
        writeError = nil
        do {
            try await client.setPrefs(theme: name)
            if themes[name] == nil {
                let theme = try await client.theme(named: name)
                themes[name] = theme
                info.theme = theme
            }
        } catch {
            info.theme = before
            writeError = Self.message(error)
        }
    }

    /// Appearance › Show reasoning: kept in ui.toml.
    public func setShowThinking(_ on: Bool) async {
        let before = info.showThinking
        info.showThinking = on
        writeError = nil
        do {
            try await client.setPrefs(showThinking: on)
        } catch {
            info.showThinking = before
            writeError = Self.message(error)
        }
    }

    /// Settings › General: the system refused LOW's notifications (6.7 rule 6).
    public var notificationsTurnedOff: Bool { hooks.notificationsTurnedOff?() ?? false }

    /// The line General shows then, and its button.
    public static let notificationsOffText =
        "Notifications are turned off for LOW in the system's settings"
    public static let openNotificationSettings = "Open System Settings"

    /// One of About's links (Documentation, Source, Report a problem), in the browser.
    public func openLink(_ url: URL) {
        env.urls.open(url)
    }

    /// The system's notification settings.
    public func openNotificationSettings() {
        guard
            let url = URL(
                string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension")
        else { return }
        env.urls.open(url)
    }

    /// Close the error banner.
    public func dismissError() {
        writeError = nil
    }

    // MARK: - Choices that cannot be written back

    /// Why a choice cannot be made, when it cannot. "Default" (effort) always can: it takes
    /// the key out of config.toml (`settings.unset`). The network's Allowlist cannot where
    /// the sandbox cannot hold commands to LOW's proxy (never with Seatbelt).
    public func reasonUnavailable(_ choice: SettingChoice, in row: SettingRow) -> String? {
        guard row.id == "sandbox.network", choice.value == "allowlist" else { return nil }
        return Self.allowlistReason(sandbox?.status)
    }

    /// Local models › Port is "Fixed": a port is set, or Fixed was chosen and a port is
    /// still to be typed.
    public var portIsFixed: Bool {
        portDraftFixed || int("local.port") != nil
    }

    /// Choose "Automatic" or "Fixed" for the port. Fixed shows the number field and writes
    /// nothing until a port is typed.
    /// "Automatic" with a port set takes `local.port` out of config.toml; `portWrite` is
    /// that write, for tests to wait on.
    public func choosePort(fixed: Bool) {
        portDraftFixed = fixed && int("local.port") == nil
        if !fixed, int("local.port") != nil {
            portWrite = Task { await set("local.port", .null) }
        }
    }

    @ObservationIgnored public private(set) var portWrite: Task<Void, Never>?

    /// Why "Automatic" cannot be chosen for the port: it always can (`settings.unset`).
    public var portAutomaticReason: String? { nil }

    // MARK: - Search and the palette

    /// Every row search looks at: the catalog's, the providers', the shortcuts' and the
    /// projects'.
    public var searchRows: [(id: String, section: SettingsSection, words: String)] {
        var rows = SettingsCatalog.every.filter { !$0.eguiOnly && !$0.windowsOnly }.map {
            (id: $0.id, section: $0.section, words: $0.words)
        }
        rows.append(
            (
                id: Self.allowEverythingRow, section: .permissions,
                words: "\(Self.allowEverything) \(Self.forgetConfirmations)"
            ))
        rows += (accounts + providers).map {
            (id: "provider.\($0.id)", section: .providers, words: $0.name)
        }
        rows += keybindings.shortcuts.map {
            (id: "shortcut.\($0.action)", section: .keybindings, words: $0.title)
        }
        rows += projects.map {
            (id: "project.\($0.id.rawValue)", section: .projects, words: $0.name)
        }
        return rows
    }

    func refreshSearch() {
        search = SettingsSearchResult(query: query, rows: searchRows)
        if search.isActive { revealed = nil }
    }

    /// Whether a section's navigation row is dimmed by the query.
    public func isDimmed(_ section: SettingsSection) -> Bool {
        search.isDimmed(section)
    }

    /// Whether a row takes the highlight: it matches the query, or the palette opened it.
    public func isHighlighted(_ row: String) -> Bool {
        search.isHighlighted(row) || revealed == row
    }

    /// Open a section.
    public func open(_ section: SettingsSection) {
        if section != self.section { revealed = nil }
        self.section = section
    }

    /// Open the section of a row with the row highlighted (the palette's Settings group).
    public func reveal(_ row: String) {
        guard let section = searchRows.first(where: { $0.id == row })?.section else { return }
        self.section = section
        revealed = row
    }

    // MARK: - Updates

    /// The line under General's "Check for updates" (decision O11: there is no schedule).
    public static let updatesHelp = "LOW asks its releases page only when you click."
    /// Why "Check now" and "Check for updates" are disabled while LOW has no releases
    /// address, as About's links say.
    public static let updatesReason = "LOW has no public address yet."
    /// "Check for updates" can ask the releases page: the host's `Hello.has_releases`
    /// (`false` from a host that leaves it out). Tests may set it.
    public var hasReleases: Bool {
        get { releasesSet ?? info.hello?.hasReleases ?? false }
        set { releasesSet = newValue }
    }
    private var releasesSet: Bool?
    /// A check runs.
    public private(set) var checkingUpdates = false
    /// What the attached files' store holds (`attach.usage`), for Settings › General.
    public private(set) var attachUsage: AttachUsage?

    /// Ask the store what it holds.
    public func loadAttachUsage() async {
        attachUsage = try? await client.attachUsage()
    }

    /// "Clean up…", once the user said so: remove the stored files no chat uses.
    public func sweepFiles() async {
        _ = try? await client.sweepFiles()
        await loadAttachUsage()
    }

    /// The storage row's words: "214 MB in 37 files · 12 are in no chat".
    public static func storageLine(_ u: AttachUsage) -> String {
        var line = "\(megabytes(u.bytes)) MB in \(u.files) " + (u.files == 1 ? "file" : "files")
        if u.unusedFiles > 0 {
            line += " · \(u.unusedFiles) " + (u.unusedFiles == 1 ? "is" : "are") + " in no chat"
        }
        return line
    }

    /// "Clean up…"'s question: "Remove 12 files that no chat uses (80 MB)?".
    public static func sweepQuestion(_ u: AttachUsage) -> String {
        "Remove \(u.unusedFiles) " + (u.unusedFiles == 1 ? "file" : "files")
            + " that no chat uses (\(megabytes(u.unusedBytes)) MB)?"
    }

    /// Bytes in whole MB (MiB, as the host counts).
    static func megabytes(_ bytes: Int) -> String {
        "\(Int((Double(bytes) / 1_048_576).rounded()))"
    }
    /// What the last check found.
    public private(set) var updates: SettingsUpdateCheck?

    /// Why the update buttons are disabled, when they are.
    public var updatesDisabledReason: String? {
        hasReleases ? nil : Self.updatesReason
    }

    /// About's "Check for updates" and General's "Check now": one request to the releases
    /// page per click, none while one runs and none without an address.
    public func checkUpdates() async {
        guard hasReleases, !checkingUpdates, !update.phase.isBusy else { return }
        checkingUpdates = true
        defer { checkingUpdates = false }
        do {
            updates = .found(try await client.checkUpdates())
        } catch {
            updates = .failed(Self.message(error))
        }
    }

    // MARK: - Diagnostics

    /// "Copy diagnostics" waits for the host's report (up to 90 s).
    public private(set) var copyingDiagnostics = false
    /// The host has no `app.diagnostics` (an older host answers `unknown_method`, or
    /// `unsupported`): the button is disabled with its reason.
    public private(set) var diagnosticsUnsupported = false
    /// The toast after "Copy diagnostics" (12.5): a title alone.
    public static let copiedDiagnostics = "Copied the diagnostics"

    /// Advanced › Diagnostics, "Copy diagnostics": the host's `low doctor` report
    /// (`app.diagnostics`) on the clipboard, then the toast. A host without the method
    /// leaves the button disabled; any other failure is a toast with the host's words.
    public func copyDiagnostics() async {
        guard !copyingDiagnostics, !diagnosticsUnsupported else { return }
        copyingDiagnostics = true
        defer { copyingDiagnostics = false }
        do {
            let text = try await client.diagnostics()
            env.clipboard.copy(text)
            hooks.toast?(Toast(id: 0, kind: .success, title: Self.copiedDiagnostics))
        } catch let error as LowError
            where error.kind == .unsupported || error.kind == .unknownMethod
        {
            diagnosticsUnsupported = true
        } catch {
            hooks.toast?(Toast(id: 0, kind: .error, title: Self.message(error)))
        }
    }

    // MARK: - Facts

    /// `NO_COLOR` is set: the mono theme is used.
    public var noColor: Bool { system.isSet("NO_COLOR") }

    /// `HF_TOKEN` is set in the environment.
    public var hfTokenSet: Bool { system.isSet("HF_TOKEN") }

    /// What "On this computer" (`agents.local_parallel`) shows: how many sub-agents work at
    /// once on a local model, from `[agents] enabled` and `local` as the controls show them
    /// and the host's `local_agents`, read when Settings loads: "Up to 3 at once with
    /// qwen3-8b".
    public var localAgentsLine: String {
        let on = (value("agents.enabled")?.boolValue ?? true) && bool("agents.local")
        return Self.localAgentsLine(on: on, now: settings?.localAgents)
    }

    /// "On this computer"'s words: off unless sub-agents run on local models, then from the
    /// local model loaded now and how many sub-agents its server runs beside the
    /// conversation.
    public static func localAgentsLine(on: Bool, now: LocalAgents?) -> String {
        guard on else { return agentsHereOff }
        guard let now else { return agentsHereUnknown }
        if now.agents <= 1 { return agentsHereOne }
        return agentsHereUpTo.replacingOccurrences(of: "{n}", with: String(now.agents))
            .replacingOccurrences(of: "{model}", with: now.model)
    }

    /// The words of "On this computer", low_view's `AGENTS_HERE_*`.
    public static let agentsHereOff = "Off for local models"
    public static let agentsHereUnknown = "Chosen when a local model is loaded"
    public static let agentsHereOne = "One at a time on this computer"
    public static let agentsHereUpTo = "Up to {n} at once with {model}"

    /// The `low` command is installed.
    public var lowCommandInstalled: Bool {
        system.fileExists(SettingsCatalog.lowCommandPath)
    }

    /// Whether low-memory mode is on: as set, or with 8 GB of memory or less.
    public var lowMemoryOn: Bool {
        switch string("app.low_memory") {
        case "on": true
        case "off": false
        default: info.lowMemory
        }
    }

    /// The state line of "Low-memory mode" (6.4: "On: this computer has 8 GB of memory.").
    public var lowMemoryState: String {
        let state = lowMemoryOn ? "On" : "Off"
        let automatic = (string("app.low_memory") ?? "auto") == "auto"
        guard automatic, let mb = info.hello?.totalRamMb, mb > 0 else { return "\(state)." }
        let gb = Int((Double(mb) / 1024).rounded())
        return "\(state): this computer has \(gb) GB of memory."
    }

    /// Advanced › Files: config.toml, the themes folder, sessions and logs, and the
    /// credentials file, which is named but never opened or shown. Empty before `hello`.
    public var files: [SettingsFile] {
        guard let paths = info.hello?.paths else { return [] }
        return [
            SettingsFile(
                label: "config.toml", path: settings?.file ?? "\(paths.config)/config.toml"),
            SettingsFile(label: "The themes folder", path: "\(paths.config)/themes"),
            SettingsFile(label: "Sessions", path: "\(paths.state)/sessions"),
            SettingsFile(label: "Logs", path: "\(paths.state)/logs"),
            SettingsFile(label: "credentials.toml", path: "", canOpen: false),
        ]
    }

    /// Local models › Models folder; nil before `hello`.
    public var modelsFolder: String? {
        info.hello.map { "\($0.paths.data)/models" }
    }

    /// Show a file or folder in the file manager. The credentials file is never opened.
    public func open(_ file: SettingsFile) {
        guard file.canOpen else { return }
        openFolder(file.path)
    }

    /// Show a path in the file manager.
    public func openFolder(_ path: String) {
        guard !path.isEmpty else { return }
        env.urls.open(URL(fileURLWithPath: path))
    }

    // MARK: - Appearance

    /// What the look is made of, for a window whose system appearance is dark or light:
    /// the chosen theme, or with "Follow the system" the light or dark one, or `mono` with
    /// `NO_COLOR`; the density, the text size and low-memory mode.
    public func appearance(systemIsDark: Bool) -> SettingsAppearance {
        let name: String
        if noColor {
            name = "mono"
        } else if bool("ui.follow_system") {
            name =
                (systemIsDark ? string("ui.theme_dark") : string("ui.theme_light"))
                ?? info.theme.name
        } else {
            name = info.theme.name
        }
        let theme = name == info.theme.name ? info.theme : themes[name]
        let percent = int("app.text_scale") ?? 100
        return SettingsAppearance(
            theme: theme, themeName: name, density: string("app.density") ?? "comfortable",
            textScale: Double(percent) / 100, lowMemory: lowMemoryOn)
    }

    // MARK: - Jobs

    /// Start a job for this window and follow its events.
    func start(_ spec: JobSpec, for purpose: JobPurpose) async throws {
        let job = try await client.startJob(spec)
        jobs[job.id] = purpose
        // Every event that came first, in order: a sign-in's page must be seen even when
        // the job ended before its start returned.
        for event in early.removeValue(forKey: job.id) ?? [job] { follow(event) }
    }

    private func follow(_ job: Job) {
        switch jobs[job.id] {
        case .keyTest(let provider): followKeyTest(job, provider)
        case .serverList(let provider): followServerList(job, provider)
        case .signIn(let provider): followSignIn(job, provider)
        case .signOut(let provider): followSignOut(job, provider)
        case nil: break
        }
    }

    /// Keep an event of a key check, a model list or a sign-in that may be this window's,
    /// until its `jobs.start` returns; only the last few jobs, and a few events of each.
    private func keepEarly(_ job: Job) {
        switch job.spec {
        case .validateKey, .listModels, .signIn, .signOut:
            early[job.id, default: []].append(job)
            if let kept = early[job.id], kept.count > 8 { early[job.id] = Array(kept.suffix(8)) }
            if early.count > 16, let oldest = early.keys.min() { early[oldest] = nil }
        default:
            break
        }
    }

    // MARK: - Helpers

    /// A failure as people read it: the host's message, or what went wrong on the way.
    static func message(_ error: any Error) -> String {
        if let error = error as? LowError { return error.description }
        return error.localizedDescription
    }
}

/// What a check for updates found.
public enum SettingsUpdateCheck: Hashable, Sendable {
    case found(UpdateInfo)
    /// The host's words for why it could not check.
    case failed(String)
}
