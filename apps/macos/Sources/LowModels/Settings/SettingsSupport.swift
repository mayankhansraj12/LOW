import Foundation
import LowProtocol

/// What Settings asks of the rest of the app. The app sets these; a control whose hook is
/// missing is disabled and says why.
public struct SettingsHooks {
    /// Advanced › Setup, "Run setup again": open onboarding in the main window.
    public var runSetup: (@MainActor () -> Void)?
    /// Local models, "Open the model manager".
    public var openModelManager: (@MainActor () -> Void)?
    /// Advanced › Engine, "Restart the engine".
    public var restartEngine: (@MainActor () -> Void)?
    /// General › The `low` command, "Install…".
    public var installCommand: (@MainActor () -> Void)?
    /// A row of config.toml changed from Settings, by its key (`app.notify.sound`), once
    /// the host has it; `SettingsModel.config` holds the value.
    public var changed: (@MainActor (String) -> Void)?
    /// Whether the system refused LOW's notifications (6.7 rule 6).
    public var notificationsTurnedOff: (@MainActor () -> Bool)?
    /// A toast in the main window: "Copied the diagnostics", or why the report could not
    /// be had.
    public var toast: (@MainActor (Toast) -> Void)?
    /// Providers, "Usage this month": the Usage page on 30 days, for this provider.
    public var openUsage: (@MainActor (String) -> Void)?

    public init(
        runSetup: (@MainActor () -> Void)? = nil,
        openModelManager: (@MainActor () -> Void)? = nil,
        restartEngine: (@MainActor () -> Void)? = nil,
        installCommand: (@MainActor () -> Void)? = nil
    ) {
        self.runSetup = runSetup
        self.openModelManager = openModelManager
        self.restartEngine = restartEngine
        self.installCommand = installCommand
    }
}

/// What Settings reads from this computer besides the host: whether an environment variable
/// is set (never its value) and whether a file exists. Tests replace it.
public struct SettingsSystem: Sendable {
    public var isSet: @Sendable (String) -> Bool
    public var fileExists: @Sendable (String) -> Bool
    /// A variable's value, when it is set.
    public var value: @Sendable (String) -> String?

    public init(
        isSet: @escaping @Sendable (String) -> Bool,
        fileExists: @escaping @Sendable (String) -> Bool,
        value: @escaping @Sendable (String) -> String? = { _ in nil }
    ) {
        self.isSet = isSet
        self.fileExists = fileExists
        self.value = value
    }

    /// This process's environment (the host inherits it) and file system.
    public static let live = SettingsSystem(
        isSet: { name in
            !(ProcessInfo.processInfo.environment[name] ?? "").isEmpty
        },
        fileExists: { FileManager.default.fileExists(atPath: $0) },
        value: { ProcessInfo.processInfo.environment[$0] })
}

/// A provider's key check (`jobs.start` with `validate_key`), as its row shows it.
public enum SettingsKeyTest: Hashable, Sendable {
    case testing
    /// `message` is the host's words for the result ("the key works").
    case done(check: KeyCheck, message: String?, at: Date)
    case failed(message: String?)
}

/// A sign-in or sign-out of an account row (`sign_in` and `sign_out` jobs).
public enum SettingsSignIn: Hashable, Sendable {
    /// Waiting for the browser: the job once `jobs.start` answered, and the page the
    /// browser was sent to once the host gave it.
    case waiting(JobID?, page: URL?)
    case signingOut
    /// Why it failed, in the host's words.
    case failed(String)
    /// Signed out, but the provider did not confirm it.
    case unconfirmed
}

/// The open row of "Add another ChatGPT account": the name of its `[providers]` entry.
public struct SettingsAccountDraft: Hashable, Sendable {
    public var name: String
    /// Why the name cannot be used, or the host's message when saving failed.
    public var error: String?
    public var isSaving: Bool

    public init(name: String = "", error: String? = nil, isSaving: Bool = false) {
        self.name = name
        self.error = error
        self.isSaving = isSaving
    }
}

/// A local or custom server, asked for its models (`jobs.start` with `list_models`).
public enum SettingsServerProbe: Hashable, Sendable {
    case probing
    case reachable(models: [String], address: String?)
    case unreachable(message: String?)
}

/// A row of the Providers card.
public struct SettingsProvider: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable {
        /// A provider that takes an API key, and where its key comes from.
        case keyed(KeySource, variable: String?)
        /// Ollama, found running on this computer.
        case localServer(address: String, models: Int)
        /// A server in `[providers]`, at its address.
        case customServer(address: String, reachable: Bool?)
        /// A provider that signs in (ChatGPT): who is signed in, and where the host keeps
        /// its tokens (`missing` when there are none). Never a token.
        case account(Account, stored: KeySource)
    }

    /// The provider's id in config.toml.
    public var id: String
    public var name: String
    public var kind: Kind

    public init(id: String, name: String, kind: Kind) {
        self.id = id
        self.name = name
        self.kind = kind
    }

    /// How the specification names the built-in providers.
    public static func displayName(_ id: String) -> String {
        switch id {
        case "anthropic": "Anthropic"
        case "openai": "OpenAI"
        case "openrouter": "OpenRouter"
        case "venice": "Venice"
        case "ollama": "Ollama"
        case "chatgpt": "ChatGPT"
        default: id
        }
    }
}

/// The open row of "Add an OpenAI-compatible server", or of a server being edited.
public struct SettingsServerDraft: Hashable, Sendable {
    /// The provider's id in config.toml; fixed when editing.
    public var name: String
    public var address: String
    /// An optional key; never logged, cleared once saved.
    public var key: String
    /// Adding a new server, rather than editing one.
    public var isNew: Bool
    /// The host's message when saving failed.
    public var error: String?
    public var isSaving: Bool

    public init(
        name: String = "", address: String = "", key: String = "", isNew: Bool = true,
        error: String? = nil, isSaving: Bool = false
    ) {
        self.name = name
        self.address = address
        self.key = key
        self.isNew = isNew
        self.error = error
        self.isSaving = isSaving
    }
}

extension SettingsServerDraft: CustomStringConvertible, CustomDebugStringConvertible,
    CustomReflectable
{
    /// The draft as logs and test failures print it: whether a key was typed, never the key.
    public var description: String {
        "SettingsServerDraft(name: \(name), address: \(address), "
            + "key: \(key.isEmpty ? "none" : "typed"), isNew: \(isNew))"
    }

    public var debugDescription: String { description }

    public var customMirror: Mirror {
        Mirror(
            self,
            children: [
                "name": name, "address": address, "isNew": isNew, "error": error as Any,
                "isSaving": isSaving,
            ])
    }
}

/// A choice of the "Default model" picker, under its group of the model picker (5.17).
public struct SettingsModelChoice: Hashable, Sendable, Identifiable {
    public enum Group: String, CaseIterable, Hashable, Sendable {
        case local = "On this computer"
        case cloud = "Cloud"
        case servers = "Servers"
    }

    /// `provider/model`.
    public var model: String
    public var group: Group

    public var id: String { model }

    public init(_ model: String, _ group: Group) {
        self.model = model
        self.group = group
    }
}

/// A file or folder of Advanced › Files.
public struct SettingsFile: Hashable, Sendable, Identifiable {
    public var label: String
    public var path: String
    /// The credentials file is named but never opened or shown.
    public var canOpen: Bool

    public var id: String { label }

    public init(label: String, path: String, canOpen: Bool = true) {
        self.label = label
        self.path = path
        self.canOpen = canOpen
    }
}

/// What the look of the app is made of, as Settings holds it (ui-spec 12.3): the theme in
/// effect and the switches that change sizes and motion. LowUI makes a `Look` of it.
public struct SettingsAppearance: Hashable, Sendable {
    /// The theme in effect, when the host has sent it.
    public var theme: Theme?
    /// Its name: `mono` while `NO_COLOR` is set.
    public var themeName: String
    /// `comfortable` or `compact`.
    public var density: String
    /// The text size as a factor, 0.85 to 1.5.
    public var textScale: Double
    public var lowMemory: Bool

    public init(
        theme: Theme?, themeName: String, density: String, textScale: Double, lowMemory: Bool
    ) {
        self.theme = theme
        self.themeName = themeName
        self.density = density
        self.textScale = textScale
        self.lowMemory = lowMemory
    }
}

/// Reading and changing the configuration as the host sends it: JSON with config.toml's
/// keys, addressed by dotted paths.
enum SettingsJSON {
    static func value(_ root: JSONValue, _ path: String) -> JSONValue? {
        path.split(separator: ".").reduce(Optional(root)) { node, key in node?[String(key)] }
    }

    /// `root` with the value at `path` replaced, the tables on the way made if missing.
    static func setting(_ root: JSONValue, _ path: String, _ value: JSONValue) -> JSONValue {
        set(root, path.split(separator: ".").map(String.init)[...], value)
    }

    private static func set(_ node: JSONValue, _ path: ArraySlice<String>, _ value: JSONValue)
        -> JSONValue
    {
        guard let key = path.first else { return value }
        var object = node.objectValue ?? [:]
        object[key] = set(object[key] ?? .object([:]), path.dropFirst(), value)
        return .object(object)
    }

    static func number(_ value: JSONValue?) -> Double? {
        if case .number(let n) = value { return n }
        return nil
    }

    static func strings(_ value: JSONValue?) -> [String] {
        guard case .array(let items) = value else { return [] }
        return items.compactMap(\.stringValue)
    }
}
