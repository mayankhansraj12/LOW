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

    public init(file: String, exists: Bool, config: JSONValue, error: String? = nil) {
        self.file = file
        self.exists = exists
        self.config = config
        self.error = error
    }

    /// The value at a dotted path such as `ui.theme`.
    public func value(_ path: String) -> JSONValue? {
        path.split(separator: ".").reduce(Optional(config)) { node, key in node?[String(key)] }
    }
}

/// `settings.set`: one key of config.toml, set in place.
public struct SettingSet: Codable, Hashable, Sendable {
    /// Dotted path, e.g. `default_model`, `ui.theme`, `permissions.default_mode`.
    public var key: String
    /// A string, number, boolean, or an array of them.
    public var value: JSONValue
    /// With `local.models.ctx` or `local.models.kv`: the `[[local.models]]` entry's id.
    public var model: String?

    public init(key: String, value: JSONValue, model: String? = nil) {
        self.key = key
        self.value = value
        self.model = model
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

    public var id: String { provider }

    public init(
        provider: String, source: KeySource, env: String? = nil, account: Account? = nil
    ) {
        self.provider = provider
        self.source = source
        self.env = env
        self.account = account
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
