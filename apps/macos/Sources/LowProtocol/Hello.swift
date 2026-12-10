import Foundation

/// The protocol version this client speaks.
public let protocolVersion = 1

public struct ClientInfo: Codable, Hashable, Sendable {
    public var name: String
    public var version: String

    public init(name: String, version: String) {
        self.name = name
        self.version = version
    }
}

public struct HelloParams: Codable, Hashable, Sendable {
    public var `protocol`: Int
    public var client: ClientInfo

    public init(protocol: Int = protocolVersion, client: ClientInfo) {
        self.protocol = `protocol`
        self.client = client
    }
}

/// What the app needs before it draws anything.
public struct Hello: Codable, Hashable, Sendable {
    public var `protocol`: Int
    /// The host's LOW version.
    public var version: String
    /// config.toml exists; when false the app starts onboarding.
    public var hasConfig: Bool
    public var defaultModel: String?
    /// `auto` permission mode may be chosen.
    public var autoAllowed: Bool
    /// 8 GB or less: a 100-cell window, no highlighting, no animations.
    public var lowMemory: Bool
    public var totalRamMb: Int
    public var paths: HostPaths
    /// The theme in effect.
    public var theme: Theme
    public var showThinking: Bool
    /// Slash commands for help and `/` completion.
    public var commands: [CommandInfo]
    public var keymap: [KeyBinding]
    /// config.toml does not read, so the host runs on defaults: the error app banner.
    public var configProblem: ConfigProblem?
    /// The OS sandbox's status as last checked; `nil` from an older host.
    public var sandbox: SandboxStatus?
    /// LOW has a releases address, so "Check for updates" can run; `false` when the host
    /// leaves it out.
    public var hasReleases: Bool
    /// How the update put in place before this host started went: sent once, to the
    /// first client, for the "Updated to LOW X." toast. `nil` otherwise and from older
    /// hosts.
    public var update: UpdateOutcome?

    public init(
        protocol: Int = protocolVersion, version: String, hasConfig: Bool,
        defaultModel: String? = nil, autoAllowed: Bool = false, lowMemory: Bool = false,
        totalRamMb: Int, paths: HostPaths, theme: Theme, showThinking: Bool = false,
        commands: [CommandInfo] = [], keymap: [KeyBinding] = [],
        configProblem: ConfigProblem? = nil, sandbox: SandboxStatus? = nil,
        hasReleases: Bool = false, update: UpdateOutcome? = nil
    ) {
        self.protocol = `protocol`
        self.version = version
        self.hasConfig = hasConfig
        self.defaultModel = defaultModel
        self.autoAllowed = autoAllowed
        self.lowMemory = lowMemory
        self.totalRamMb = totalRamMb
        self.paths = paths
        self.theme = theme
        self.showThinking = showThinking
        self.commands = commands
        self.keymap = keymap
        self.configProblem = configProblem
        self.sandbox = sandbox
        self.hasReleases = hasReleases
        self.update = update
    }

    enum CodingKeys: String, CodingKey {
        case `protocol`
        case version
        case hasConfig = "has_config"
        case defaultModel = "default_model"
        case autoAllowed = "auto_allowed"
        case lowMemory = "low_memory"
        case totalRamMb = "total_ram_mb"
        case paths
        case theme
        case showThinking = "show_thinking"
        case commands
        case keymap
        case configProblem = "config_problem"
        case sandbox
        case hasReleases = "has_releases"
        case update
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        `protocol` = try c.decode(Int.self, forKey: .protocol)
        version = try c.decode(String.self, forKey: .version)
        hasConfig = try c.decode(Bool.self, forKey: .hasConfig)
        defaultModel = try c.decodeIfPresent(String.self, forKey: .defaultModel)
        autoAllowed = try c.decode(Bool.self, forKey: .autoAllowed)
        lowMemory = try c.decode(Bool.self, forKey: .lowMemory)
        totalRamMb = try c.decode(Int.self, forKey: .totalRamMb)
        paths = try c.decode(HostPaths.self, forKey: .paths)
        theme = try c.decode(Theme.self, forKey: .theme)
        showThinking = try c.decode(Bool.self, forKey: .showThinking)
        commands = try c.decode([CommandInfo].self, forKey: .commands)
        keymap = try c.decode([KeyBinding].self, forKey: .keymap)
        configProblem = try c.decodeIfPresent(ConfigProblem.self, forKey: .configProblem)
        sandbox = try c.decodeIfPresent(SandboxStatus.self, forKey: .sandbox)
        hasReleases = try c.decodeIfPresent(Bool.self, forKey: .hasReleases) ?? false
        update = try c.decodeIfPresent(UpdateOutcome.self, forKey: .update)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(`protocol`, forKey: .protocol)
        try c.encode(version, forKey: .version)
        try c.encode(hasConfig, forKey: .hasConfig)
        try c.encodeIfPresent(defaultModel, forKey: .defaultModel)
        try c.encode(autoAllowed, forKey: .autoAllowed)
        try c.encode(lowMemory, forKey: .lowMemory)
        try c.encode(totalRamMb, forKey: .totalRamMb)
        try c.encode(paths, forKey: .paths)
        try c.encode(theme, forKey: .theme)
        try c.encode(showThinking, forKey: .showThinking)
        try c.encode(commands, forKey: .commands)
        try c.encode(keymap, forKey: .keymap)
        try c.encodeIfPresent(configProblem, forKey: .configProblem)
        try c.encodeIfPresent(sandbox, forKey: .sandbox)
        if hasReleases { try c.encode(true, forKey: .hasReleases) }
        try c.encodeIfPresent(update, forKey: .update)
    }
}

public struct HostPaths: Codable, Hashable, Sendable {
    public var config: String
    public var data: String
    public var state: String
    public var cache: String

    public init(config: String, data: String, state: String, cache: String) {
        self.config = config
        self.data = data
        self.state = state
        self.cache = cache
    }
}

/// A theme's colours as `#rrggbb`.
public struct Theme: Codable, Hashable, Sendable {
    public var name: String
    public var dark: Bool
    /// Use the system's own text and background colours (the `mono` theme).
    public var terminalDefault: Bool
    public var colors: ThemeColors
    /// Every colour of the theme as the host resolves it (proposed, protocol section 16).
    /// Left out by a host that does not send it; the app then uses a built-in palette.
    public var palette: ThemePalette?

    public init(
        name: String, dark: Bool, terminalDefault: Bool = false, colors: ThemeColors,
        palette: ThemePalette? = nil
    ) {
        self.name = name
        self.dark = dark
        self.terminalDefault = terminalDefault
        self.colors = colors
        self.palette = palette
    }

    enum CodingKeys: String, CodingKey {
        case name
        case dark
        case terminalDefault = "terminal_default"
        case colors
        case palette
    }

    /// The built-in `low-dark` theme, for previews and before `hello` answers.
    public static let lowDark = Theme(
        name: "low-dark", dark: true,
        colors: ThemeColors(
            background: "#121218", surface: "#1a1a24", border: "#30303f", text: "#e4e4ec",
            textMuted: "#9c9cb0", accent: "#8f9dff", user: "#a9b4ff", assistant: "#e4e4ec",
            thinking: "#8d8da1", tool: "#a8a8bc", success: "#7cc39a", warning: "#d6b06c",
            error: "#e58f95", selection: "#2a2d4a", code: "#c3c6d8", diffAdd: "#7cc39a",
            diffDel: "#e58f95", meterOk: "#8f9dff", meterWarn: "#d6b06c", meterCrit: "#e58f95"))
}

public struct ThemeColors: Codable, Hashable, Sendable {
    public var background: String
    public var surface: String
    public var border: String
    public var text: String
    public var textMuted: String
    public var accent: String
    public var user: String
    public var assistant: String
    public var thinking: String
    public var tool: String
    public var success: String
    public var warning: String
    public var error: String
    public var selection: String
    public var code: String
    public var diffAdd: String
    public var diffDel: String
    public var meterOk: String
    public var meterWarn: String
    public var meterCrit: String

    public init(
        background: String, surface: String, border: String, text: String, textMuted: String,
        accent: String, user: String, assistant: String, thinking: String, tool: String,
        success: String, warning: String, error: String, selection: String, code: String,
        diffAdd: String, diffDel: String, meterOk: String, meterWarn: String, meterCrit: String
    ) {
        self.background = background
        self.surface = surface
        self.border = border
        self.text = text
        self.textMuted = textMuted
        self.accent = accent
        self.user = user
        self.assistant = assistant
        self.thinking = thinking
        self.tool = tool
        self.success = success
        self.warning = warning
        self.error = error
        self.selection = selection
        self.code = code
        self.diffAdd = diffAdd
        self.diffDel = diffDel
        self.meterOk = meterOk
        self.meterWarn = meterWarn
        self.meterCrit = meterCrit
    }

    enum CodingKeys: String, CodingKey {
        case background
        case surface
        case border
        case text
        case textMuted = "text_muted"
        case accent
        case user
        case assistant
        case thinking
        case tool
        case success
        case warning
        case error
        case selection
        case code
        case diffAdd = "diff_add"
        case diffDel = "diff_del"
        case meterOk = "meter_ok"
        case meterWarn = "meter_warn"
        case meterCrit = "meter_crit"
    }
}

/// `Theme.palette` (proposed, protocol section 16): every colour of a theme as
/// `low_view::Palette` serialises it, colours as `#rrggbb`. LowUI's generated `Palette`
/// decodes the same shape, but LowProtocol stays Foundation-only and cannot see it, so this
/// mirror carries the values and LowUI converts them.
public struct ThemePalette: Codable, Hashable, Sendable {
    /// The 20 base roles, as in `colors`.
    public var base: ThemeColors
    public var sidebar: String
    public var overlay: String
    public var userBubble: String
    public var borderSubtle: String
    public var borderStrong: String
    public var textStrong: String
    public var textDisabled: String
    public var accentHover: String
    public var accentPressed: String
    public var onAccent: String
    public var onError: String
    public var quiet: String
    public var errorQuiet: String
    public var warningQuiet: String
    public var successQuiet: String
    public var diffAddQuiet: String
    public var diffDelQuiet: String
    public var primary: String
    public var onPrimary: String
    public var raised: String
    /// The soft button's fill and the ink of data marks (D1): nil from a host that predates
    /// them.
    public var control: String?
    public var ink: String?
    public var hover: ThemeLayer
    public var pressed: ThemeLayer
    public var selected: ThemeLayer
    public var accentSoft: ThemeLayer
    public var successSoft: ThemeLayer
    public var warningSoft: ThemeLayer
    public var errorSoft: ThemeLayer
    public var diffAddBg: ThemeLayer
    public var diffDelBg: ThemeLayer
    /// Word marks and the review note's fill (D1): nil from a host that predates them.
    public var diffAddWord: ThemeLayer?
    public var diffDelWord: ThemeLayer?
    public var noteBg: ThemeLayer?
    public var scrim: ThemeLayer
    public var shadow: ThemeLayer
    public var highlight: ThemeLayer
    public var glow: ThemeLayer
    public var highContrast: Bool
    public var dark: Bool

    public init(
        base: ThemeColors, sidebar: String, overlay: String, userBubble: String,
        borderSubtle: String, borderStrong: String, textStrong: String, textDisabled: String,
        accentHover: String, accentPressed: String, onAccent: String, onError: String,
        quiet: String, errorQuiet: String, warningQuiet: String, successQuiet: String,
        diffAddQuiet: String, diffDelQuiet: String, primary: String, onPrimary: String,
        raised: String,
        hover: ThemeLayer, pressed: ThemeLayer, selected: ThemeLayer, accentSoft: ThemeLayer,
        successSoft: ThemeLayer, warningSoft: ThemeLayer, errorSoft: ThemeLayer,
        diffAddBg: ThemeLayer, diffDelBg: ThemeLayer, scrim: ThemeLayer, shadow: ThemeLayer,
        highlight: ThemeLayer, glow: ThemeLayer, highContrast: Bool, dark: Bool,
        diffAddWord: ThemeLayer? = nil, diffDelWord: ThemeLayer? = nil, noteBg: ThemeLayer? = nil,
        control: String? = nil, ink: String? = nil
    ) {
        self.base = base
        self.sidebar = sidebar
        self.overlay = overlay
        self.userBubble = userBubble
        self.borderSubtle = borderSubtle
        self.borderStrong = borderStrong
        self.textStrong = textStrong
        self.textDisabled = textDisabled
        self.accentHover = accentHover
        self.accentPressed = accentPressed
        self.onAccent = onAccent
        self.onError = onError
        self.quiet = quiet
        self.errorQuiet = errorQuiet
        self.warningQuiet = warningQuiet
        self.successQuiet = successQuiet
        self.diffAddQuiet = diffAddQuiet
        self.diffDelQuiet = diffDelQuiet
        self.primary = primary
        self.onPrimary = onPrimary
        self.raised = raised
        self.control = control
        self.ink = ink
        self.hover = hover
        self.pressed = pressed
        self.selected = selected
        self.accentSoft = accentSoft
        self.successSoft = successSoft
        self.warningSoft = warningSoft
        self.errorSoft = errorSoft
        self.diffAddBg = diffAddBg
        self.diffDelBg = diffDelBg
        self.diffAddWord = diffAddWord
        self.diffDelWord = diffDelWord
        self.noteBg = noteBg
        self.scrim = scrim
        self.shadow = shadow
        self.highlight = highlight
        self.glow = glow
        self.highContrast = highContrast
        self.dark = dark
    }

    enum CodingKeys: String, CodingKey {
        case base
        case sidebar
        case overlay
        case userBubble = "user_bubble"
        case borderSubtle = "border_subtle"
        case borderStrong = "border_strong"
        case textStrong = "text_strong"
        case textDisabled = "text_disabled"
        case accentHover = "accent_hover"
        case accentPressed = "accent_pressed"
        case onAccent = "on_accent"
        case onError = "on_error"
        case quiet
        case errorQuiet = "error_quiet"
        case warningQuiet = "warning_quiet"
        case successQuiet = "success_quiet"
        case diffAddQuiet = "diff_add_quiet"
        case diffDelQuiet = "diff_del_quiet"
        case primary
        case onPrimary = "on_primary"
        case raised
        case control
        case ink
        case hover
        case pressed
        case selected
        case accentSoft = "accent_soft"
        case successSoft = "success_soft"
        case warningSoft = "warning_soft"
        case errorSoft = "error_soft"
        case diffAddBg = "diff_add_bg"
        case diffDelBg = "diff_del_bg"
        case diffAddWord = "diff_add_word"
        case diffDelWord = "diff_del_word"
        case noteBg = "note_bg"
        case scrim
        case shadow
        case highlight
        case glow
        case highContrast = "high_contrast"
        case dark
    }
}

/// A colour drawn at an opacity over whatever is below it: `{color, alpha}`.
public struct ThemeLayer: Codable, Hashable, Sendable {
    /// `#rrggbb`.
    public var color: String
    /// 0 to 1.
    public var alpha: Double

    public init(color: String, alpha: Double) {
        self.color = color
        self.alpha = alpha
    }
}

public struct CommandInfo: Codable, Hashable, Sendable {
    /// e.g. `/mode`, or `# <note>`.
    public var name: String
    /// e.g. `plan|ask|accept-edits|auto|allow-all`; empty when there are none.
    public var args: String
    public var about: String

    public init(name: String, args: String = "", about: String) {
        self.name = name
        self.args = args
        self.about = about
    }
}

public struct KeyBinding: Codable, Hashable, Sendable {
    /// An action of the keyboard map, e.g. `app.palette`, `turn.stop`, `view.terminal`.
    public var action: String
    /// The chord keycaps show, e.g. `cmd+k`, `shift+tab`, `f2`; `""` when the action has
    /// none.
    public var chord: String
    /// Every chord of the action, first `chord`, when it has more than one.
    public var chords: [String]?

    public init(action: String, chord: String, chords: [String]? = nil) {
        self.action = action
        self.chord = chord
        self.chords = chords
    }
}

public struct VisibleParams: Codable, Hashable, Sendable {
    public var visible: Bool
    public init(visible: Bool) { self.visible = visible }
}

/// `{}`: a method without params, or with nothing to return.
public struct Empty: Codable, Hashable, Sendable {
    public init() {}

    public init(from decoder: any Decoder) throws {
        _ = try decoder.container(keyedBy: AnyKey.self)
    }

    public func encode(to encoder: any Encoder) throws {
        _ = encoder.container(keyedBy: AnyKey.self)
    }
}
