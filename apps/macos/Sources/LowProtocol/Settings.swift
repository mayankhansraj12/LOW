import Foundation

/// `settings.get`.
public struct Settings: Codable, Hashable, Sendable {
    /// The config.toml path.
    public var file: String
    public var exists: Bool
    /// The whole configuration as JSON with the defaults filled in (config.toml's keys).
    public var config: JSONValue
    /// The file does not parse; `config` then holds the defaults.
    public var error: String?
    /// The local model the host loaded last and how many sub-agents its server runs beside
    /// the conversation: Settings' "On this computer". Left out before the host has loaded
    /// a local model, and by an older host.
    public var localAgents: LocalAgents?

    public init(
        file: String, exists: Bool, config: JSONValue, error: String? = nil,
        localAgents: LocalAgents? = nil
    ) {
        self.file = file
        self.exists = exists
        self.config = config
        self.error = error
        self.localAgents = localAgents
    }

    enum CodingKeys: String, CodingKey {
        case file, exists, config, error
        case localAgents = "local_agents"
    }

    /// The value at a dotted path such as `ui.theme`.
    public func value(_ path: String) -> JSONValue? {
        path.split(separator: ".").reduce(Optional(config)) { node, key in node?[String(key)] }
    }
}

/// `Settings.localAgents`.
public struct LocalAgents: Codable, Hashable, Sendable {
    /// The local model id, e.g. `qwen3-8b`.
    public var model: String
    /// Sub-agents its server runs at once beside the conversation (its slots less one).
    public var agents: UInt32

    public init(model: String, agents: UInt32) {
        self.model = model
        self.agents = agents
    }
}

/// `settings.set`: one key of config.toml, set in place.
public struct SettingSet: Codable, Hashable, Sendable {
    /// Dotted path, e.g. `default_model`, `ui.theme`, `permissions.default_mode`.
    public var key: String
    /// A string, number, boolean, or an array of them.
    public var value: JSONValue
    /// With `local.models.ctx` or `local.models.kv`: the `[[local.models]]` entry's id.
    /// With `providers.<id>.models.context_window`: the server's model id.
    public var model: String?
    /// With `mcp.servers.<name>.enabled`: the project whose servers the page lists. A
    /// server of that project is turned on or off in its `.low/settings.local.toml`.
    public var project: ProjectID?

    public init(key: String, value: JSONValue, model: String? = nil, project: ProjectID? = nil) {
        self.key = key
        self.value = value
        self.model = model
        self.project = project
    }
}

/// The settings of one `[[local.models]]` entry that `settings.set` takes with `model`.
public enum LocalModelSetting: String, Sendable, CaseIterable {
    /// The context, in tokens, or `"auto"`.
    case ctx
    /// The KV cache type: `f16`, `q8_0`, `q4_0`, ...
    case kv
}

/// `config.reload`'s answer: why config.toml still does not read, or `nil` when it does.
public struct ConfigReloaded: Codable, Hashable, Sendable {
    public var configProblem: ConfigProblem?

    public init(configProblem: ConfigProblem? = nil) {
        self.configProblem = configProblem
    }

    enum CodingKeys: String, CodingKey {
        case configProblem = "config_problem"
    }
}

/// `prefs.set`: preferences shared with the terminal interface. Left out: unchanged.
/// `settings.unset`: a key of config.toml, or a whole table, to take out.
public struct KeyParams: Codable, Hashable, Sendable {
    /// Dotted path, e.g. `default_effort`, `local.port`, `providers.work-proxy`.
    public var key: String
    /// With `local.models.ctx` or `local.models.kv`: the `[[local.models]]` entry's id.
    public var model: String?

    public init(key: String, model: String? = nil) {
        self.key = key
        self.model = model
    }
}

/// `keymap.set`: an action's chords in `[keys]`, `[]` for none, `nil` for its default.
public struct KeymapSetParams: Codable, Hashable, Sendable {
    /// An action of the keyboard map, e.g. `app.palette`.
    public var action: String
    public var chords: [String]?

    public init(action: String, chords: [String]?) {
        self.action = action
        self.chords = chords
    }
}

public struct PrefsParams: Codable, Hashable, Sendable {
    public var theme: String?
    public var showThinking: Bool?

    public init(theme: String? = nil, showThinking: Bool? = nil) {
        self.theme = theme
        self.showThinking = showThinking
    }

    enum CodingKeys: String, CodingKey {
        case theme
        case showThinking = "show_thinking"
    }
}

public struct ThemeList: Codable, Hashable, Sendable {
    /// Built-in themes first, then custom ones.
    public var names: [String]
    public init(names: [String]) { self.names = names }
}

public struct NameParams: Codable, Hashable, Sendable {
    public var name: String
    public init(name: String) { self.name = name }
}

public enum KeySource: String, WireEnum {
    case env
    case keychain
    /// `credentials.toml`.
    case file
    case missing
    case unknown
}

public struct KeyStatus: Codable, Hashable, Sendable, Identifiable {
    public var provider: String
    public var source: KeySource
    /// `env`: the variable that holds it.
    public var env: String?
    /// A provider that signs in: who is signed in. `source` then says where the tokens are.
    public var account: Account?
    /// The last key check the user ran ("tested today, 420 ms"); `nil` when none.
    public var checked: KeyChecked?
    /// A ChatGPT plan account: the models whose plan refused web search, sorted; `nil`
    /// when none did.
    public var searchRefused: [String]?

    public var id: String { provider }

    public init(
        provider: String, source: KeySource, env: String? = nil, account: Account? = nil,
        checked: KeyChecked? = nil, searchRefused: [String]? = nil
    ) {
        self.provider = provider
        self.source = source
        self.env = env
        self.account = account
        self.checked = checked
        self.searchRefused = searchRefused
    }

    enum CodingKeys: String, CodingKey {
        case provider
        case source
        case env
        case account
        case checked
        case searchRefused = "search_refused"
    }
}

/// When a provider's key was last checked, and how it went.
public struct KeyChecked: Codable, Hashable, Sendable {
    /// Unix milliseconds.
    public var atMs: Int
    public var ok: Bool
    public var latencyMs: Int?

    public init(atMs: Int, ok: Bool, latencyMs: Int? = nil) {
        self.atMs = atMs
        self.ok = ok
        self.latencyMs = latencyMs
    }

    enum CodingKeys: String, CodingKey {
        case atMs = "at_ms"
        case ok
        case latencyMs = "latency_ms"
    }
}

public struct KeyList: Codable, Hashable, Sendable {
    public var keys: [KeyStatus]
    public init(keys: [KeyStatus]) { self.keys = keys }
}

/// `keys.set`. The key is never logged or echoed.
public struct KeySet: Codable, Hashable, Sendable {
    public var provider: String
    public var key: String

    public init(provider: String, key: String) {
        self.provider = provider
        self.key = key
    }
}

public struct ProviderRef: Codable, Hashable, Sendable {
    public var provider: String
    public init(provider: String) { self.provider = provider }
}

public struct RuleParams: Codable, Hashable, Sendable {
    public var rule: String
    public init(rule: String) { self.rule = rule }
}

public struct RuleCheck: Codable, Hashable, Sendable {
    public var ok: Bool
    public var error: String?

    public init(ok: Bool, error: String? = nil) {
        self.ok = ok
        self.error = error
    }
}

// MARK: MCP servers (`mcp.*`)

/// Where an MCP server is configured.
public enum McpScope: String, WireEnum {
    /// config.toml.
    case user
    /// The project's `.low/settings*.toml`.
    case project
    case unknown
}

public enum McpTransport: String, WireEnum {
    case stdio
    case http
    case unknown
}

/// What an MCP server is doing, as the host knows it.
public enum McpState: String, WireEnum {
    case neverListed = "never_listed"
    case listed
    case starting
    case running
    case failed
    case needsKey = "needs_key"
    case needsOauth = "needs_oauth"
    case disabled
    /// A project server named like one of the user's, which is used instead.
    case shadowed
    /// The folder is not trusted, or its commands changed since it was.
    case needsTrust = "needs_trust"
    case unknown
}

/// Where an MCP server's key comes from.
public enum McpKeySource: String, WireEnum {
    case none
    case env
    case keychain
    case file
    case missing
    case unknown
}

/// The tool profiles: `full` for cloud models, `lean` for local ones.
public enum McpProfile: String, WireEnum {
    case full
    case lean
    case unknown
}

/// A number for each profile.
public struct McpCounts: Codable, Hashable, Sendable {
    public var full: Int
    public var lean: Int

    public init(full: Int = 0, lean: Int = 0) {
        self.full = full
        self.lean = lean
    }
}

/// What an MCP server says it is.
public struct McpPeer: Codable, Hashable, Sendable {
    public var name: String
    public var version: String?

    public init(name: String, version: String? = nil) {
        self.name = name
        self.version = version
    }
}

/// One tool of an MCP server.
public struct McpTool: Codable, Hashable, Sendable {
    /// The server's own name for it.
    public var name: String
    /// The name the model sees: `mcp__<server>__<tool>`.
    public var exposed: String
    public var title: String?
    public var description: String?
    /// The profiles it is offered to; empty when a cap left it out.
    public var offered: [McpProfile]
    /// Why it can never be offered.
    public var rejected: String?
    /// What the server says of it ("says read-only"); never used to decide anything.
    public var hints: [String]

    public init(
        name: String, exposed: String, title: String? = nil, description: String? = nil,
        offered: [McpProfile] = [], rejected: String? = nil, hints: [String] = []
    ) {
        self.name = name
        self.exposed = exposed
        self.title = title
        self.description = description
        self.offered = offered
        self.rejected = rejected
        self.hints = hints
    }
}

/// An MCP server, as Settings › MCP servers lists it.
public struct McpServer: Codable, Hashable, Sendable {
    public var name: String
    public var scope: McpScope
    public var transport: McpTransport
    /// The command line, or the URL.
    public var target: String
    public var enabled: Bool
    public var state: McpState
    public var `protocol`: String?
    public var server: McpPeer?
    public var key: McpKeySource
    /// When its tools were listed, local time.
    public var listed: String?
    public var toolsTotal: Int
    public var offered: McpCounts
    public var specTokens: McpCounts
    public var tools: [McpTool]
    public var error: String?
    /// Its last stderr lines, oldest first.
    public var log: [String]?

    public init(
        name: String, scope: McpScope = .user, transport: McpTransport = .stdio,
        target: String, enabled: Bool = true, state: McpState = .neverListed,
        protocol: String? = nil, server: McpPeer? = nil, key: McpKeySource = .none,
        listed: String? = nil, toolsTotal: Int = 0, offered: McpCounts = McpCounts(),
        specTokens: McpCounts = McpCounts(), tools: [McpTool] = [], error: String? = nil,
        log: [String]? = nil
    ) {
        self.name = name
        self.scope = scope
        self.transport = transport
        self.target = target
        self.enabled = enabled
        self.state = state
        self.protocol = `protocol`
        self.server = server
        self.key = key
        self.listed = listed
        self.toolsTotal = toolsTotal
        self.offered = offered
        self.specTokens = specTokens
        self.tools = tools
        self.error = error
        self.log = log
    }

    enum CodingKeys: String, CodingKey {
        case name
        case scope
        case transport
        case target
        case enabled
        case state
        case `protocol`
        case server
        case key
        case listed
        case toolsTotal = "tools_total"
        case offered
        case specTokens = "spec_tokens"
        case tools
        case error
        case log
    }
}

/// `mcp.list`: with `project`, its servers too.
public struct McpListParams: Codable, Hashable, Sendable {
    public var project: ProjectID?
    public init(project: ProjectID? = nil) { self.project = project }
}

public struct McpServerList: Codable, Hashable, Sendable {
    public var servers: [McpServer]
    public init(servers: [McpServer]) { self.servers = servers }
}

/// One MCP server, by its name, and the project when it is one of the project's.
public struct McpServerRef: Codable, Hashable, Sendable {
    public var name: String
    public var project: ProjectID?

    public init(name: String, project: ProjectID? = nil) {
        self.name = name
        self.project = project
    }
}

/// `mcp.set_key`. The key is never logged or echoed.
public struct McpKeySet: Codable, Hashable, Sendable {
    public var name: String
    public var project: ProjectID?
    public var key: String

    public init(name: String, project: ProjectID? = nil, key: String) {
        self.name = name
        self.project = project
        self.key = key
    }
}

// MARK: The OS sandbox (`sandbox.*`)

public enum SandboxKind: String, WireEnum {
    case seatbelt
    case bwrap
    case landlock
    /// Windows: a write-restricted token, per-folder SIDs and a Job object.
    case restricted
    case none
    case unknown
}

/// What sandboxed commands may do on the network (`[sandbox] network`): `off`, `on`, or
/// `allowlist` (through LOW's proxy, to the domains allowed).
public enum NetMode: String, WireEnum {
    case off
    case on
    case allowlist
    case unknown
}

public enum SandboxState: String, WireEnum {
    /// `[sandbox] enabled = false`: commands run as before.
    case off
    case checking
    /// Commands run wrapped.
    case verified
    /// Commands are refused.
    case failed
    /// No mechanism here: commands run unsandboxed.
    case unavailable
    case unknown
}

/// One probe of the sandbox check.
public struct SandboxProbe: Codable, Hashable, Sendable {
    public var name: String
    public var ok: Bool
    public var detail: String?

    public init(name: String, ok: Bool, detail: String? = nil) {
        self.name = name
        self.ok = ok
        self.detail = detail
    }
}

/// What the "Allow everything in <project>?" dialog says (`permissions.allow_all_info`,
/// ui-spec 6.15). Every field is always on the wire.
public struct AllowAllInfo: Codable, Hashable, Sendable {
    /// The user confirmed Allow everything in this project before: no dialog.
    public var acked: Bool
    /// Commands run inside the OS sandbox (on and verified): the shield line. `false`:
    /// the warning strip, "Sandbox off: commands can change anything you can".
    public var sandbox: Bool
    /// The sandbox lets commands use the network.
    public var network: Bool
    /// The user's `ask` rules in force in the project, which still ask.
    public var askRules: [String]
    /// The user's `deny` rules in force in the project, which still block.
    public var denyRules: [String]

    public init(
        acked: Bool = false, sandbox: Bool = false, network: Bool = false,
        askRules: [String] = [], denyRules: [String] = []
    ) {
        self.acked = acked
        self.sandbox = sandbox
        self.network = network
        self.askRules = askRules
        self.denyRules = denyRules
    }

    enum CodingKeys: String, CodingKey {
        case acked
        case sandbox
        case network
        case askRules = "ask_rules"
        case denyRules = "deny_rules"
    }
}

/// How many projects have their Allow everything confirmation (`permissions.acks`):
/// what Settings › Permissions › "Forget confirmations" says, disabled at 0.
public struct AcksCount: Codable, Hashable, Sendable {
    public var count: Int

    public init(count: Int) {
        self.count = count
    }
}

/// The OS sandbox's status (`Hello.sandbox`, `sandbox.status`, `app.event` `sandbox`).
public struct SandboxStatus: Codable, Hashable, Sendable {
    public var kind: SandboxKind
    public var state: SandboxState
    public var enabled: Bool
    /// True only when sandboxed commands reach the network directly (`net` `on`), for
    /// older clients.
    public var network: Bool
    /// `[sandbox] network` as a mode; `nil` from a host that does not say (read `network`).
    public var net: NetMode?
    /// Auto mode is offered on the sandbox's strength.
    public var auto: Bool
    public var reason: String?
    public var remedy: String?
    public var detail: String?
    /// When it was last checked, local time.
    public var checked: String?
    public var probes: [SandboxProbe]
    /// How the attached-file readers are held (`appcontainer + job`, `landlock ABI 5 +
    /// seccomp`), for "Attached-file readers"; `nil` when not known.
    public var readers: String?

    public init(
        kind: SandboxKind = .none, state: SandboxState = .off, enabled: Bool = false,
        network: Bool = false, net: NetMode? = nil, auto: Bool = false,
        reason: String? = nil, remedy: String? = nil, detail: String? = nil,
        checked: String? = nil, probes: [SandboxProbe] = [], readers: String? = nil
    ) {
        self.kind = kind
        self.state = state
        self.enabled = enabled
        self.network = network
        self.net = net
        self.auto = auto
        self.reason = reason
        self.remedy = remedy
        self.detail = detail
        self.checked = checked
        self.probes = probes
        self.readers = readers
    }

    /// The network mode, from `net`, else from `network` (an older host).
    public var netMode: NetMode {
        net ?? (network ? .on : .off)
    }
}

/// How one session runs its commands (`Status.sandbox`): the sandbox it was opened with,
/// never the one Settings has now. For the chip beside the mode, the Allow everything
/// dialog and the command rows.
public struct SessionSandbox: Codable, Hashable, Sendable {
    /// `verified`: commands run inside the sandbox. `checking`: they will once the check
    /// passes. `failed`: they are refused. `off` and `unavailable`: they run unsandboxed.
    public var state: SandboxState
    public var kind: SandboxKind
    /// What sandboxed commands may do on the network; `off` when they are not sandboxed.
    public var net: NetMode
    /// Why commands do not run inside it, in a sentence.
    public var reason: String?
    /// A command that leaves the sandbox asks, Allow everything included.
    public var alwaysAskToLeave: Bool

    public init(
        state: SandboxState = .off, kind: SandboxKind = .none, net: NetMode = .off,
        reason: String? = nil, alwaysAskToLeave: Bool = false
    ) {
        self.state = state
        self.kind = kind
        self.net = net
        self.reason = reason
        self.alwaysAskToLeave = alwaysAskToLeave
    }

    /// Commands start inside the sandbox (or will, once its check passes).
    public var on: Bool {
        state == .verified || state == .checking
    }

    enum CodingKeys: String, CodingKey {
        case state
        case kind
        case net
        case reason
        case alwaysAskToLeave = "always_ask_to_leave"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        state = try c.decode(SandboxState.self, forKey: .state)
        kind = try c.decodeIfPresent(SandboxKind.self, forKey: .kind) ?? .none
        net = try c.decodeIfPresent(NetMode.self, forKey: .net) ?? .off
        reason = try c.decodeIfPresent(String.self, forKey: .reason)
        alwaysAskToLeave = try c.decodeIfPresent(Bool.self, forKey: .alwaysAskToLeave) ?? false
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(state, forKey: .state)
        try c.encode(kind, forKey: .kind)
        try c.encode(net, forKey: .net)
        try c.encodeIfPresent(reason, forKey: .reason)
        if alwaysAskToLeave { try c.encode(true, forKey: .alwaysAskToLeave) }
    }
}

// MARK: Updates (`app.check_updates`)

/// What a check for updates found; `latest` and `url` are `nil` while LOW has no releases
/// address.
public struct UpdateInfo: Codable, Hashable, Sendable {
    public var current: String
    public var latest: String?
    /// The release page of `latest`.
    public var url: String?
    /// Whether LOW can update this installation itself. Left out when nothing newer was
    /// found, and by older hosts.
    public var install: InstallUpdate?

    public init(
        current: String, latest: String? = nil, url: String? = nil,
        install: InstallUpdate? = nil
    ) {
        self.current = current
        self.latest = latest
        self.url = url
        self.install = install
    }
}

/// How this LOW was installed, as far as updating it goes.
public enum InstallKind: String, WireEnum {
    /// LOW.app on macOS.
    case macApp = "mac_app"
    /// `low` unpacked from a release's archive.
    case archive
    /// The Windows installer's folder.
    case windowsInstaller = "windows_installer"
    case appImage = "app_image"
    case deb
    /// Another system package manager's files.
    case system
    case homebrew
    /// `cargo install`.
    case cargo
    /// Built from a checkout of the source.
    case source
    case unknown
}

/// Whether LOW updates this installation itself (`own`), and if not, what to do instead
/// (`other`: `why` in a sentence, and the command to run when there is one).
public enum InstallUpdate: Codable, Hashable, Sendable {
    /// LOW downloads the update and puts it in place itself. `asksPassword`: the system asks
    /// for an administrator's password on the way.
    case own(kind: InstallKind, asksPassword: Bool = false)
    case other(kind: InstallKind, why: String, command: String? = nil)
    /// A way a newer host sends: shown as an update LOW cannot install here.
    case unknown(how: String)

    enum Keys: String, CodingKey {
        case how
        case kind
        case asksPassword = "asks_password"
        case why
        case command
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let how = try c.decode(String.self, forKey: .how)
        let kind = try c.decodeIfPresent(InstallKind.self, forKey: .kind) ?? .unknown
        switch how {
        case "own":
            self = .own(
                kind: kind,
                asksPassword: try c.decodeIfPresent(Bool.self, forKey: .asksPassword) ?? false)
        case "other":
            self = .other(
                kind: kind, why: try c.decodeIfPresent(String.self, forKey: .why) ?? "",
                command: try c.decodeIfPresent(String.self, forKey: .command))
        default:
            self = .unknown(how: how)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .own(let kind, let asksPassword):
            try c.encode("own", forKey: .how)
            try c.encode(kind, forKey: .kind)
            // Left out when false, as the host writes it.
            if asksPassword { try c.encode(true, forKey: .asksPassword) }
        case .other(let kind, let why, let command):
            try c.encode("other", forKey: .how)
            try c.encode(kind, forKey: .kind)
            try c.encode(why, forKey: .why)
            try c.encodeIfPresent(command, forKey: .command)
        case .unknown(let how):
            try c.encode(how, forKey: .how)
        }
    }
}

/// How the last update went (`Hello.update`), told once to the first window after LOW
/// restarts: "Updated to LOW X." or why it was not put in place.
public struct UpdateOutcome: Codable, Hashable, Sendable {
    /// The version that ran before.
    public var from: String
    /// The version that runs now (`from` again when it failed and was put back).
    public var to: String
    /// Why the update was not put in place, when it was not.
    public var error: String?

    public init(from: String, to: String, error: String? = nil) {
        self.from = from
        self.to = to
        self.error = error
    }
}

// MARK: Diagnostics (`app.diagnostics`)

/// What `low doctor` prints, for "Copy diagnostics". Keys are never in it.
public struct Diagnostics: Codable, Hashable, Sendable {
    public var text: String

    public init(text: String) {
        self.text = text
    }
}
