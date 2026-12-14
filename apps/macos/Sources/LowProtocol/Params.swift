import Foundation

// Params and results of the project and session methods.

public struct ProjectList: Codable, Hashable, Sendable {
    public var projects: [Project]
    public init(projects: [Project]) { self.projects = projects }
}

public struct PathParams: Codable, Hashable, Sendable {
    public var path: String
    public init(path: String) { self.path = path }
}

public struct ProjectRef: Codable, Hashable, Sendable {
    public var id: ProjectID
    public init(id: ProjectID) { self.id = id }
}

/// `{project}`: the project a request is about (`permissions.*`).
public struct ProjectParam: Codable, Hashable, Sendable {
    public var project: ProjectID
    public init(project: ProjectID) { self.project = project }
}

/// `projects.update`: fields left out stay as they are.
public struct ProjectUpdate: Codable, Hashable, Sendable {
    public var id: ProjectID
    public var name: String?
    public var pinned: Bool?
    public var trusted: Bool?
    /// "Locate…": the folder the project lives in now. Its id, sessions, pin and trust stay.
    public var path: String?
    /// "Work here" in a very broad folder (`Project.broad`): remembered, so a new chat
    /// there asks no more.
    public var workHere: Bool?

    public init(
        id: ProjectID, name: String? = nil, pinned: Bool? = nil, trusted: Bool? = nil,
        path: String? = nil, workHere: Bool? = nil
    ) {
        self.id = id
        self.name = name
        self.pinned = pinned
        self.trusted = trusted
        self.path = path
        self.workHere = workHere
    }

    enum CodingKeys: String, CodingKey {
        case id, name, pinned, trusted, path
        case workHere = "work_here"
    }
}

public struct SessionsQuery: Codable, Hashable, Sendable {
    public var project: ProjectID
    /// List archived sessions instead of the others. `nil`: false.
    public var archived: Bool?

    public init(project: ProjectID, archived: Bool? = nil) {
        self.project = project
        self.archived = archived
    }
}

public struct SessionList: Codable, Hashable, Sendable {
    public var sessions: [SessionRow]
    public init(sessions: [SessionRow]) { self.sessions = sessions }
}

public struct SessionRename: Codable, Hashable, Sendable {
    public var project: ProjectID
    public var id: SessionID
    public var title: String

    public init(project: ProjectID, id: SessionID, title: String) {
        self.project = project
        self.id = id
        self.title = title
    }
}

public struct SessionArchive: Codable, Hashable, Sendable {
    public var project: ProjectID
    public var id: SessionID
    public var archived: Bool

    public init(project: ProjectID, id: SessionID, archived: Bool) {
        self.project = project
        self.id = id
        self.archived = archived
    }
}

public struct SessionOpened: Codable, Hashable, Sendable {
    public var id: SessionID
    public var project: ProjectID
    /// `provider/model`.
    public var model: String

    public init(id: SessionID, project: ProjectID, model: String) {
        self.id = id
        self.project = project
        self.model = model
    }
}

public struct SessionRef: Codable, Hashable, Sendable {
    public var id: SessionID
    public init(id: SessionID) { self.id = id }
}

public struct AttachParams: Codable, Hashable, Sendable {
    public var id: SessionID
    /// How many of the latest cells to return (200; 100 in low-memory mode).
    public var window: Int

    public init(id: SessionID, window: Int) {
        self.id = id
        self.window = window
    }
}

/// `session.agent_attach`: a sub-agent of the session `id`, by its `task` call, and how
/// many of its latest cells to return.
public struct AgentAttachParams: Codable, Hashable, Sendable {
    /// The parent session.
    public var id: SessionID
    public var call: String
    /// As `session.attach`'s (200; 100 in low-memory mode).
    public var window: Int

    public init(id: SessionID, call: String, window: Int) {
        self.id = id
        self.call = call
        self.window = window
    }
}

/// `session.process_output`: some of a background command's output.
public struct ProcessOutputQuery: Codable, Hashable, Sendable {
    public var id: SessionID
    /// The command's id (`b1`).
    public var proc: String
    /// Read the bytes before this offset of its log; `nil`: up to the end.
    public var before: Int?
    /// At most this many bytes, up to 64 KB (also when `nil`).
    public var limit: Int?

    public init(id: SessionID, proc: String, before: Int? = nil, limit: Int? = nil) {
        self.id = id
        self.proc = proc
        self.before = before
        self.limit = limit
    }
}

/// `session.visible`: whether an attached session is shown or parked.
public struct SessionVisibleParams: Codable, Hashable, Sendable {
    public var id: SessionID
    public var visible: Bool

    public init(id: SessionID, visible: Bool) {
        self.id = id
        self.visible = visible
    }
}

/// `session.cells`: the cells below `before`, at most `limit`, ascending.
public struct CellsQuery: Codable, Hashable, Sendable {
    public var id: SessionID
    public var before: Int
    public var limit: Int

    public init(id: SessionID, before: Int, limit: Int) {
        self.id = id
        self.before = before
        self.limit = limit
    }
}

public struct CellList: Codable, Hashable, Sendable {
    public var cells: [Cell]
    public init(cells: [Cell]) { self.cells = cells }
}

public struct CellRef: Codable, Hashable, Sendable {
    public var id: SessionID
    public var index: Int

    public init(id: SessionID, index: Int) {
        self.id = id
        self.index = index
    }
}

public struct CellText: Codable, Hashable, Sendable {
    public var text: String
    public init(text: String) { self.text = text }
}

public struct SendParams: Codable, Hashable, Sendable {
    public var id: SessionID
    public var text: String
    /// Images as files on this computer: the host reads each and checks it is a PNG or
    /// JPEG of at most 5 MB. A pasted image is written to `<cache>/paste/` first.
    public var images: [ImageRef]
    /// Files staged with `attach.stage`, in the tray's order, each in the form chosen.
    public var files: [FileSend]

    public init(
        id: SessionID, text: String, images: [ImageRef] = [], files: [FileSend] = []
    ) {
        self.id = id
        self.text = text
        self.images = images
        self.files = files
    }

    enum CodingKeys: String, CodingKey {
        case id
        case text
        case images
        case files
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(SessionID.self, forKey: .id)
        text = try c.decode(String.self, forKey: .text)
        images = try c.decodeIfPresent([ImageRef].self, forKey: .images) ?? []
        files = try c.decodeIfPresent([FileSend].self, forKey: .files) ?? []
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(text, forKey: .text)
        if !images.isEmpty { try c.encode(images, forKey: .images) }
        if !files.isEmpty { try c.encode(files, forKey: .files) }
    }
}

/// An image file for `session.send`.
public struct ImageRef: Codable, Hashable, Sendable {
    public var path: String

    public init(path: String) { self.path = path }
}

/// `sessions.fork`: copy a saved session up to an item (the whole of it without `at`).
public struct ForkParams: Codable, Hashable, Sendable {
    public var project: ProjectID
    public var id: SessionID
    public var at: ItemID?

    public init(project: ProjectID, id: SessionID, at: ItemID? = nil) {
        self.project = project
        self.id = id
        self.at = at
    }
}

/// `profiles.list`: the one built-in (`low`), then the user's own. The app offers no
/// choice of them; it is kept for compatibility.
public struct ProfileList: Codable, Hashable, Sendable {
    public var profiles: [ProfileInfo]
    /// `[profiles] default`.
    public var `default`: String

    public init(profiles: [ProfileInfo], default: String = "low") {
        self.profiles = profiles
        self.default = `default`
    }
}

/// `skills.list`: without a project, only the user's skills.
public struct SkillsQuery: Codable, Hashable, Sendable {
    public var project: ProjectID?

    public init(project: ProjectID? = nil) { self.project = project }
}

public struct SkillList: Codable, Hashable, Sendable {
    public var skills: [SkillInfo]

    public init(skills: [SkillInfo]) { self.skills = skills }
}

/// `complete.refs`: `query` is what follows the `#`.
public struct RefsQuery: Codable, Hashable, Sendable {
    public var id: SessionID
    public var query: String
    public var limit: Int

    public init(id: SessionID, query: String, limit: Int = 20) {
        self.id = id
        self.query = query
        self.limit = limit
    }
}

public struct RefList: Codable, Hashable, Sendable {
    public var refs: [RefItem]

    public init(refs: [RefItem]) { self.refs = refs }
}

public enum RefKind: String, WireEnum {
    case turn
    case call
    /// An attached file, `#6.f1`; its `title` is the file's name.
    case file
    case unknown
}

/// A turn or a tool call to cite with `#`.
public struct RefItem: Codable, Hashable, Sendable, Identifiable {
    /// `#6` or `#6.3`.
    public var handle: String
    public var kind: RefKind
    /// The turn's message or the call's title, on one line.
    public var title: String
    /// The cell it is.
    public var cell: Int

    public var id: String { handle }

    public init(handle: String, kind: RefKind, title: String, cell: Int) {
        self.handle = handle
        self.kind = kind
        self.title = title
        self.cell = cell
    }
}

/// What `session.send` did. Everything but `sent` is for the app to carry out.
public enum SendAction: String, WireEnum {
    /// Sent to the engine: a message (queued while a turn runs) or a command it runs.
    case sent
    case help
    case theme
    case toggleThinking = "toggle_thinking"
    case rewind
    case note
    case quit
    /// `/tui` or `/gui`: switch between the rich and the terminal view.
    case switchUi = "switch_ui"
    /// `/usage`: open the Usage screen; `arg` is the range, or `session`.
    case usage
    /// `/skills`: show the skills the session offers (Settings › Skills).
    case skills
    /// `/fork`: fork the session from its last message and open the fork.
    case fork
    /// `/settings` or `/config`: open Settings; `arg` is what was typed after it (a
    /// section's name, or words to search for).
    case settings
    /// `/models`: open the model manager; `arg` is the view (`discover`, `activity`).
    case models
    /// `/agents`: show the session's sub-agents (the inspector's Agents tab).
    case agents
    case unknown
}

public struct SendResult: Codable, Hashable, Sendable {
    public var action: SendAction
    /// `theme`: the name (`nil`: open the picker). `rewind`: the number of turns.
    /// `note`: the text to show.
    public var arg: String?

    public init(action: SendAction, arg: String? = nil) {
        self.action = action
        self.arg = arg
    }
}

public struct OpParams: Codable, Hashable, Sendable {
    public var id: SessionID
    public var op: Op

    public init(id: SessionID, op: Op) {
        self.id = id
        self.op = op
    }
}

public struct DiffQuery: Codable, Hashable, Sendable {
    public var id: SessionID
    public var path: String

    public init(id: SessionID, path: String) {
        self.id = id
        self.path = path
    }
}

public struct Diff: Codable, Hashable, Sendable {
    public var path: String
    public var lines: [DiffLine]
    /// The file's content the lines were made from: what `Op.revertHunks` names. Empty from
    /// an older host.
    public var rev: String

    public init(path: String, lines: [DiffLine], rev: String = "") {
        self.path = path
        self.lines = lines
        self.rev = rev
    }

    enum CodingKeys: String, CodingKey {
        case path, lines, rev
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        path = try c.decode(String.self, forKey: .path)
        lines = try c.decode([DiffLine].self, forKey: .lines)
        rev = try c.decodeIfPresent(String.self, forKey: .rev) ?? ""
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(path, forKey: .path)
        try c.encode(lines, forKey: .lines)
        if !rev.isEmpty { try c.encode(rev, forKey: .rev) }
    }
}

public struct FilesQuery: Codable, Hashable, Sendable {
    public var id: SessionID
    /// What follows the `@`.
    public var query: String
    public var limit: Int

    public init(id: SessionID, query: String, limit: Int = 20) {
        self.id = id
        self.query = query
        self.limit = limit
    }
}

public struct FileList: Codable, Hashable, Sendable {
    public var items: [FileItem]
    public init(items: [FileItem]) { self.items = items }
}

public struct FileItem: Codable, Hashable, Sendable {
    /// Relative to the project, with `/` separators.
    public var path: String
    public var dir: Bool

    public init(path: String, dir: Bool = false) {
        self.path = path
        self.dir = dir
    }
}
