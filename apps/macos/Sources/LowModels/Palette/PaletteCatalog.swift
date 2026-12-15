import Foundation
import LowProtocol

// What the command palette (ui-spec 6.6) searches: sessions, actions, slash commands,
// projects and single settings, as one value the app builds when the palette opens.

/// What an action needs before it can run. An action that cannot run now is left out of the
/// palette, as 5.1 says of actions that cannot apply.
public enum PaletteNeed: Hashable, Sendable {
    case nothing
    /// A session on screen.
    case session
    /// A turn running in the session on screen.
    case turn
    /// The session on screen waiting for an approval.
    case approval
    /// A session other than the one on screen waiting for the user.
    case waiting
}

/// An action the palette lists.
public struct PaletteAction: Identifiable, Hashable, Sendable {
    /// The action's name. Actions of the keyboard map (7.1) use its names; the others are
    /// named in the same style.
    public var id: String
    public var title: String
    /// The name of its icon in the token file (3.9).
    public var icon: String
    /// The slash command that does the same, shown at the right.
    public var command: String?
    /// The action is in the keyboard map, so its chord is shown at the right.
    public var hasShortcut: Bool
    public var needs: PaletteNeed
    /// The palette goes on to a list of choices instead of running it (6.6).
    public var step: PaletteStep?

    public init(
        _ id: String, _ title: String, icon: String, command: String? = nil,
        hasShortcut: Bool = false, needs: PaletteNeed = .nothing, step: PaletteStep? = nil
    ) {
        self.id = id
        self.title = title
        self.icon = icon
        self.command = command
        self.hasShortcut = hasShortcut
        self.needs = needs
        self.step = step
    }
}

/// A list of choices an action continues with; the chip in the input names it.
public enum PaletteStep: String, CaseIterable, Hashable, Sendable {
    case model
    case effort
    case mode
    case theme
    case textSize = "text_size"
    case project

    /// The chip's text.
    public var title: String {
        switch self {
        case .model: "Model"
        case .effort: "Effort"
        case .mode: "Mode"
        case .theme: "Theme"
        case .textSize: "Text size"
        case .project: "Project"
        }
    }
}

/// One choice of a step.
public struct PaletteOption: Identifiable, Hashable, Sendable {
    /// What the choice sends: a model as `provider/model`, a mode or effort as the wire
    /// writes it, a theme's name, a text size in percent, a project's id.
    public var value: String
    public var title: String
    public var detail: String?
    /// The value in effect, marked with a check.
    public var isCurrent: Bool

    public var id: String { value }

    public init(_ value: String, _ title: String, detail: String? = nil, isCurrent: Bool = false) {
        self.value = value
        self.title = title
        self.detail = detail
        self.isCurrent = isCurrent
    }
}

/// A single setting the palette finds by its label (6.4); choosing it opens its section
/// with the row highlighted.
public struct PaletteSetting: Identifiable, Hashable, Sendable {
    /// The section in Settings' navigation: "General", "Context".
    public var section: String
    /// The row's label, as 6.4 writes it.
    public var label: String

    public var id: String { section + " › " + label }

    public init(_ section: String, _ label: String) {
        self.section = section
        self.label = label
    }
}

/// A session as the palette and the switcher show it.
public struct PaletteSession: Identifiable, Hashable, Sendable {
    public var id: SessionID
    public var title: String
    public var project: ProjectID
    public var projectName: String
    public var status: SessionStatus
    /// Unix seconds of the last write, for sessions not used since LOW started.
    public var updated: Int

    public init(
        id: SessionID, title: String, project: ProjectID, projectName: String,
        status: SessionStatus = .idle, updated: Int = 0
    ) {
        self.id = id
        self.title = title
        self.project = project
        self.projectName = projectName
        self.status = status
        self.updated = updated
    }
}

/// Everything the palette searches, built when it opens.
public struct PaletteCatalog: Sendable {
    /// Every listed session, in the sidebar's order.
    public var sessions: [PaletteSession]
    /// The projects, in the sidebar's order.
    public var projects: [Project]
    /// The session on screen.
    public var current: SessionID?
    /// Sessions by recent use, the most recent first; it may hold the current one.
    public var recent: [SessionID]
    public var actions: [PaletteAction]
    /// The slash commands (`Hello.commands`). Only those starting with `/` are listed.
    public var commands: [CommandInfo]
    public var settings: [PaletteSetting]
    /// The choices of each step. A step without choices leaves its action out.
    public var options: [PaletteStep: [PaletteOption]]

    public init(
        sessions: [PaletteSession] = [], projects: [Project] = [], current: SessionID? = nil,
        recent: [SessionID] = [], actions: [PaletteAction] = PaletteAction.all,
        commands: [CommandInfo] = [], settings: [PaletteSetting] = PaletteSetting.all,
        options: [PaletteStep: [PaletteOption]] = [:]
    ) {
        self.sessions = sessions
        self.projects = projects
        self.current = current
        self.recent = recent
        self.actions = actions
        self.commands = commands
        self.settings = settings
        self.options = options
    }

    /// The session on screen, if it is listed.
    public var currentSession: PaletteSession? {
        current.flatMap { id in sessions.first { $0.id == id } }
    }

    /// Sessions by recent use: those used since LOW started, the most recent first, then
    /// the others by their last write, newest first (the sidebar's order between equals).
    public var byRecentUse: [PaletteSession] {
        let byID = Dictionary(sessions.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        var seen = Set<SessionID>()
        var out: [PaletteSession] = []
        for id in recent where !seen.contains(id) {
            guard let session = byID[id] else { continue }
            seen.insert(id)
            out.append(session)
        }
        let rest = sessions.enumerated().filter { !seen.contains($0.element.id) }
            .sorted {
                $0.element.updated != $1.element.updated
                    ? $0.element.updated > $1.element.updated : $0.offset < $1.offset
            }
        return out + rest.map(\.element)
    }

    /// Whether an action can run now.
    public func allows(_ action: PaletteAction) -> Bool {
        if let step = action.step, choices(step).isEmpty { return false }
        switch action.needs {
        case .nothing: return true
        case .session: return current != nil
        case .turn: return currentSession?.status.isActive ?? false
        case .approval: return currentSession?.status == .needsApproval
        case .waiting: return sessions.contains { $0.id != current && $0.status.needsUser }
        }
    }

    /// The choices of a step: given ones, else the fixed lists of 5.17 and 6.4.
    public func choices(_ step: PaletteStep) -> [PaletteOption] {
        if let given = options[step] { return given }
        switch step {
        case .mode: return PaletteOption.modes(auto: false)
        case .effort: return PaletteOption.efforts
        case .textSize: return PaletteOption.textSizes
        case .theme: return PaletteOption.themes(PaletteOption.builtinThemes)
        case .project:
            return projects.map { PaletteOption($0.id.rawValue, $0.name, detail: $0.path) }
        case .model: return []
        }
    }
}

extension PaletteOption {
    /// The permission modes, as the mode picker lists them (5.17); Auto only when allowed,
    /// Allow everything last (choosing it asks first, plan-frontier 3.1.3).
    public static func modes(auto: Bool, current: PermissionMode? = nil) -> [PaletteOption] {
        let all: [(PermissionMode, String, String)] = [
            (.plan, "Plan", "Read-only. LOW proposes, you decide."),
            (.ask, "Ask", "Edits and commands ask first."),
            (.acceptEdits, "Accept edits", "Edits inside the project run. Commands still ask."),
            (.auto, "Auto", "Everything runs except high-risk actions."),
            (.allowAll, "Allow everything", ComposerModes.about(.allowAll)),
        ]
        return all.filter { auto || $0.0 != .auto }.map {
            PaletteOption($0.0.rawValue, $0.1, detail: $0.2, isCurrent: $0.0 == current)
        }
    }

    /// The reasoning efforts, as the effort picker lists them (5.17); `default` is the
    /// provider's own.
    public static let efforts: [PaletteOption] = [
        ("default", "Default"), ("off", "Off"), ("low", "Low"), ("medium", "Medium"),
        ("high", "High"), ("xhigh", "Extra high"), ("max", "Max"),
    ].map { PaletteOption($0.0, $0.1) }

    /// The efforts for a session whose model's `reasoning_control` is `control`: Default and
    /// the levels it takes, Default alone when it has no control, all of them when the
    /// host does not say, as the composer's picker (`ComposerEfforts.choices(for:)`).
    public static func efforts(for control: ReasoningControl?) -> [PaletteOption] {
        let taken = ComposerEfforts.choices(for: control) ?? [nil]
        let values = Set(taken.map { $0?.rawValue ?? "default" })
        return efforts.filter { values.contains($0.value) }
    }

    /// The built-in themes, before those of the themes folder (6.4).
    public static let builtinThemes = ["low-dark", "low-light", "high-contrast", "mono"]

    /// Themes by name, the one in effect marked.
    public static func themes(_ names: [String], current: String? = nil) -> [PaletteOption] {
        names.map { PaletteOption($0, $0, isCurrent: $0 == current) }
    }

    /// The six steps of "Text size" (6.4), in percent.
    public static let textSizePercents = [85, 92, 100, 110, 125, 150]

    public static let textSizes: [PaletteOption] = textSizePercents.map {
        PaletteOption(String($0), "\($0) %")
    }
}
