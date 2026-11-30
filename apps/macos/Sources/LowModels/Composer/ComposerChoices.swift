import Foundation
import LowProtocol

// The composer's controls that are not the text: the mode, model and effort pickers, the
// add menu, the plan strip and the queued rows (ui-spec 5.17), and the keys of its text.

// MARK: - Permission mode

/// The permission modes as the mode picker offers them.
public enum ComposerModes {
    /// The modes the picker lists, in ladder order: the session's `Status.modes` when the
    /// host sends them (Allow everything last, 3.1.3); else Plan, Ask, Accept edits, and
    /// Auto only when `Hello.auto_allowed`.
    public static func choices(autoAllowed: Bool, offered: [PermissionMode] = [])
        -> [PermissionMode]
    {
        let known = offered.filter { $0 != .unknown }
        if !known.isEmpty {
            return PermissionMode.ladder.filter { known.contains($0) }
        }
        return autoAllowed ? [.plan, .ask, .acceptEdits, .auto] : [.plan, .ask, .acceptEdits]
    }

    /// The state dot of a mode's chip (5.17): Plan an `accent` dot, Ask none, Accept edits a
    /// hollow `warning` dot, Auto and Allow everything a filled `warning` dot. No coloured
    /// words.
    public static func dot(_ mode: PermissionMode) -> ModeDot? {
        switch mode {
        case .plan: .accent
        case .ask, .unknown: nil
        case .acceptEdits: .hollowWarning
        case .auto, .allowAll: .warning
        }
    }

    /// Shift+Tab: Ask, Accept edits, Plan, (Auto), Ask.
    public static func next(after mode: PermissionMode, autoAllowed: Bool) -> PermissionMode {
        switch mode {
        case .ask: .acceptEdits
        case .acceptEdits: .plan
        case .plan: autoAllowed ? .auto : .ask
        case .auto, .allowAll, .unknown: .ask
        }
    }

    /// The picker's label.
    public static func label(_ mode: PermissionMode) -> String {
        switch mode {
        case .plan: "Plan"
        case .ask, .unknown: "Ask"
        case .acceptEdits: "Accept edits"
        case .auto: "Auto"
        case .allowAll: "Allow everything"
        }
    }

    /// The description under each item of the menu.
    public static func about(_ mode: PermissionMode) -> String {
        switch mode {
        case .plan: "Read-only. LOW proposes, you decide."
        case .ask, .unknown: "Edits and commands ask first."
        case .acceptEdits: "Edits inside the project run. Commands still ask."
        case .auto: "Everything runs except high-risk actions."
        case .allowAll: "Runs without asking, except what still stops or asks."
        }
    }

    /// The description as the menu shows it (D2-14, bug 21): on two lines at most, broken
    /// at the space nearest the middle once it is longer than `lineChars`, so it fits the
    /// 320 pt menu instead of widening it or being cut.
    public static func aboutLines(_ mode: PermissionMode) -> String {
        twoLines(about(mode))
    }

    /// A line of the mode menu's description holds about this many characters at `small`.
    public static let lineChars = 34

    /// `text` on two lines at most: as it is when short, else broken at the space nearest
    /// its middle (after a sentence's end when there is one near).
    public static func twoLines(_ text: String) -> String {
        guard text.count > lineChars else { return text }
        let chars = Array(text)
        let middle = chars.count / 2
        let spaces = chars.indices.filter { chars[$0] == " " }
        guard !spaces.isEmpty else { return text }
        // A sentence's end within a third of the length from the middle wins.
        let sentence = spaces.filter { $0 > 0 && chars[$0 - 1] == "." }
            .min { abs($0 - middle) < abs($1 - middle) }
        let nearest = spaces.min { abs($0 - middle) < abs($1 - middle) }!
        let cut = sentence.map { abs($0 - middle) <= chars.count / 3 ? $0 : nearest } ?? nearest
        return String(chars[..<cut]) + "\n" + String(chars[(cut + 1)...])
    }

    /// The menu's last line.
    public static let footnote = "Shift+Tab cycles"
}

// MARK: - Profiles

/// The words of the new-session state's profile choice (5.17, F5-03).
public enum ProfileWords {
    /// The built-in default's id: a status without a profile is this one.
    public static let code = "code"

    /// A profile's name for its segment: the host's name, else its id with a capital.
    public static func name(_ profile: ProfileInfo) -> String {
        if !profile.name.isEmpty { return profile.name }
        return profile.id.prefix(1).uppercased() + profile.id.dropFirst()
    }

    /// The choice draws as a segmented control up to this many profiles, else a picker.
    public static let segmentsAtMost = 4
}

// MARK: - Reasoning effort

/// The dot before a mode's label.
public enum ModeDot: Hashable, Sendable {
    case accent
    case hollowWarning
    case warning
}

/// The reasoning levels as the effort picker offers them.
public enum ComposerEfforts {
    /// The whole menu: Default (the provider's own, `nil`), Off, Low, Medium, High, Extra
    /// high, Max. Offered while the host does not say what the model accepts; the engine
    /// then uses the nearest lower one.
    public static let choices: [ReasoningLevel?] = [nil, .off, .low, .medium, .high, .xhigh, .max]

    /// The menu for a model's `reasoning_control` (D6): Default and the levels it accepts;
    /// `nil` when it has no control, and the picker is hidden; the whole menu when unknown.
    public static func choices(for control: ReasoningControl?) -> [ReasoningLevel?]? {
        guard let control else { return choices }
        guard control.adjustable else { return nil }
        return [nil] + control.levels.filter { $0 != .unknown }
    }

    /// A menu item's name.
    public static func name(_ level: ReasoningLevel?) -> String {
        switch level {
        case nil, .unknown?: "Default"
        case .off?: "Off"
        case .low?: "Low"
        case .medium?: "Medium"
        case .high?: "High"
        case .xhigh?: "Extra high"
        case .max?: "Max"
        }
    }

    /// The picker's label: "Effort: medium".
    public static func label(_ level: ReasoningLevel?) -> String {
        "Effort: " + name(level).lowercased()
    }

    /// The line under the items: what a change costs, since it starts a new context epoch.
    /// For a local model the time to read the conversation again, when it is known.
    public static func price(place: ModelPlace, rereadSecs: Double) -> String {
        guard place == .computer else {
            return "The provider's cache is rebuilt on the next request"
        }
        guard rereadSecs > 0 else { return "The model re-reads the conversation" }
        return "The model re-reads the conversation: about " + StatusFormat.estimate(rereadSecs)
    }
}

// MARK: - The add menu

/// What the add menu inserts, each with the character it types.
public enum ComposerInsert: String, Hashable, Sendable, CaseIterable {
    /// "Mention a file  @".
    case file = "@"
    /// "Command  /".
    case command = "/"
    /// "Remember a note in LOW.md  #".
    case note = "#"

    public var title: String {
        switch self {
        case .file: "Mention a file"
        case .command: "Command"
        case .note: "Remember a note in LOW.md"
        }
    }
}

// MARK: - The model picker

/// A model in the model picker's menu.
public struct ComposerModelItem: Hashable, Sendable, Identifiable {
    /// `local/granite-4.2-3b`, `chatgpt/gpt-6.2-sol`: what `set_model` takes.
    public var model: String
    /// The display name: `granite-4.2-3b`, `GPT-6.2 Sol`.
    public var name: String
    /// At the right, for a local model: "Ready", "Loading", "Stopped", "Could not load" or
    /// its fit ("Tight", "Too big").
    public var state: String?
    /// Under the name: what changing to it costs, for a local model in a session with
    /// turns ("Re-reads 18K tokens · about 2.5 min"); nothing for a cloud model.
    public var price: String?
    public var isCurrent: Bool

    public var id: String { model }

    public init(
        model: String, name: String, state: String? = nil, price: String? = nil,
        isCurrent: Bool = false
    ) {
        self.model = model
        self.name = name
        self.state = state
        self.price = price
        self.isCurrent = isCurrent
    }
}

/// A heading of the model picker's menu and its models: the groups of `models.list`
/// ("Local models", "ChatGPT plan · ada@example.com", "OpenRouter", a server's id).
public struct ComposerModelSection: Hashable, Sendable, Identifiable {
    public var title: String
    public var items: [ComposerModelItem]

    public var id: String { title }

    public init(title: String, items: [ComposerModelItem]) {
        self.title = title
        self.items = items
    }
}

/// The model picker's menu (5.17), from the models to choose.
public enum ComposerModels {
    /// Every model of `rows` by its group, in the host's order. The session's model is
    /// marked; when the list does not have it, it comes first, in its provider's group or
    /// under a heading of its own. Each other local model says what the switch costs once
    /// the session has a conversation of `tokens` to read again.
    public static func sections(
        rows: [ModelChoice], current: String, tokens: Int
    ) -> [ComposerModelSection] {
        var sections = ModelGroup.of(rows).map { group in
            ComposerModelSection(
                title: group.title,
                items: group.rows.map { row in
                    ComposerModelItem(
                        model: row.id, name: row.name, state: row.stateWord,
                        price: row.id == current || row.localID == nil
                            ? nil : price(tokens: tokens, readTps: row.readTps),
                        isCurrent: row.id == current)
                })
        }
        if !current.isEmpty && !rows.contains(where: { $0.id == current }) {
            let item = ComposerModelItem(
                model: current, name: ModelPlace.name(current), isCurrent: true)
            let provider = ModelRef(current)?.provider
            if let i = sections.firstIndex(where: { section in
                rows.contains { $0.group == section.title && $0.provider == provider }
            }) {
                sections[i].items.insert(item, at: 0)
            } else {
                sections.insert(ComposerModelSection(title: heading(current), items: [item]), at: 0)
            }
        }
        return sections
    }

    /// The heading for a model the list does not have.
    static func heading(_ model: String) -> String {
        switch ModelPlace.of(model) {
        case .computer: "Local models"
        case .cloud, .server: ModelRef(model)?.provider ?? model
        }
    }

    /// What moving to a local model costs: it reads the conversation again, "Re-reads 18K
    /// tokens · about 2.5 min" at its reading speed when known. Nothing before there is a
    /// conversation.
    public static func price(tokens: Int, readTps: Double?) -> String? {
        guard tokens > 0 else { return nil }
        let reads = "Re-reads \(StatusFormat.tokens(tokens)) tokens"
        guard let readTps, readTps > 0 else { return reads }
        return reads + " · about " + StatusFormat.estimate(Double(tokens) / readTps)
    }
}

// MARK: - Queued messages

/// A message sent during a turn that waits in the engine until the turn ends (5.17).
public struct ComposerQueuedRow: Hashable, Sendable, Identifiable {
    public let id: Int
    public let text: String

    public init(id: Int, text: String) {
        self.id = id
        self.text = text
    }

    /// The row shows the message's first line.
    public var firstLine: String {
        String(text.split(separator: "\n", omittingEmptySubsequences: false).first ?? "")
    }

    /// The rows shown, at most three, and how many more wait ("2 more queued").
    public static func shown(_ rows: [ComposerQueuedRow]) -> (rows: [ComposerQueuedRow], more: Int)
    {
        (Array(rows.prefix(3)), max(0, rows.count - 3))
    }
}

// MARK: - What the app carries out

/// What the composer asks the app to do: the actions `session.send` hands back that are
/// not the composer's own, and its controls that lead elsewhere.
public enum ComposerIntent: Hashable, Sendable {
    /// `/help`: show the commands of `Hello.commands` and the keys.
    case help
    /// `/theme` without a name: open the theme picker. (With a name the composer switches
    /// the theme itself.)
    case pickTheme
    /// `/thinking`: show or hide reasoning cells. The composer has already flipped
    /// `HostInfo.showThinking` and told the host.
    case toggleThinking
    /// `/rewind n`: rewind that many turns, after confirming (6.10).
    case rewind(turns: Int)
    /// Something to show the user, e.g. `unknown command /frob (type /help)`.
    case note(String)
    /// `/quit`: close the session's window or tab.
    case quit
    /// `/tui`, `/gui`: switch between the rich and the terminal view.
    case switchView
    /// `/usage`: the Usage screen, on the range given (or `session`).
    case openUsage(String?)
    /// Another model in the model picker: the session moves to it (`Op::SetModel`), and
    /// keeps its conversation (5.17, D12).
    case chooseModel(String)
    /// "Manage models": the model manager.
    case manageModels
    /// The plan strip: open the inspector on Plan.
    case openPlan
    /// The mode picker's last item, or a typed `/mode allow-all`: Allow everything for this
    /// session, at once in a confirmed project, else after its dialog (3.1.3).
    case allowEverything
}

/// The composer's pickers that the menus open.
public enum ComposerPicker: Hashable, Sendable {
    case model
    case effort
}

/// How a message is sent from the keyboard (Settings › General › "Send with",
/// `[app] send_key`).
public enum ComposerSendKey: String, Hashable, Sendable, CaseIterable {
    /// Enter sends; Shift+Enter adds a line.
    case enter
    /// Mod+Enter sends; Enter adds a line.
    case modEnter = "mod_enter"
}

// MARK: - Keys

/// The modifiers of a key press.
public struct ComposerKeyModifiers: OptionSet, Hashable, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }

    public static let shift = ComposerKeyModifiers(rawValue: 1)
    public static let option = ComposerKeyModifiers(rawValue: 2)
    public static let control = ComposerKeyModifiers(rawValue: 4)
    public static let command = ComposerKeyModifiers(rawValue: 8)
}

/// A key the composer's text handles itself (5.17). Everything else is typing.
public enum ComposerKey: Hashable, Sendable {
    /// Return or Enter.
    case enter(ComposerKeyModifiers)
    /// Ctrl+J.
    case lineFeed
    case tab
    /// Shift+Tab.
    case backtab
    case escape
    case up
    case down
    /// A character typed without Command, Control or Option: a digit answers a question.
    case character(Character)
}

/// Where the caret is, for Up and Down while walking the history.
public struct ComposerKeyContext: Hashable, Sendable {
    /// On the first line on screen.
    public var caretOnFirstLine: Bool
    /// On the last line on screen.
    public var caretOnLastLine: Bool

    public init(caretOnFirstLine: Bool = true, caretOnLastLine: Bool = true) {
        self.caretOnFirstLine = caretOnFirstLine
        self.caretOnLastLine = caretOnLastLine
    }
}

/// What the text view does with a key after the model saw it.
public enum ComposerKeyResult: Hashable, Sendable {
    /// The model did what the key does.
    case handled
    /// Insert a line break.
    case newline
    /// The key is the text view's: move the caret, type it.
    case ignored
    /// Move focus to the next control.
    case focusNext
}
