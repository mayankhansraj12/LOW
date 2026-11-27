import Foundation
import LowProtocol

/// How many results each group of the palette shows, and how many sessions the switcher
/// lists (6.6; `[limits]` in the token file, which a test compares with these).
public enum PaletteLimits {
    public static let sessions = 5
    public static let actions = 8
    public static let commands = 5
    public static let projects = 3
    public static let settings = 3
    /// "Recent", with an empty query: the five sessions used before this one.
    public static let recent = 5
    /// The switcher's nine most recently used sessions.
    public static let switcher = 9
}

/// One row of the palette.
public struct PaletteItem: Identifiable, Hashable, Sendable {
    /// What choosing the row does.
    public enum Target: Hashable, Sendable {
        /// Open the session.
        case session(SessionID)
        /// Run an action of the catalog, by its name.
        case action(String)
        /// Run a slash command in the session on screen.
        case command(String)
        /// Start a session in the project.
        case project(ProjectID)
        /// Open the setting's section with its row highlighted.
        case setting(PaletteSetting)
        /// A choice of a step.
        case option(PaletteStep, String)
    }

    /// Unique in the list: the group, then the target.
    public var id: String
    public var target: Target
    public var title: String
    /// The positions of the matched characters in `title`, as `Fuzzy` counts them.
    public var matched: [Int]
    /// Sessions: the project's name (the state follows it). Commands: what it does.
    /// Projects: the folder. Settings: "Settings · Context". Choices: their description.
    public var subtitle: String?
    /// The name of its icon in the token file (3.9).
    public var icon: String
    /// Sessions: the state, said after the project.
    public var status: SessionStatus?
    /// Actions of the keyboard map: the action's name, whose chord is shown at the right.
    public var shortcut: String?
    /// An action's slash command, shown at the right in `code_small`.
    public var command: String?
    /// A choice that is in effect now.
    public var isCurrent: Bool

    public init(
        id: String, target: Target, title: String, matched: [Int] = [], subtitle: String? = nil,
        icon: String, status: SessionStatus? = nil, shortcut: String? = nil,
        command: String? = nil, isCurrent: Bool = false
    ) {
        self.id = id
        self.target = target
        self.title = title
        self.matched = matched
        self.subtitle = subtitle
        self.icon = icon
        self.status = status
        self.shortcut = shortcut
        self.command = command
        self.isCurrent = isCurrent
    }
}

/// A group of rows under a head.
public struct PaletteGroup: Identifiable, Hashable, Sendable {
    public enum Kind: String, CaseIterable, Hashable, Sendable {
        case recent
        case suggested
        case sessions
        case actions
        case commands
        case projects
        case settings
        /// The choices of a step.
        case choices

        public var title: String {
            switch self {
            case .recent: "Recent"
            case .suggested: "Suggested"
            case .sessions: "Sessions"
            case .actions: "Actions"
            case .commands: "Commands"
            case .projects: "Projects"
            case .settings: "Settings"
            case .choices: "Choices"
            }
        }
    }

    public var kind: Kind
    /// The head: the kind's title, or a step's name.
    public var title: String
    public var items: [PaletteItem]

    public var id: Kind { kind }

    public init(_ kind: Kind, title: String? = nil, items: [PaletteItem]) {
        self.kind = kind
        self.title = title ?? kind.title
        self.items = items
    }
}

extension PaletteModel {
    /// The actions "Suggested" offers after a session that needs the user (6.6): New
    /// session, the view switch, Changes, Local models (the model manager) and Settings.
    public static let suggested = [
        "session.new", "view.terminal", "inspector.changes", "app.models", "app.settings",
    ]

    /// The palette's rows for a query (6.6). Empty: "Recent" and "Suggested". Starting with
    /// `>`: actions only; with `/`: commands only. Otherwise sessions, actions, commands,
    /// projects and settings, in that order, each ranked by the fuzzy scorer and cut to its
    /// limit. Empty groups are left out. In a step, its choices.
    public static func results(
        for query: String, in catalog: PaletteCatalog, step: PaletteStep? = nil
    ) -> [PaletteGroup] {
        let q = query.trimmingCharacters(in: .whitespaces)
        if let step {
            let items = ranked(q, catalog.choices(step), limit: nil, by: \.title) {
                option, matched in
                PaletteItem(
                    id: "choices:" + option.value, target: .option(step, option.value),
                    title: option.title, matched: matched, subtitle: option.detail,
                    icon: step.icon, isCurrent: option.isCurrent)
            }
            return nonEmpty([PaletteGroup(.choices, title: step.title, items: items)])
        }
        if q.isEmpty { return opening(catalog) }
        if q.hasPrefix(">") {
            let rest = q.dropFirst().trimmingCharacters(in: .whitespaces)
            return nonEmpty([actions(rest, catalog)])
        }
        if q.hasPrefix("/") { return nonEmpty([commands(q, catalog, slashMode: true)]) }
        return nonEmpty([
            sessions(q, catalog), actions(q, catalog), commands(q, catalog), projects(q, catalog),
            settings(q, catalog),
        ])
    }

    /// The text of the single row shown when nothing matches.
    public static func nothingMatches(_ query: String, step: PaletteStep? = nil) -> String {
        var q = query.trimmingCharacters(in: .whitespaces)
        if step == nil, q.hasPrefix(">") {
            q = q.dropFirst().trimmingCharacters(in: .whitespaces)
        }
        return "Nothing matches '\(q)'"
    }

    // MARK: - Groups

    private static func opening(_ c: PaletteCatalog) -> [PaletteGroup] {
        let recent = c.byRecentUse.filter { $0.id != c.current }.prefix(PaletteLimits.recent)
            .map { session(.recent, $0, matched: []) }
        var suggested: [PaletteItem] = []
        if let waiting = c.sessions.first(where: { $0.id != c.current && $0.status.needsUser }) {
            suggested.append(session(.suggested, waiting, matched: []))
        }
        for id in suggestedActions(c) {
            guard let action = c.actions.first(where: { $0.id == id }) else { continue }
            suggested.append(item(.suggested, action, matched: []))
        }
        return nonEmpty([
            PaletteGroup(.recent, items: recent), PaletteGroup(.suggested, items: suggested),
        ])
    }

    private static func suggestedActions(_ c: PaletteCatalog) -> [String] {
        suggested.filter { id in c.actions.first { $0.id == id }.map(c.allows) ?? false }
    }

    private static func sessions(_ q: String, _ c: PaletteCatalog) -> PaletteGroup {
        PaletteGroup(
            .sessions,
            items: ranked(q, c.sessions, limit: PaletteLimits.sessions, by: displayTitle) {
                session(.sessions, $0, matched: $1)
            })
    }

    private static func actions(_ q: String, _ c: PaletteCatalog) -> PaletteGroup {
        PaletteGroup(
            .actions,
            items: ranked(q, c.actions.filter(c.allows), limit: PaletteLimits.actions, by: \.title)
            {
                item(.actions, $0, matched: $1)
            })
    }

    /// Commands by name. After a leading `/` (`slashMode`) the rest of the query is matched
    /// against the names without their slash, so `/` alone lists them in order; the typed
    /// slash is highlighted with the rest.
    private static func commands(_ q: String, _ c: PaletteCatalog, slashMode: Bool = false)
        -> PaletteGroup
    {
        let listed = c.commands.filter { $0.name.hasPrefix("/") }
        let query = slashMode ? q.dropFirst().trimmingCharacters(in: .whitespaces) : q
        let text: (CommandInfo) -> String = { slashMode ? String($0.name.dropFirst()) : $0.name }
        return PaletteGroup(
            .commands,
            items: ranked(query, listed, limit: PaletteLimits.commands, by: text) {
                command, matched in
                PaletteItem(
                    id: "commands:" + command.name, target: .command(command.name),
                    title: command.name,
                    matched: slashMode ? [0] + matched.map { $0 + 1 } : matched,
                    subtitle: command.about, icon: "terminal")
            })
    }

    private static func projects(_ q: String, _ c: PaletteCatalog) -> PaletteGroup {
        PaletteGroup(
            .projects,
            items: ranked(q, c.projects, limit: PaletteLimits.projects, by: \.name) {
                project, matched in
                PaletteItem(
                    id: "projects:" + project.id.rawValue, target: .project(project.id),
                    title: project.name, matched: matched, subtitle: project.path, icon: "folder")
            })
    }

    private static func settings(_ q: String, _ c: PaletteCatalog) -> PaletteGroup {
        PaletteGroup(
            .settings,
            items: ranked(q, c.settings, limit: PaletteLimits.settings, by: \.label) {
                setting, matched in
                PaletteItem(
                    id: "settings:" + setting.id, target: .setting(setting), title: setting.label,
                    matched: matched, subtitle: "Settings · " + setting.section, icon: "settings")
            })
    }

    // MARK: - Rows

    /// A session's title as the sidebar shows it: "New session" until it has one.
    static func displayTitle(_ session: PaletteSession) -> String {
        session.title.isEmpty ? "New session" : session.title
    }

    private static func session(_ group: PaletteGroup.Kind, _ s: PaletteSession, matched: [Int])
        -> PaletteItem
    {
        PaletteItem(
            id: group.rawValue + ":session:" + s.id.rawValue, target: .session(s.id),
            title: displayTitle(s), matched: matched, subtitle: s.projectName, icon: "chat",
            status: s.status)
    }

    private static func item(_ group: PaletteGroup.Kind, _ a: PaletteAction, matched: [Int])
        -> PaletteItem
    {
        PaletteItem(
            id: group.rawValue + ":action:" + a.id, target: .action(a.id), title: a.title,
            matched: matched, icon: a.icon, shortcut: a.hasShortcut ? a.id : nil,
            command: a.command)
    }

    private static func ranked<T>(
        _ q: String, _ candidates: [T], limit: Int?, by text: (T) -> String,
        _ make: (T, [Int]) -> PaletteItem
    ) -> [PaletteItem] {
        let ranked = Fuzzy.rank(q, candidates, by: text)
        return ranked.prefix(limit ?? ranked.count).map { make($0.item, $0.match.positions) }
    }

    private static func nonEmpty(_ groups: [PaletteGroup]) -> [PaletteGroup] {
        groups.filter { !$0.items.isEmpty }
    }
}

extension PaletteStep {
    /// The icon of the step's choices.
    public var icon: String {
        switch self {
        case .model: "chip"
        case .effort: "thought"
        case .mode: "shield"
        case .theme: "contrast"
        case .textSize: "eye"
        case .project: "folder"
        }
    }
}
