import Foundation
import LowProtocol

// The composer's controls that are not the text: the mode, model and effort pickers, the
// add menu, the plan strip and the queued rows (ui-spec 5.17), and the keys of its text.

// MARK: - Permission mode

/// The permission modes as the mode picker offers them.
public enum ComposerModes {
    /// The modes the picker lists, in its order: Plan, Ask, Accept edits, and Auto only
    /// when `Hello.auto_allowed`.
    public static func choices(autoAllowed: Bool) -> [PermissionMode] {
        autoAllowed ? [.plan, .ask, .acceptEdits, .auto] : [.plan, .ask, .acceptEdits]
    }

    /// Shift+Tab: Ask, Accept edits, Plan, (Auto), Ask.
    public static func next(after mode: PermissionMode, autoAllowed: Bool) -> PermissionMode {
        switch mode {
        case .ask: .acceptEdits
        case .acceptEdits: .plan
        case .plan: autoAllowed ? .auto : .ask
        case .auto, .unknown: .ask
        }
    }

    /// The picker's label.
    public static func label(_ mode: PermissionMode) -> String {
        switch mode {
        case .plan: "Plan"
        case .ask, .unknown: "Ask"
        case .acceptEdits: "Accept edits"
        case .auto: "Auto"
        }
    }

    /// The description under each item of the menu.
    public static func about(_ mode: PermissionMode) -> String {
        switch mode {
        case .plan: "Read-only. LOW proposes, you decide."
        case .ask, .unknown: "Edits and commands ask first."
        case .acceptEdits: "Edits inside the project run. Commands still ask."
        case .auto: "Everything runs except high-risk actions."
        }
    }

    /// The menu's last line.
    public static let footnote = "Shift+Tab cycles"
}

// MARK: - Reasoning effort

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

/// One local model in the model picker's "On this computer" group.
public struct ComposerLocalModel: Hashable, Sendable, Identifiable {
    /// `local/granite-4.2-3b`.
    public var model: String
    /// `granite-4.2-3b`.
    public var name: String
    /// At the right: "Ready", "Stopped", or the fit verdict when it does not fit well.
    public var state: String

    public var id: String { model }

    /// The installed models of an overview, with their state.
    public static func of(_ overview: ModelsOverview) -> [ComposerLocalModel] {
        let running = Set(overview.running.map(\.model))
        return overview.installed.map { m in
            let state: String =
                if running.contains(m.id) {
                    "Ready"
                } else {
                    switch m.fit {
                    case .tight: "Tight"
                    case .noFit: "Too big"
                    case .fits, .unknown: "Stopped"
                    }
                }
            return ComposerLocalModel(model: m.model, name: m.id, state: state)
        }
    }
}

// MARK: - Plan strip and queued messages

/// What the plan strip shows (5.17): the step in progress, else the first pending one,
/// else that all are done; and how far the plan is.
public struct ComposerPlanStrip: Hashable, Sendable {
    /// The glyph: in progress or pending; `done` when all steps are done.
    public var status: TodoStatus
    public var text: String
    public var done: Int
    public var total: Int

    public init(status: TodoStatus, text: String, done: Int, total: Int) {
        self.status = status
        self.text = text
        self.done = done
        self.total = total
    }

    /// "Plan · 3 of 5".
    public var progress: String { "Plan · \(done) of \(total)" }

    /// The strip of a plan; none without to-dos.
    public static func of(_ todos: [Todo]) -> ComposerPlanStrip? {
        guard !todos.isEmpty else { return nil }
        let done = todos.filter { $0.status == .done }.count
        if let step = todos.first(where: { $0.status == .inProgress })
            ?? todos.first(where: { $0.status != .done })
        {
            let status: TodoStatus = step.status == .inProgress ? .inProgress : .pending
            return ComposerPlanStrip(
                status: status, text: step.text, done: done, total: todos.count)
        }
        return ComposerPlanStrip(
            status: .done, text: "All \(todos.count) steps done", done: done, total: todos.count)
    }
}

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
    /// Another model in the model picker. In a session without turns it reopens the
    /// session with it; otherwise it starts a new session (5.17).
    case chooseModel(String, newSession: Bool)
    /// "Manage models".
    case manageModels
    /// The plan strip: open the inspector on Plan.
    case openPlan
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
