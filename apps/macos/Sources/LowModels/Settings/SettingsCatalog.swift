import Foundation
import LowProtocol

// Every row of ui-spec 6.4 as data: where it sits, what it says, the control it has and
// where its value is kept. The Settings pages draw from it, search reads its words, and the
// model writes each change to the place the row names. Rows that the host lists (providers,
// projects) and the shortcuts of 7.1 are added by the model at run time.

/// The sections of Settings, in the navigation's order.
public enum SettingsSection: String, CaseIterable, Identifiable, Hashable, Sendable {
    case general
    case appearance
    case providers
    case localModels = "local_models"
    case permissions
    /// MCP servers.
    case mcp
    case keybindings
    case context
    case projects
    case advanced
    case about

    public var id: String { rawValue }

    /// The navigation row's label and the page's title.
    public var title: String {
        switch self {
        case .general: "General"
        case .appearance: "Appearance"
        case .providers: "Providers"
        case .localModels: "Local models"
        case .permissions: "Permissions"
        case .mcp: "MCP servers"
        case .keybindings: "Keybindings"
        case .context: "Context"
        case .projects: "Projects"
        case .advanced: "Advanced"
        case .about: "About"
        }
    }

    /// The navigation row's icon, by its name in the token file's `[icons]`.
    public var icon: String {
        switch self {
        case .general: "settings"
        case .appearance: "contrast"
        case .providers: "key"
        case .localModels: "chip"
        case .permissions: "shield"
        case .mcp: "server"
        case .keybindings: "keyboard"
        case .context: "context"
        case .projects: "folder"
        case .advanced: "terminal"
        case .about: "info"
        }
    }

    /// The lines under the page's title. The specification words them for Providers only
    /// (its mockup); the other pages start with their first card.
    public var intro: String? {
        switch self {
        case .providers:
            "Where models come from. Keys are kept in the system keychain or read from your "
                + "environment, never from config.toml."
        default: nil
        }
    }
}

/// One choice of a segmented control, picker or group of radio cards.
public struct SettingChoice: Hashable, Sendable, Identifiable {
    /// What is stored when it is chosen.
    public var value: JSONValue
    public var label: String
    /// A radio card's or menu item's description.
    public var detail: String?

    public var id: JSONValue { value }

    public init(_ value: JSONValue, _ label: String, detail: String? = nil) {
        self.value = value
        self.label = label
        self.detail = detail
    }
}

/// The control a row has.
public enum SettingControl: Hashable, Sendable {
    /// A toggle storing `on` or `off`.
    case toggle(on: JSONValue, off: JSONValue)
    case segmented([SettingChoice])
    /// An outlined picker.
    case picker([SettingChoice])
    /// Radio cards, one per choice, with its description.
    case radioCards([SettingChoice])
    /// A number field with its unit.
    case number(unit: String, range: ClosedRange<Int>)
    /// "Automatic" or "Fixed" and, with Fixed, a number field (`local.port`).
    case automaticOrNumber(range: ClosedRange<Int>)
    /// The grid of theme cards.
    case themes
    /// A picker of the themes `themes.list` names.
    case themePicker
    /// A picker of the models the host knows of.
    case models
    /// A list of permission rules, each checked with `rules.check` before it is added.
    case rules
    /// A list of folders, added with the folder chooser.
    case folders
    /// A list of names typed into a field.
    case names
    /// A path shown read-only, with a button that chooses another.
    case path
    /// A fact: shown, not changed.
    case fact
    /// Buttons only.
    case actions

    /// A toggle storing `true` or `false`.
    public static let bool = SettingControl.toggle(on: true, off: false)
}

/// Where a row's value is kept.
public enum SettingStore: Hashable, Sendable {
    /// A key of config.toml, by its dotted path, written with `settings.set`.
    case config(String)
    /// `ui.toml`'s `theme`, written with `prefs.set`.
    case prefsTheme
    /// `ui.toml`'s `show_thinking`, written with `prefs.set`.
    case prefsShowThinking
    /// Nothing is kept ("n/a" in 6.4): facts and buttons.
    case none
    /// 6.4 names a place the host does not have yet, so the row cannot be changed.
    case unavailable(String)
}

/// One row of a Settings page.
public struct SettingRow: Identifiable, Hashable, Sendable {
    /// The config key for rows that store one, else a name of its own.
    public var id: String
    public var section: SettingsSection
    /// The `subheading` title of the group of cards the row starts or sits in.
    public var group: String?
    public var label: String
    /// The description under the label, or the help line under the control.
    public var detail: String?
    public var control: SettingControl
    public var store: SettingStore
    /// Shown in the egui app only (Advanced › Renderer).
    public var eguiOnly: Bool
    /// What the control shows while config.toml leaves the key out, when that is not off
    /// or empty: the schema's default, as `settings.get` does not write defaults.
    public var defaultValue: JSONValue?

    public init(
        _ id: String, _ section: SettingsSection, group: String? = nil, label: String,
        detail: String? = nil, control: SettingControl, store: SettingStore,
        eguiOnly: Bool = false, defaultValue: JSONValue? = nil
    ) {
        self.defaultValue = defaultValue
        self.id = id
        self.section = section
        self.group = group
        self.label = label
        self.detail = detail
        self.control = control
        self.store = store
        self.eguiOnly = eguiOnly
    }

    /// The config.toml key, for rows kept there.
    public var key: String? {
        if case .config(let key) = store { return key }
        return nil
    }

    /// The choices of a segmented control, picker or radio cards.
    public var choices: [SettingChoice] {
        switch control {
        case .segmented(let c), .picker(let c), .radioCards(let c): c
        default: []
        }
    }

    /// The words search looks at: the label and the description.
    public var words: String {
        [label, detail].compactMap { $0 }.joined(separator: " ")
    }
}

/// The rows of 6.4 that do not come from the host.
public enum SettingsCatalog {
    /// Every row, in page order.
    public static let rows: [SettingRow] =
        general + appearance + providers + localModels + permissions + context + advanced
        + about

    /// A row by its id.
    public static func row(_ id: String) -> SettingRow? {
        index[id]
    }

    /// The rows of one section, in page order. The egui app's own rows are left out.
    public static func rows(in section: SettingsSection) -> [SettingRow] {
        rows.filter { $0.section == section && !$0.eguiOnly }
    }

    private static let index = Dictionary(uniqueKeysWithValues: rows.map { ($0.id, $0) })

    /// The sentence under "Default view" (6.2: the terminal view's limits).
    public static let terminalLimits =
        "Screen readers get the terminal view as one block of text and are not told about "
        + "changes; the rich view is the accessible one. Input methods, wide characters and "
        + "selection work but are simpler than in a terminal emulator."

    /// What low-memory mode turns off, as docs/config.md says it.
    public static let lowMemoryEffect =
        "Low-memory mode leaves room for a local model: the app keeps fewer messages of each "
        + "session and fewer sessions ready, draws less often, and turns off code colours, "
        + "shadows and animations."

    /// Where the `low` command is installed (General).
    public static let lowCommandPath = "/usr/local/bin/low"

    // MARK: - General

    static let general: [SettingRow] = [
        SettingRow(
            "app.default_view", .general, label: "Default view", detail: terminalLimits,
            control: .segmented([
                SettingChoice("rich", "Rich"), SettingChoice("terminal", "Terminal"),
            ]),
            store: .config("app.default_view")),
        SettingRow(
            "app.on_start", .general, label: "When LOW starts",
            control: .picker([
                SettingChoice("reopen", "Reopen the last sessions"),
                SettingChoice("new", "Start with a new session"),
            ]),
            store: .config("app.on_start")),
        // The general harness (plan-frontier 3.3): what a new session starts as, and web
        // search for cloud models.
        SettingRow(
            "profiles.default", .general, label: "New sessions start as",
            detail: "Each new session can choose its own before its first message.",
            control: .picker([
                SettingChoice("code", "Code"), SettingChoice("general", "General"),
                SettingChoice("research", "Research"),
            ]),
            store: .config("profiles.default"), defaultValue: "code"),
        SettingRow(
            "tools.web_search", .general, label: "Let cloud models search the web",
            detail: "Each search asks first unless you allow it. Local models never search.",
            control: .bool, store: .config("tools.web_search"), defaultValue: true),
        // macOS writes keys as symbols (9.2): Enter is ↩ and Mod+Enter ⌘↩.
        SettingRow(
            "app.send_key", .general, label: "Send with",
            control: .segmented([SettingChoice("enter", "↩"), SettingChoice("mod_enter", "⌘↩")]),
            store: .config("app.send_key")),
        SettingRow(
            "app.notify.finished", .general, label: "Notify when a session finishes",
            control: .bool, store: .config("app.notify.finished")),
        SettingRow(
            "app.notify.needs_user", .general,
            label: "Notify when a session needs approval or asks", control: .bool,
            store: .config("app.notify.needs_user")),
        SettingRow(
            "app.notify.failed", .general, label: "Notify when a session fails", control: .bool,
            store: .config("app.notify.failed")),
        SettingRow(
            "app.notify.downloads", .general, label: "Notify when a download finishes",
            control: .bool, store: .config("app.notify.downloads")),
        SettingRow(
            "app.notify.background_only", .general, label: "Only when LOW is in the background",
            control: .bool, store: .config("app.notify.background_only")),
        SettingRow(
            "app.notify.sound", .general, label: "Play a sound", control: .bool,
            store: .config("app.notify.sound")),
        // Attached files (plan-attachments 7.12).
        SettingRow(
            "attachments.image_detail", .general, group: "Attached files", label: "Image detail",
            detail:
                "Automatic sends up to what the model reads, 2576 px on newer Claude models. "
                + "Standard stops at 1568 px and uses about a third of the tokens.",
            control: .picker([
                SettingChoice("auto", "Automatic"), SettingChoice("standard", "Standard"),
            ]),
            store: .config("attachments.image_detail"), defaultValue: "auto"),
        SettingRow(
            "attachments.pdf", .general, group: "Attached files", label: "PDFs",
            detail: "Automatic sends a small PDF as it is and a large one as its text.",
            control: .picker([
                SettingChoice("auto", "Automatic"), SettingChoice("native", "Always the original"),
                SettingChoice("text", "Always as text"),
            ]),
            store: .config("attachments.pdf"), defaultValue: "auto"),
        SettingRow(
            "attachments.strip_metadata", .general, group: "Attached files",
            label: "Remove location and camera details from images", control: .bool,
            store: .config("attachments.strip_metadata"), defaultValue: true),
        SettingRow(
            "attachments.storage", .general, group: "Attached files", label: "Storage",
            control: .actions, store: .none),
        SettingRow(
            "general.low_command", .general, label: "The low command", control: .fact,
            store: .none),
        SettingRow(
            "app.check_updates", .general, label: "Check for updates",
            detail: "LOW asks its releases page only when you click.", control: .actions,
            store: .none),
    ]

    // MARK: - Appearance

    static let appearance: [SettingRow] = [
        SettingRow(
            "theme", .appearance, label: "Theme", control: .themes, store: .prefsTheme),
        SettingRow(
            "ui.follow_system", .appearance, label: "Follow the system's light or dark setting",
            control: .bool, store: .config("ui.follow_system")),
        SettingRow(
            "ui.theme_light", .appearance, label: "Light theme", control: .themePicker,
            store: .config("ui.theme_light")),
        SettingRow(
            "ui.theme_dark", .appearance, label: "Dark theme", control: .themePicker,
            store: .config("ui.theme_dark")),
        SettingRow(
            "app.density", .appearance, label: "Density",
            control: .segmented([
                SettingChoice("comfortable", "Comfortable"), SettingChoice("compact", "Compact"),
            ]),
            store: .config("app.density")),
        SettingRow(
            "app.text_scale", .appearance, label: "Text size",
            control: .segmented(
                [85, 92, 100, 110, 125, 150].map { SettingChoice(.number(Double($0)), "\($0) %") }),
            store: .config("app.text_scale")),
        SettingRow(
            "app.wide_transcript", .appearance, label: "Wide transcript",
            detail: "A transcript column 960 points wide instead of 760.", control: .bool,
            store: .config("app.wide_transcript")),
        SettingRow(
            "show_thinking", .appearance, label: "Show reasoning", control: .bool,
            store: .prefsShowThinking),
        SettingRow(
            "ui.reasoning", .appearance, label: "What reasoning shows", detail: reasoningHelp,
            control: .picker([
                SettingChoice("notes", "Progress notes"), SettingChoice("summaries", "Summaries"),
                SettingChoice("off", "Nothing"),
            ]),
            store: .config("ui.reasoning")),
        SettingRow(
            "app.tool_steps", .appearance, label: "Tool steps",
            control: .picker([
                SettingChoice("grouped", "Steps"), SettingChoice("each", "Each on its own row"),
                SettingChoice("open", "Open"),
            ]),
            store: .config("app.tool_steps")),
        SettingRow(
            "app.wrap_code", .appearance, label: "Wrap code", control: .bool,
            store: .config("app.wrap_code")),
        // On macOS the system's setting decides (9.2), shown as a fact; the key is the
        // egui app's.
        SettingRow(
            "app.reduce_motion", .appearance, label: "Reduce motion", control: .fact,
            store: .none),
        SettingRow(
            "app.motion", .appearance, label: "Motion",
            control: .picker([
                SettingChoice("auto", "Automatic"), SettingChoice("full", "Full"),
                SettingChoice("balanced", "Balanced"), SettingChoice("reduced", "Reduced"),
            ]),
            store: .config("app.motion")),
        SettingRow(
            "app.intro", .appearance, label: "Launch animation",
            control: .picker([
                SettingChoice("always", "Every launch"), SettingChoice("once", "Once"),
                SettingChoice("never", "Never"),
            ]),
            store: .config("app.intro")),
        SettingRow(
            "app.low_memory", .appearance, label: "Low-memory mode", detail: lowMemoryEffect,
            control: .picker([
                SettingChoice("auto", "Automatic"), SettingChoice("on", "On"),
                SettingChoice("off", "Off"),
            ]),
            store: .config("app.low_memory")),
    ]

    // MARK: - Providers

    /// The effort levels of 5.17, and "Default": left out of config.toml.
    public static let effortChoices: [SettingChoice] = [
        SettingChoice(.null, "Default"), SettingChoice("off", "Off"), SettingChoice("low", "Low"),
        SettingChoice("medium", "Medium"), SettingChoice("high", "High"),
        SettingChoice("xhigh", "Extra high"), SettingChoice("max", "Max"),
    ]

    static let providers: [SettingRow] = [
        SettingRow(
            "default_model", .providers, group: "Defaults", label: "Default model",
            detail: "Used for new sessions", control: .models, store: .config("default_model")),
        SettingRow(
            "default_effort", .providers, group: "Defaults", label: "Default effort",
            detail: "How hard the model thinks, when it can be set",
            control: .picker(effortChoices), store: .config("default_effort")),
    ]

    // MARK: - Local models

    static let localModels: [SettingRow] = [
        SettingRow(
            "local.server_binary", .localModels, label: "llama-server program", control: .path,
            store: .config("local.server_binary")),
        SettingRow(
            "local.keep_alive", .localModels, label: "Keep models loaded",
            control: .picker([
                SettingChoice("session", "Until LOW quits"), SettingChoice("always", "Always"),
            ]),
            store: .config("local.keep_alive")),
        SettingRow(
            "local.port", .localModels, label: "Port",
            control: .automaticOrNumber(range: 1...65_535), store: .config("local.port")),
        SettingRow(
            "local.gpu_headroom_mib", .localModels, label: "Memory kept free for the system",
            control: .number(unit: "MiB", range: u32),
            store: .config("local.gpu_headroom_mib")),
        SettingRow(
            "local.models_folder", .localModels, label: "Models folder", control: .actions,
            store: .none),
        SettingRow(
            "local.hf_token", .localModels, label: "Hugging Face token", control: .fact,
            store: .none),
    ]

    // MARK: - Permissions

    /// The default modes, with the descriptions of the mode picker (5.17).
    public static let modeChoices: [SettingChoice] = [
        SettingChoice("plan", "Plan", detail: "Read-only. LOW proposes, you decide."),
        SettingChoice("ask", "Ask", detail: "Edits and commands ask first."),
        SettingChoice(
            "accept-edits", "Accept edits",
            detail: "Edits inside the project run. Commands still ask."),
    ]

    static let permissions: [SettingRow] = [
        SettingRow(
            "permissions.default_mode", .permissions, group: "Default mode",
            label: "Default mode",
            detail: "Auto mode is offered when the sandbox is on and its check passes; otherwise "
                + "only when LOW is started with --dangerously-auto.",
            control: .radioCards(modeChoices), store: .config("permissions.default_mode")),
        SettingRow(
            "sandbox.enabled", .permissions, group: "Sandbox",
            label: "Run commands in the OS sandbox",
            detail: "Commands can write only to the project, LOW's session and temporary "
                + "folders and the folders below.",
            control: .bool, store: .config("sandbox.enabled")),
        SettingRow(
            "sandbox.network", .permissions, group: "Sandbox",
            label: "Let sandboxed commands use the network",
            control: .bool, store: .config("sandbox.network")),
        SettingRow(
            "sandbox.status", .permissions, group: "Sandbox", label: "Sandbox status",
            detail: "A change applies to sessions opened afterwards.", control: .fact,
            store: .none),
        SettingRow(
            "permissions.allow", .permissions, group: "Rules", label: "Allow", control: .rules,
            store: .config("permissions.allow")),
        SettingRow(
            "permissions.ask", .permissions, group: "Rules", label: "Ask first", control: .rules,
            store: .config("permissions.ask")),
        SettingRow(
            "permissions.deny", .permissions, group: "Rules", label: "Deny", control: .rules,
            store: .config("permissions.deny")),
        SettingRow(
            "permissions.add_dirs", .permissions, group: "Folders LOW may also write to",
            label: "Folders LOW may also write to", control: .folders,
            store: .config("permissions.add_dirs")),
        SettingRow(
            "permissions.protected", .permissions, group: "Always protected",
            label: "Always protected",
            detail: "~/.ssh, ~/.aws, ~/.gnupg, the keychain and similar stores cannot be read "
                + "or written, whatever the rules say. A .env file always asks unless a rule "
                + "names it.",
            control: .fact, store: .none),
    ]

    /// The line above the rule cards.
    public static let rulesHelp =
        "A rule is tool(pattern). * matches anything. Deny wins over ask, and ask wins over "
        + "allow."

    /// The placeholder of a rule card's field.
    public static let rulePlaceholder = "bash(cargo test*)"

    // MARK: - Context

    /// Percentages.
    static let percent = 0...100
    /// The schema's `u32` fields.
    static let u32 = 0...Int(UInt32.max)

    static let context: [SettingRow] = [
        SettingRow(
            "context.auto_compact", .context, label: "Compact automatically",
            detail: "Off: LOW only suggests it.", control: .bool,
            store: .config("context.auto_compact")),
        SettingRow(
            "context.warn_pct", .context, label: "Warn at",
            control: .number(unit: "%", range: percent), store: .config("context.warn_pct")),
        SettingRow(
            "context.compact_pct_local", .context, label: "Compact at, local models",
            control: .number(unit: "%", range: percent),
            store: .config("context.compact_pct_local")),
        SettingRow(
            "context.compact_pct_cloud", .context, label: "Compact at, cloud models",
            control: .number(unit: "%", range: percent),
            store: .config("context.compact_pct_cloud")),
        SettingRow(
            "context.max_read_secs_per_result", .context,
            label: "Longest tool result, local models",
            detail: "Output is cut to what the model reads in this time, between 600 and 4,000 "
                + "tokens. The rest is saved to a file the model can page through.",
            control: .number(unit: "s", range: u32),
            store: .config("context.max_read_secs_per_result")),
        SettingRow(
            "context.cloud_result_cap", .context, label: "Longest tool result, cloud models",
            control: .number(unit: "tokens", range: u32),
            store: .config("context.cloud_result_cap")),
        SettingRow(
            "context.cloud_max_tokens", .context, label: "Largest window for cloud models",
            control: .number(unit: "tokens", range: u32),
            store: .config("context.cloud_max_tokens")),
        SettingRow(
            "memory.files", .context, label: "Memory files", control: .names,
            store: .config("memory.files")),
        SettingRow(
            "memory.budget_local", .context, label: "Memory budget, local",
            control: .number(unit: "tokens", range: u32), store: .config("memory.budget_local")),
        SettingRow(
            "memory.budget_cloud", .context, label: "Memory budget, cloud",
            control: .number(unit: "tokens", range: u32), store: .config("memory.budget_cloud")),
        SettingRow(
            "cache.stable_ttl", .context, group: "Prompt cache",
            label: "Keep the instructions cached for", detail: cacheHelp,
            control: .picker(ttlChoices), store: .config("cache.stable_ttl")),
        SettingRow(
            "cache.tail_ttl", .context, group: "Prompt cache",
            label: "Keep the conversation cached for", control: .picker(ttlChoices),
            store: .config("cache.tail_ttl")),
        SettingRow(
            "agent.narrate", .context, label: "Remind the model to say what it is doing",
            detail: narrateHelp, control: .toggle(on: "on", off: "off"),
            store: .config("agent.narrate")),
    ]

    /// `[cache]`'s lifetimes.
    static let ttlChoices = [SettingChoice("5m", "5 minutes"), SettingChoice("1h", "1 hour")]

    static let reasoningHelp =
        "Progress notes are the short updates the model writes between steps. A change "
        + "applies from a session's next context: the provider reads the conversation again "
        + "for it."

    static let cacheHelp =
        "How long the provider keeps the instructions and the conversation ready to read "
        + "again cheaply. An hour costs more to write and saves the whole re-read after a "
        + "pause. A change applies from a session's next context."

    static let narrateHelp =
        "After five steps in a row with nothing said, LOW asks the model to say in a few "
        + "words what it is doing."

    // MARK: - Advanced

    static let advanced: [SettingRow] = [
        SettingRow(
            "advanced.renderer", .advanced, label: "Renderer",
            detail: "Takes effect when LOW restarts.",
            control: .picker([
                SettingChoice("auto", "Automatic"), SettingChoice("opengl", "OpenGL"),
                SettingChoice("wgpu", "wgpu"),
            ]),
            store: .unavailable("the renderer"), eguiOnly: true),
        SettingRow(
            "advanced.files", .advanced, label: "Files", control: .actions, store: .none),
        SettingRow(
            "advanced.engine", .advanced, label: "Engine", control: .actions, store: .none),
        SettingRow(
            "anthropic.fallbacks", .advanced,
            label: "Fall back to another Claude model after a refusal",
            control: .toggle(on: "default", off: "off"), store: .config("anthropic.fallbacks")),
        SettingRow(
            "advanced.diagnostics", .advanced, label: "Diagnostics", control: .actions,
            store: .none),
        SettingRow(
            "advanced.setup", .advanced, label: "Setup", control: .actions, store: .none),
    ]

    // MARK: - About

    /// The licence line.
    public static let license = "MIT or Apache-2.0"

    /// The privacy line.
    public static let privacy =
        "No telemetry. Requests go only to the providers you set up, and to Hugging Face when "
        + "you download a model."

    static let about: [SettingRow] = [
        SettingRow("about.version", .about, label: "Version", control: .fact, store: .none),
        SettingRow(
            "about.updates", .about, label: "Check for updates", control: .actions,
            store: .none),
        SettingRow("about.license", .about, label: license, control: .fact, store: .none),
        SettingRow(
            "about.links", .about, label: "Documentation, Source, Report a problem",
            control: .actions, store: .none),
        SettingRow("about.privacy", .about, label: privacy, control: .fact, store: .none),
        SettingRow(
            "about.licences", .about, label: "Licences of bundled components", control: .fact,
            store: .none),
    ]
}

/// A settings row's note as the page shows it (D2-11): one line under the label, and the
/// rest behind an `info` popover. A note of one short line stays as it is; a longer one
/// shows its own short line, or its first sentence.
public enum SettingsNoteWords {
    /// A note longer than this is cut to one line.
    public static let oneLine = 90

    /// The short lines of the rows whose notes say their point last.
    static let short = ["app.default_view": "The rich view is the accessible one."]

    /// The line under the label, and the whole note for the popover when it was cut.
    public static func note(_ row: SettingRow) -> (line: String?, more: String?) {
        guard let detail = row.detail, detail.count > oneLine else { return (row.detail, nil) }
        if let line = short[row.id] { return (line, detail) }
        let first = detail.split(separator: ".", maxSplits: 1).first.map { String($0) + "." }
        return (first ?? detail, detail)
    }
}
