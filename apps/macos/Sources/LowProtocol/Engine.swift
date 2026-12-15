import Foundation

// Types the host passes through from the engine (`low-types`) unchanged. Their JSON is
// what serde writes for them, including the `{"type": ..., "data": ...}` enums and the
// two places that write `null` (`OpenSession.new` without a model, `Op.setReasoning(nil)`).

public enum PermissionMode: String, WireEnum {
    /// Read-only: edits and commands are refused with an explanation.
    case plan
    /// Edits and commands ask first (the default).
    case ask
    /// Edits inside the project are allowed; commands still ask.
    case acceptEdits = "accept-edits"
    /// Everything but high-risk actions; only when `Hello.autoAllowed`.
    case auto
    /// "Allow everything": runs without asking, except what still stops or asks
    /// (ui-spec 6.15). Only after the project's confirmation
    /// (`permissions.allow_all_info`); never a default, never in the Shift+Tab cycle.
    case allowAll = "allow-all"
    case unknown

    /// Every mode, in ladder order: Plan · Ask · Accept edits · Auto · Allow everything.
    public static let ladder: [PermissionMode] = [.plan, .ask, .acceptEdits, .auto, .allowAll]
}

/// What an approval may grant: the choices of its card (plan 3.1.2).
public enum ApprovalScope: String, WireEnum {
    /// This call only: `Decision.allowOnce`.
    case once
    /// The request's `rules` for this session: `Decision.allowSession`.
    case rule
    /// Every call of the tool for this session: `Decision.allowTool`.
    case tool
    /// The request's `rules`, saved to the project's `.low/settings.toml`:
    /// `Decision.allowProject`.
    case project
    case unknown
}

public enum ReasoningLevel: String, WireEnum {
    case off
    case low
    case medium
    case high
    case xhigh
    case max
    case unknown
}

/// How far a session's model lets its reasoning be set: what the effort picker offers.
public struct ReasoningControl: Codable, Hashable, Sendable {
    /// `false`: setting the effort changes nothing for this model; hide the picker.
    public var adjustable: Bool
    /// The levels the model accepts, lowest first; empty when not adjustable.
    public var levels: [ReasoningLevel]

    public init(adjustable: Bool, levels: [ReasoningLevel] = []) {
        self.adjustable = adjustable
        self.levels = levels
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        adjustable = try c.decode(Bool.self, forKey: .adjustable)
        levels = try c.decodeIfPresent([ReasoningLevel].self, forKey: .levels) ?? []
    }

    enum CodingKeys: String, CodingKey {
        case adjustable
        case levels
    }
}

public enum ToolKind: String, WireEnum {
    case readOnly = "read_only"
    case edit
    case execute
    case network
    case meta
    /// A tool from an MCP server (`mcp <server>:<tool>`).
    case mcp
    case unknown
}

public enum PreviewKind: String, WireEnum {
    case diff
    case command
    case text
    case unknown
}

public enum Level: String, WireEnum {
    case info
    case warn
    case error
    case unknown
}

/// What a session is doing, for the sidebar's status dots.
public enum SessionStatus: String, WireEnum {
    case idle
    /// Resolving the model or starting a local server.
    case starting
    case running
    case needsApproval = "needs_approval"
    case asked
    /// The last turn ended with an error.
    case failed
    /// A turn finished while the session was not on screen (until `session.seen`).
    case finished
    /// Waiting for a local model another session's turn holds.
    case queued
    case unknown

    public var needsUser: Bool { self == .needsApproval || self == .asked }
    public var isActive: Bool {
        [.starting, .running, .needsApproval, .asked, .queued].contains(self)
    }
}

public enum TodoStatus: String, WireEnum {
    case pending
    case inProgress = "in_progress"
    case done
    case unknown
}

/// `provider/model`, as an object.
public struct ModelRef: Codable, Hashable, Sendable, CustomStringConvertible {
    public var provider: String
    public var model: String

    public init(provider: String, model: String) {
        self.provider = provider
        self.model = model
    }

    /// Split `provider/model` at the first `/`.
    public init?(_ text: String) {
        guard let slash = text.firstIndex(of: "/"), slash != text.startIndex,
            text.index(after: slash) != text.endIndex
        else { return nil }
        provider = String(text[..<slash])
        model = String(text[text.index(after: slash)...])
    }

    public var description: String { "\(provider)/\(model)" }
}

/// What kind of very broad folder a project is (`Project.broad`), for the words of the
/// question asked before a chat works there.
public enum BroadFolder: String, Codable, Hashable, Sendable {
    /// The user's home folder: "This is your home folder."
    case home
    /// `/`, `/Users`, the top-level Desktop, Documents or Downloads: "This is a very broad
    /// folder."
    case wide
}

public struct Project: Codable, Hashable, Sendable, Identifiable {
    public var id: ProjectID
    public var path: String
    public var name: String
    /// Unix seconds.
    public var lastOpened: Int
    public var pinned: Bool
    public var trusted: Bool
    /// Nobody has said whether to trust the folder, and it has settings or commands of its
    /// own: ask before its first session opens. Left out on the wire when false.
    public var trustPending: Bool
    /// The folder is not there any more: its sessions show the folder-missing banner.
    /// Left out on the wire when false.
    public var missing: Bool
    /// A scratch folder (`projects.scratch`) for a session without a project: listed under
    /// "No project". Left out on the wire when false.
    public var scratch: Bool
    /// A very broad folder (the home folder, `/`, the top-level Desktop) where the user has
    /// not chosen "Work here": a new chat there asks first. Left out on the wire otherwise.
    public var broad: BroadFolder?

    public init(
        id: ProjectID, path: String, name: String, lastOpened: Int, pinned: Bool = false,
        trusted: Bool = false, trustPending: Bool = false, missing: Bool = false,
        scratch: Bool = false, broad: BroadFolder? = nil
    ) {
        self.id = id
        self.path = path
        self.name = name
        self.lastOpened = lastOpened
        self.pinned = pinned
        self.trusted = trusted
        self.trustPending = trustPending
        self.missing = missing
        self.scratch = scratch
        self.broad = broad
    }

    enum CodingKeys: String, CodingKey {
        case id
        case path
        case name
        case lastOpened = "last_opened"
        case pinned
        case trusted
        case trustPending = "trust_pending"
        case missing
        case scratch
        case broad
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(ProjectID.self, forKey: .id)
        path = try c.decode(String.self, forKey: .path)
        name = try c.decode(String.self, forKey: .name)
        lastOpened = try c.decode(Int.self, forKey: .lastOpened)
        pinned = try c.decodeIfPresent(Bool.self, forKey: .pinned) ?? false
        trusted = try c.decodeIfPresent(Bool.self, forKey: .trusted) ?? false
        trustPending = try c.decodeIfPresent(Bool.self, forKey: .trustPending) ?? false
        missing = try c.decodeIfPresent(Bool.self, forKey: .missing) ?? false
        scratch = try c.decodeIfPresent(Bool.self, forKey: .scratch) ?? false
        broad = try? c.decodeIfPresent(BroadFolder.self, forKey: .broad)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(path, forKey: .path)
        try c.encode(name, forKey: .name)
        try c.encode(lastOpened, forKey: .lastOpened)
        try c.encode(pinned, forKey: .pinned)
        try c.encode(trusted, forKey: .trusted)
        if trustPending { try c.encode(true, forKey: .trustPending) }
        if missing { try c.encode(true, forKey: .missing) }
        if scratch { try c.encode(true, forKey: .scratch) }
        try c.encodeIfPresent(broad, forKey: .broad)
    }
}

/// A saved session as the sidebar lists it.
public struct SessionRow: Codable, Hashable, Sendable, Identifiable {
    public var id: SessionID
    public var title: String
    /// `provider/model`.
    public var model: String
    /// Messages the user sent.
    public var turns: Int
    /// Unix seconds of the last write.
    public var updated: Int
    public var costUsd: Double
    public var status: SessionStatus
    /// A few words about what an open session is doing (from `app.event` `status`).
    public var detail: String?
    /// The profile it ran with; `nil` for the built-in and older logs.
    public var profile: String?
    /// The session it was forked from (`sessions.fork`).
    public var forkedFrom: SessionID?

    public init(
        id: SessionID, title: String, model: String, turns: Int, updated: Int,
        costUsd: Double = 0, status: SessionStatus = .idle, profile: String? = nil,
        forkedFrom: SessionID? = nil
    ) {
        self.id = id
        self.title = title
        self.model = model
        self.turns = turns
        self.updated = updated
        self.costUsd = costUsd
        self.status = status
        self.profile = profile
        self.forkedFrom = forkedFrom
    }

    enum CodingKeys: String, CodingKey {
        case id
        case title
        case model
        case turns
        case updated
        case costUsd = "cost_usd"
        case status
        case detail
        case profile
        case forkedFrom = "forked_from"
    }
}

/// Where the context window's tokens go.
public struct Categories: Codable, Hashable, Sendable {
    public var system = 0
    public var tools = 0
    public var memory = 0
    public var pins = 0
    public var user = 0
    public var assistant = 0
    public var thinking = 0
    public var toolResults = 0
    public var images = 0
    /// Attached files ("Attached files"); `nil` when none.
    public var files: Int?

    public init() {}

    public var total: Int {
        system + tools + memory + pins + user + assistant + thinking + toolResults + images
            + (files ?? 0)
    }

    enum CodingKeys: String, CodingKey {
        case system
        case tools
        case memory
        case pins
        case user
        case assistant
        case thinking
        case toolResults = "tool_results"
        case images
        case files
    }
}

public struct ContextMeter: Codable, Hashable, Sendable {
    /// The effective window: the server's context locally, the capped model window otherwise.
    public var window = 0
    public var used = 0
    public var reservedOutput = 0
    public var free = 0
    public var by = Categories()
    /// Tokens the next request will read from cache.
    public var cachedPrefix = 0
    /// Measured or assumed prompt-reading speed.
    public var readTps = 0.0
    /// Seconds to read the whole context again (what a compaction costs locally).
    public var fullRereadSecs = 0.0
    public var warnAt = 0
    public var compactAt = 0
    public var epoch = 0
    /// Bytes the epoch's attached files add to each request; `nil` when none.
    public var filesBytes: Int?

    public init() {}

    public var percent: Double { window == 0 ? 0 : Double(used) * 100 / Double(window) }

    enum CodingKeys: String, CodingKey {
        case window
        case used
        case reservedOutput = "reserved_output"
        case free
        case by
        case cachedPrefix = "cached_prefix"
        case readTps = "read_tps"
        case fullRereadSecs = "full_reread_secs"
        case warnAt = "warn_at"
        case compactAt = "compact_at"
        case epoch
        case filesBytes = "files_bytes"
    }
}

public struct Usage: Codable, Hashable, Sendable {
    /// Prompt tokens read fresh (neither from a cache nor written to one).
    public var input = 0
    public var cacheRead = 0
    /// Prompt tokens written to the provider's cache.
    public var cacheWrite = 0
    public var output = 0
    /// The part of `output` spent reasoning.
    public var reasoning: Int?
    /// The part of `cacheWrite` written with the longer lifetime (Anthropic 1 h, OpenAI 12 h).
    public var cacheWriteLong: Int?
    /// `false`: the route does not report cache writes, so a `cacheWrite` of 0 is unknown
    /// ("—"). `nil`: reported, as before.
    public var cacheWriteReported: Bool?
    /// Web searches the provider ran itself; `nil` when none.
    public var webSearches: Int?

    public init() {}

    enum CodingKeys: String, CodingKey {
        case input
        case cacheRead = "cache_read"
        case cacheWrite = "cache_write"
        case output
        case reasoning
        case cacheWriteLong = "cache_write_long"
        case cacheWriteReported = "cache_write_reported"
        case webSearches = "web_searches"
    }
}

/// Server-side timings of one request.
public struct Timings: Codable, Hashable, Sendable {
    public var promptN = 0
    public var promptMs = 0.0
    public var predictedN = 0
    public var predictedMs = 0.0
    public var cacheN = 0
    public var ttftMs: Double?

    public init() {}

    enum CodingKeys: String, CodingKey {
        case promptN = "prompt_n"
        case promptMs = "prompt_ms"
        case predictedN = "predicted_n"
        case predictedMs = "predicted_ms"
        case cacheN = "cache_n"
        case ttftMs = "ttft_ms"
    }
}

/// Totals for one user turn.
public struct TurnStats: Codable, Hashable, Sendable {
    public var usage = Usage()
    public var timings: Timings?
    public var readMs = 0.0
    public var genMs = 0.0
    public var wallMs = 0
    public var toolMs = 0
    public var requests = 0
    public var costUsd: Double?
    /// Metered requests that had no price; `nil` when none.
    public var unpriced: Int?
    /// The share of the turn's prompt tokens read from the provider's cache, in whole
    /// percent rounded down ("97 % cached"); `nil` when nothing was read.
    public var cachedPct: Int?

    public init() {}

    enum CodingKeys: String, CodingKey {
        case usage
        case timings
        case readMs = "read_ms"
        case genMs = "gen_ms"
        case wallMs = "wall_ms"
        case toolMs = "tool_ms"
        case requests
        case costUsd = "cost_usd"
        case unpriced
        case cachedPct = "cached_pct"
    }
}

public struct SessionStats: Codable, Hashable, Sendable {
    public var turns = 0
    public var requests = 0
    public var usage = Usage()
    public var readMs = 0.0
    public var genMs = 0.0
    public var toolMs = 0
    public var costUsd = 0.0
    /// Metered requests that had no price; `nil` when none.
    public var unpriced: Int?
    public var lastReadTps: Double?
    public var lastGenTps: Double?

    public init() {}

    enum CodingKeys: String, CodingKey {
        case turns
        case requests
        case usage
        case readMs = "read_ms"
        case genMs = "gen_ms"
        case toolMs = "tool_ms"
        case costUsd = "cost_usd"
        case unpriced
        case lastReadTps = "last_read_tps"
        case lastGenTps = "last_gen_tps"
    }
}

/// A local model reading the prompt.
public struct ReadProgressInfo: Codable, Hashable, Sendable {
    public var processed = 0
    public var total = 0
    public var cached = 0
    public var tokPerS = 0.0

    public init() {}

    enum CodingKeys: String, CodingKey {
        case processed
        case total
        case cached
        case tokPerS = "tok_per_s"
    }
}

/// The local server behind a session.
public struct ServerStatus: Codable, Hashable, Sendable {
    public var model: String
    public var port: Int
    public var ctx: Int
    public var ready: Bool

    public init(model: String, port: Int, ctx: Int, ready: Bool) {
        self.model = model
        self.port = port
        self.ctx = ctx
        self.ready = ready
    }
}

/// One line about a finished tool call.
public struct ToolSummary: Codable, Hashable, Sendable {
    public var ok: Bool
    /// e.g. `read src/lib.rs:1-150`.
    public var title: String
    /// e.g. `212 lines, 60 shown`.
    public var detail: String?
    /// Tokens the result added to the context.
    public var tokens: Int
    public var elapsedMs: Int
    /// Where the full output was saved when it was capped.
    public var spilled: String?
    /// Allow everything let the call through where the default mode would have asked: the
    /// row says "allowed by mode", quietly. Left out on the wire when false.
    public var allowedByMode: Bool
    /// The user's own `!command`: a failure of it opens its card (the failure rule). Left
    /// out on the wire when false.
    public var byUser: Bool

    public init(
        ok: Bool, title: String, detail: String? = nil, tokens: Int = 0, elapsedMs: Int = 0,
        spilled: String? = nil, allowedByMode: Bool = false, byUser: Bool = false
    ) {
        self.ok = ok
        self.title = title
        self.detail = detail
        self.tokens = tokens
        self.elapsedMs = elapsedMs
        self.spilled = spilled
        self.allowedByMode = allowedByMode
        self.byUser = byUser
    }

    enum CodingKeys: String, CodingKey {
        case ok
        case title
        case detail
        case tokens
        case elapsedMs = "elapsed_ms"
        case spilled
        case allowedByMode = "allowed_by_mode"
        case byUser = "by_user"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        ok = try c.decode(Bool.self, forKey: .ok)
        title = try c.decode(String.self, forKey: .title)
        detail = try c.decodeIfPresent(String.self, forKey: .detail)
        tokens = try c.decode(Int.self, forKey: .tokens)
        elapsedMs = try c.decode(Int.self, forKey: .elapsedMs)
        spilled = try c.decodeIfPresent(String.self, forKey: .spilled)
        allowedByMode = try c.decodeIfPresent(Bool.self, forKey: .allowedByMode) ?? false
        byUser = try c.decodeIfPresent(Bool.self, forKey: .byUser) ?? false
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(ok, forKey: .ok)
        try c.encode(title, forKey: .title)
        try c.encodeIfPresent(detail, forKey: .detail)
        try c.encode(tokens, forKey: .tokens)
        try c.encode(elapsedMs, forKey: .elapsedMs)
        try c.encodeIfPresent(spilled, forKey: .spilled)
        if allowedByMode { try c.encode(true, forKey: .allowedByMode) }
        if byUser { try c.encode(true, forKey: .byUser) }
    }
}

public struct Todo: Codable, Hashable, Sendable {
    /// The item's own number in the session, from 1, kept while its text is kept, so a row
    /// can be followed across changes. 0: not given one yet (an item the user adds with
    /// `Op.editTodos`, or a list from an older engine). Left out when 0.
    public var id: Int
    public var text: String
    public var status: TodoStatus

    public init(id: Int = 0, text: String, status: TodoStatus) {
        self.id = id
        self.text = text
        self.status = status
    }

    enum CodingKeys: String, CodingKey {
        case id, text, status
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decodeIfPresent(Int.self, forKey: .id) ?? 0
        text = try c.decode(String.self, forKey: .text)
        status = try c.decode(TodoStatus.self, forKey: .status)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        if id != 0 { try c.encode(id, forKey: .id) }
        try c.encode(text, forKey: .text)
        try c.encode(status, forKey: .status)
    }
}

/// A note the user pinned (`Command.pin`): it stays in front of the model for the rest of
/// the session, across compactions. Numbered from 1 in the order pinned; `Command.unpin`
/// takes the number, and the pins after it move up one. (Proposed: UI spec 11.4, D7.)
public struct Pin: Codable, Hashable, Sendable, Identifiable {
    public var id: Int
    public var text: String

    public init(id: Int, text: String) {
        self.id = id
        self.text = text
    }
}

/// A message sent while a turn ran, waiting for the engine to take it when the turn ends.
/// (Proposed: UI spec 11.4, D9.)
public struct QueuedMessage: Codable, Hashable, Sendable, Identifiable {
    /// The same for as long as it waits.
    public var id: Int
    public var text: String

    public init(id: Int, text: String) {
        self.id = id
        self.text = text
    }
}

// MARK: - Tagged unions with the engine's shapes

/// The keys of `{"type": ..., "data": ...}`.
enum TypeData: String, CodingKey {
    case type
    case data
}

/// `session.open` params: `{"new":{"project":..,"model":null}}` or
/// `{"resume":{"project":..,"id":..}}`.
public enum OpenSession: Codable, Hashable, Sendable {
    /// A new session, with the default model unless one is named, and the default
    /// profile (`[profiles] default`) unless one is named (the app names none).
    case new(project: ProjectID, model: String? = nil, profile: String? = nil)
    case resume(project: ProjectID, id: SessionID)

    public var project: ProjectID {
        switch self {
        case .new(let p, _, _), .resume(let p, _): p
        }
    }

    enum Keys: String, CodingKey {
        case new
        case resume
    }

    enum Fields: String, CodingKey {
        case project
        case model
        case profile
        case id
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        if c.contains(.new) {
            let f = try c.nestedContainer(keyedBy: Fields.self, forKey: .new)
            self = .new(
                project: try f.decode(ProjectID.self, forKey: .project),
                model: try f.decodeIfPresent(String.self, forKey: .model),
                profile: try f.decodeIfPresent(String.self, forKey: .profile))
        } else {
            let f = try c.nestedContainer(keyedBy: Fields.self, forKey: .resume)
            self = .resume(
                project: try f.decode(ProjectID.self, forKey: .project),
                id: try f.decode(SessionID.self, forKey: .id))
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .new(let project, let model, let profile):
            var f = c.nestedContainer(keyedBy: Fields.self, forKey: .new)
            try f.encode(project, forKey: .project)
            // serde writes `null` here.
            try f.encode(model, forKey: .model)
            try f.encodeIfPresent(profile, forKey: .profile)
        case .resume(let project, let id):
            var f = c.nestedContainer(keyedBy: Fields.self, forKey: .resume)
            try f.encode(project, forKey: .project)
            try f.encode(id, forKey: .id)
        }
    }
}

/// The answer to an approval.
public enum Decision: Codable, Hashable, Sendable {
    case allowOnce
    /// Allow matching calls for the rest of the session.
    case allowSession
    /// Save an allow rule in the project's settings.
    case allowProject
    /// Allow every call of the request's tool for the rest of the session; only when the
    /// request's `scopes` has `tool`.
    case allowTool
    case deny(feedback: String? = nil)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: TypeData.self)
        let type = try c.decode(String.self, forKey: .type)
        switch type {
        case "allow_once": self = .allowOnce
        case "allow_session": self = .allowSession
        case "allow_project": self = .allowProject
        case "allow_tool": self = .allowTool
        case "deny":
            let d = try c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            self = .deny(feedback: try d.decodeIfPresent(String.self, forKey: AnyKey("feedback")))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type, in: c, debugDescription: "unknown decision `\(type)`")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: TypeData.self)
        switch self {
        case .allowOnce: try c.encode("allow_once", forKey: .type)
        case .allowSession: try c.encode("allow_session", forKey: .type)
        case .allowProject: try c.encode("allow_project", forKey: .type)
        case .allowTool: try c.encode("allow_tool", forKey: .type)
        case .deny(let feedback):
            try c.encode("deny", forKey: .type)
            var d = c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try d.encodeIfPresent(feedback, forKey: AnyKey("feedback"))
        }
    }
}

/// Engine commands, sent as `Op.command`.
public enum Command: Codable, Hashable, Sendable {
    case compact
    case clear
    case pin(text: String)
    case unpin(id: Int)
    case memoryReload
    /// Append a line to the project's `LOW.md` (the `# note` shortcut).
    case remember(text: String)
    case contextReport
    case stats
    /// `/usage` as a text report: `day`, `week`, `month`, `all` or `session`.
    case usage(range: String)
    /// The composer's `!command`: run it as the model's `bash` tool runs, with the same
    /// permission check, shown as a tool call. With `addToContext` its output goes to the
    /// model with the next message; without, only the user sees it.
    case runShell(command: String, addToContext: Bool = false)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: TypeData.self)
        let type = try c.decode(String.self, forKey: .type)
        func data() throws -> KeyedDecodingContainer<AnyKey> {
            try c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch type {
        case "compact": self = .compact
        case "clear": self = .clear
        case "pin": self = .pin(text: try data().decode(String.self, forKey: AnyKey("text")))
        case "unpin": self = .unpin(id: try data().decode(Int.self, forKey: AnyKey("id")))
        case "memory_reload": self = .memoryReload
        case "remember":
            self = .remember(text: try data().decode(String.self, forKey: AnyKey("text")))
        case "context_report": self = .contextReport
        case "stats": self = .stats
        case "usage":
            self = .usage(range: try data().decode(String.self, forKey: AnyKey("range")))
        case "run_shell":
            let d = try data()
            self = .runShell(
                command: try d.decode(String.self, forKey: AnyKey("command")),
                addToContext: try d.decodeIfPresent(Bool.self, forKey: AnyKey("add_to_context"))
                    ?? false)
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type, in: c, debugDescription: "unknown command `\(type)`")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: TypeData.self)
        switch self {
        case .compact: try c.encode("compact", forKey: .type)
        case .clear: try c.encode("clear", forKey: .type)
        case .pin(let text):
            try c.encode("pin", forKey: .type)
            var d = c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try d.encode(text, forKey: AnyKey("text"))
        case .unpin(let id):
            try c.encode("unpin", forKey: .type)
            var d = c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try d.encode(id, forKey: AnyKey("id"))
        case .memoryReload: try c.encode("memory_reload", forKey: .type)
        case .remember(let text):
            try c.encode("remember", forKey: .type)
            var d = c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try d.encode(text, forKey: AnyKey("text"))
        case .contextReport: try c.encode("context_report", forKey: .type)
        case .stats: try c.encode("stats", forKey: .type)
        case .usage(let range):
            try c.encode("usage", forKey: .type)
            var d = c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try d.encode(range, forKey: AnyKey("range"))
        case .runShell(let command, let addToContext):
            try c.encode("run_shell", forKey: .type)
            var d = c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
            try d.encode(command, forKey: AnyKey("command"))
            try d.encode(addToContext, forKey: AnyKey("add_to_context"))
        }
    }
}

/// An engine operation for `session.op`, e.g. `{"type":"interrupt"}`.
public enum Op: Codable, Hashable, Sendable {
    /// `session.send` is the usual way to send a message; this skips slash commands.
    case userMessage(text: String)
    case interrupt
    case approval(request: RequestID, decision: Decision)
    case askAnswer(request: RequestID, answer: String)
    case setMode(PermissionMode)
    case setModel(ModelRef)
    /// `nil`: the provider's default.
    case setReasoning(ReasoningLevel?)
    case command(Command)
    /// Go back to a user cell's item: the conversation, the files, or both.
    case rewind(to: ItemID, conversation: Bool, files: Bool)
    /// Restore a changed file. Accepted once the engine has `Op::RevertFile`; until then
    /// the host answers `bad_params`.
    case revertFile(path: String)
    /// Put some hunks of a changed file back (the Review tab's Revert): their positions
    /// among the `hunk` lines of the `session.diff` answer whose `rev` is given, from 0.
    /// When the file is no longer at `rev`, nothing is reverted: a notice says so and
    /// `changes` comes again. Waits for a running turn to end, as `revertFile` does.
    case revertHunks(path: String, rev: String, hunks: [Int])
    /// The Plan tab's edits: the whole list as it is to be now. Items keep their `id`; a
    /// new one has 0. During a turn the engine applies it at the next step boundary.
    case editTodos([Todo])
    /// Ask which files `rewind(to:conversation:files:)` with `files: true` would put back,
    /// without changing them. Answered once, in the next `session.update`, as
    /// `SessionUpdate.rewindPreview`, with its `notes` (protocol section 9.7).
    case rewindPreview(to: ItemID)
    /// Take back a queued message (`QueuedMessage.id`) before the engine sends it.
    case unqueue(id: Int)
    /// Steer the running turn with `text` ("Send now"): while tools run it goes after the
    /// step's results; idle, it is a plain message. With `queued`, the engine takes that
    /// waiting message (`QueuedMessage.id`) and steers with it in one step.
    case steer(text: String, queued: Int? = nil)
    /// Stop one sub-agent of the running turn, by its `task` call ("Stop this sub-agent");
    /// nothing happens when it is not live.
    case stopAgent(call: String)
    /// Stop a background command and everything it started, by its id (`b1`): its row's
    /// Stop. Answered by its node with `stopped`; nothing happens when it does not run.
    case stopProcess(id: String)
    /// The running `bash` call `call` goes on in the background ("Keep running in the
    /// background"): the call returns at once and the process joins the table. Nothing
    /// happens when that call is not running.
    case backgroundCall(call: String)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: TypeData.self)
        let type = try c.decode(String.self, forKey: .type)
        func data() throws -> KeyedDecodingContainer<AnyKey> {
            try c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch type {
        case "user_message":
            self = .userMessage(text: try data().decode(String.self, forKey: AnyKey("text")))
        case "interrupt":
            self = .interrupt
        case "approval":
            let d = try data()
            self = .approval(
                request: try d.decode(RequestID.self, forKey: AnyKey("request")),
                decision: try d.decode(Decision.self, forKey: AnyKey("decision")))
        case "ask_answer":
            let d = try data()
            self = .askAnswer(
                request: try d.decode(RequestID.self, forKey: AnyKey("request")),
                answer: try d.decode(String.self, forKey: AnyKey("answer")))
        case "set_mode":
            self = .setMode(try data().decode(PermissionMode.self, forKey: AnyKey("mode")))
        case "set_model":
            self = .setModel(try data().decode(ModelRef.self, forKey: AnyKey("model")))
        case "set_reasoning":
            self = .setReasoning(
                try data().decodeIfPresent(ReasoningLevel.self, forKey: AnyKey("level")))
        case "command":
            self = .command(try data().decode(Command.self, forKey: AnyKey("command")))
        case "rewind":
            let d = try data()
            self = .rewind(
                to: try d.decode(ItemID.self, forKey: AnyKey("to")),
                conversation: try d.decode(Bool.self, forKey: AnyKey("conversation")),
                files: try d.decode(Bool.self, forKey: AnyKey("files")))
        case "revert_file":
            self = .revertFile(path: try data().decode(String.self, forKey: AnyKey("path")))
        case "revert_hunks":
            let d = try data()
            self = .revertHunks(
                path: try d.decode(String.self, forKey: AnyKey("path")),
                rev: try d.decode(String.self, forKey: AnyKey("rev")),
                hunks: try d.decode([Int].self, forKey: AnyKey("hunks")))
        case "edit_todos":
            self = .editTodos(try data().decode([Todo].self, forKey: AnyKey("todos")))
        case "rewind_preview":
            self = .rewindPreview(to: try data().decode(ItemID.self, forKey: AnyKey("to")))
        case "unqueue":
            self = .unqueue(id: try data().decode(Int.self, forKey: AnyKey("id")))
        case "steer":
            let d = try data()
            self = .steer(
                text: try d.decode(String.self, forKey: AnyKey("text")),
                queued: try d.decodeIfPresent(Int.self, forKey: AnyKey("queued")))
        case "stop_agent":
            self = .stopAgent(call: try data().decode(String.self, forKey: AnyKey("call")))
        case "stop_process":
            self = .stopProcess(id: try data().decode(String.self, forKey: AnyKey("id")))
        case "background_call":
            self = .backgroundCall(call: try data().decode(String.self, forKey: AnyKey("call")))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type, in: c, debugDescription: "unknown op `\(type)`")
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: TypeData.self)
        func data() -> KeyedEncodingContainer<AnyKey> {
            c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch self {
        case .userMessage(let text):
            try c.encode("user_message", forKey: .type)
            var d = data()
            try d.encode(text, forKey: AnyKey("text"))
        case .interrupt:
            try c.encode("interrupt", forKey: .type)
        case .approval(let request, let decision):
            try c.encode("approval", forKey: .type)
            var d = data()
            try d.encode(request, forKey: AnyKey("request"))
            try d.encode(decision, forKey: AnyKey("decision"))
        case .askAnswer(let request, let answer):
            try c.encode("ask_answer", forKey: .type)
            var d = data()
            try d.encode(request, forKey: AnyKey("request"))
            try d.encode(answer, forKey: AnyKey("answer"))
        case .setMode(let mode):
            try c.encode("set_mode", forKey: .type)
            var d = data()
            try d.encode(mode, forKey: AnyKey("mode"))
        case .setModel(let model):
            try c.encode("set_model", forKey: .type)
            var d = data()
            try d.encode(model, forKey: AnyKey("model"))
        case .setReasoning(let level):
            try c.encode("set_reasoning", forKey: .type)
            var d = data()
            // serde writes `null` for the provider's default.
            try d.encode(level, forKey: AnyKey("level"))
        case .command(let command):
            try c.encode("command", forKey: .type)
            var d = data()
            try d.encode(command, forKey: AnyKey("command"))
        case .rewind(let to, let conversation, let files):
            try c.encode("rewind", forKey: .type)
            var d = data()
            try d.encode(to, forKey: AnyKey("to"))
            try d.encode(conversation, forKey: AnyKey("conversation"))
            try d.encode(files, forKey: AnyKey("files"))
        case .revertFile(let path):
            try c.encode("revert_file", forKey: .type)
            var d = data()
            try d.encode(path, forKey: AnyKey("path"))
        case .revertHunks(let path, let rev, let hunks):
            try c.encode("revert_hunks", forKey: .type)
            var d = data()
            try d.encode(path, forKey: AnyKey("path"))
            try d.encode(rev, forKey: AnyKey("rev"))
            try d.encode(hunks, forKey: AnyKey("hunks"))
        case .editTodos(let todos):
            try c.encode("edit_todos", forKey: .type)
            var d = data()
            try d.encode(todos, forKey: AnyKey("todos"))
        case .rewindPreview(let to):
            try c.encode("rewind_preview", forKey: .type)
            var d = data()
            try d.encode(to, forKey: AnyKey("to"))
        case .unqueue(let id):
            try c.encode("unqueue", forKey: .type)
            var d = data()
            try d.encode(id, forKey: AnyKey("id"))
        case .steer(let text, let queued):
            try c.encode("steer", forKey: .type)
            var d = data()
            try d.encode(text, forKey: AnyKey("text"))
            try d.encodeIfPresent(queued, forKey: AnyKey("queued"))
        case .stopAgent(let call):
            try c.encode("stop_agent", forKey: .type)
            var d = data()
            try d.encode(call, forKey: AnyKey("call"))
        case .stopProcess(let id):
            try c.encode("stop_process", forKey: .type)
            var d = data()
            try d.encode(id, forKey: AnyKey("id"))
        case .backgroundCall(let call):
            try c.encode("background_call", forKey: .type)
            var d = data()
            try d.encode(call, forKey: AnyKey("call"))
        }
    }
}

/// Sidebar-level events from the host (`app.event`).
public enum AppEvent: Codable, Hashable, Sendable {
    case sessionOpened(id: SessionID, project: ProjectID, model: String)
    case openFailed(project: ProjectID, error: String)
    case sessionClosed(id: SessionID)
    /// `detail`: a few words from the host, such as the phase or "2 files changed".
    /// `agents`: the running turn's live sub-agents, for the sidebar's marker (0: none).
    case status(id: SessionID, status: SessionStatus, detail: String? = nil, agents: Int = 0)
    case titled(id: SessionID, title: String)
    /// Re-list this project's sessions.
    case sessionsChanged(project: ProjectID)
    /// Re-list the projects.
    case projectsChanged
    case notice(level: Level, text: String)
    /// A local model's server changed state; `model` is the local id.
    case server(model: String, state: LocalState)
    /// The models to choose changed beyond config.toml: ask `models.list` again.
    case modelsChanged
    /// Who has a local model (`holder`) and who waits for it, first in line first;
    /// `model` is the local id.
    case queue(model: String, holder: SessionID? = nil, waiting: [SessionID] = [])
    /// config.toml does not read (LOW runs on defaults), or, with `nil`, reads again.
    case configProblem(ConfigProblem?)
    /// An MCP server's state or tool list changed: ask `mcp.list` again.
    case mcpChanged
    /// The OS sandbox's status changed.
    case sandbox(SandboxStatus)
    /// An event this client does not know (from a newer host). Ignore it.
    case unknown(type: String)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: TypeData.self)
        let type = try c.decode(String.self, forKey: .type)
        func data() throws -> KeyedDecodingContainer<AnyKey> {
            try c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch type {
        case "session_opened":
            let d = try data()
            self = .sessionOpened(
                id: try d.decode(SessionID.self, forKey: AnyKey("id")),
                project: try d.decode(ProjectID.self, forKey: AnyKey("project")),
                model: try d.decode(String.self, forKey: AnyKey("model")))
        case "open_failed":
            let d = try data()
            self = .openFailed(
                project: try d.decode(ProjectID.self, forKey: AnyKey("project")),
                error: try d.decode(String.self, forKey: AnyKey("error")))
        case "session_closed":
            self = .sessionClosed(id: try data().decode(SessionID.self, forKey: AnyKey("id")))
        case "status":
            let d = try data()
            self = .status(
                id: try d.decode(SessionID.self, forKey: AnyKey("id")),
                status: try d.decode(SessionStatus.self, forKey: AnyKey("status")),
                detail: try d.decodeIfPresent(String.self, forKey: AnyKey("detail")),
                agents: try d.decodeIfPresent(Int.self, forKey: AnyKey("agents")) ?? 0)
        case "titled":
            let d = try data()
            self = .titled(
                id: try d.decode(SessionID.self, forKey: AnyKey("id")),
                title: try d.decode(String.self, forKey: AnyKey("title")))
        case "sessions_changed":
            self = .sessionsChanged(
                project: try data().decode(ProjectID.self, forKey: AnyKey("project")))
        case "projects_changed":
            self = .projectsChanged
        case "notice":
            let d = try data()
            self = .notice(
                level: try d.decode(Level.self, forKey: AnyKey("level")),
                text: try d.decode(String.self, forKey: AnyKey("text")))
        case "server":
            let d = try data()
            self = .server(
                model: try d.decode(String.self, forKey: AnyKey("model")),
                state: try d.decode(LocalState.self, forKey: AnyKey("state")))
        case "models_changed":
            self = .modelsChanged
        case "queue":
            let d = try data()
            self = .queue(
                model: try d.decode(String.self, forKey: AnyKey("model")),
                holder: try d.decodeIfPresent(SessionID.self, forKey: AnyKey("holder")),
                waiting: try d.decodeIfPresent([SessionID].self, forKey: AnyKey("waiting")) ?? [])
        case "config_problem":
            self = .configProblem(
                try data().decodeIfPresent(ConfigProblem.self, forKey: AnyKey("problem")))
        case "mcp_changed":
            self = .mcpChanged
        case "sandbox":
            self = .sandbox(try c.decode(SandboxStatus.self, forKey: .data))
        default:
            self = .unknown(type: type)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: TypeData.self)
        func data() -> KeyedEncodingContainer<AnyKey> {
            c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch self {
        case .sessionOpened(let id, let project, let model):
            try c.encode("session_opened", forKey: .type)
            var d = data()
            try d.encode(id, forKey: AnyKey("id"))
            try d.encode(project, forKey: AnyKey("project"))
            try d.encode(model, forKey: AnyKey("model"))
        case .openFailed(let project, let error):
            try c.encode("open_failed", forKey: .type)
            var d = data()
            try d.encode(project, forKey: AnyKey("project"))
            try d.encode(error, forKey: AnyKey("error"))
        case .sessionClosed(let id):
            try c.encode("session_closed", forKey: .type)
            var d = data()
            try d.encode(id, forKey: AnyKey("id"))
        case .status(let id, let status, let detail, let agents):
            try c.encode("status", forKey: .type)
            var d = data()
            try d.encode(id, forKey: AnyKey("id"))
            try d.encode(status, forKey: AnyKey("status"))
            try d.encodeIfPresent(detail, forKey: AnyKey("detail"))
            if agents != 0 { try d.encode(agents, forKey: AnyKey("agents")) }
        case .titled(let id, let title):
            try c.encode("titled", forKey: .type)
            var d = data()
            try d.encode(id, forKey: AnyKey("id"))
            try d.encode(title, forKey: AnyKey("title"))
        case .sessionsChanged(let project):
            try c.encode("sessions_changed", forKey: .type)
            var d = data()
            try d.encode(project, forKey: AnyKey("project"))
        case .projectsChanged:
            try c.encode("projects_changed", forKey: .type)
        case .notice(let level, let text):
            try c.encode("notice", forKey: .type)
            var d = data()
            try d.encode(level, forKey: AnyKey("level"))
            try d.encode(text, forKey: AnyKey("text"))
        case .server(let model, let state):
            try c.encode("server", forKey: .type)
            var d = data()
            try d.encode(model, forKey: AnyKey("model"))
            try d.encode(state, forKey: AnyKey("state"))
        case .modelsChanged:
            try c.encode("models_changed", forKey: .type)
        case .queue(let model, let holder, let waiting):
            try c.encode("queue", forKey: .type)
            var d = data()
            try d.encode(model, forKey: AnyKey("model"))
            try d.encodeIfPresent(holder, forKey: AnyKey("holder"))
            if !waiting.isEmpty { try d.encode(waiting, forKey: AnyKey("waiting")) }
        case .configProblem(let problem):
            try c.encode("config_problem", forKey: .type)
            var d = data()
            try d.encodeIfPresent(problem, forKey: AnyKey("problem"))
        case .mcpChanged:
            try c.encode("mcp_changed", forKey: .type)
        case .sandbox(let status):
            try c.encode("sandbox", forKey: .type)
            try c.encode(status, forKey: .data)
        case .unknown(let type):
            try c.encode(type, forKey: .type)
        }
    }
}

/// What a local model's llama-server is doing, as the host knows it (`app.event` `server`,
/// `ModelChoice.state`). Reading it never starts a server.
public enum LocalState: Codable, Hashable, Sendable {
    /// Not running: it starts when a session needs it, or on Run.
    case stopped
    /// Starting; the memory it needs and the budget, in MiB, once the server has said;
    /// the stage reached, the share done and the time left (against the last recorded
    /// load), and the memory breakdown once printed.
    case loading(
        neededMib: Int? = nil, budgetMib: Int? = nil, stage: LoadStage? = nil,
        progress: Double? = nil, etaMs: Int? = nil, parts: LoadParts? = nil)
    /// Answering. `owned`: this host started it, so it stops it.
    case ready(port: Int, ctx: Int, owned: Bool)
    /// The last start failed, for this reason.
    case failed(message: String)
    /// A state this client does not know (from a newer host).
    case unknown(type: String)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: TypeData.self)
        let type = try c.decode(String.self, forKey: .type)
        func data() throws -> KeyedDecodingContainer<AnyKey> {
            try c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch type {
        case "stopped":
            self = .stopped
        case "loading":
            let d = try data()
            self = .loading(
                neededMib: try d.decodeIfPresent(Int.self, forKey: AnyKey("needed_mib")),
                budgetMib: try d.decodeIfPresent(Int.self, forKey: AnyKey("budget_mib")),
                stage: try d.decodeIfPresent(LoadStage.self, forKey: AnyKey("stage")),
                progress: try d.decodeIfPresent(Double.self, forKey: AnyKey("progress")),
                etaMs: try d.decodeIfPresent(Int.self, forKey: AnyKey("eta_ms")),
                parts: try d.decodeIfPresent(LoadParts.self, forKey: AnyKey("parts")))
        case "ready":
            let d = try data()
            self = .ready(
                port: try d.decode(Int.self, forKey: AnyKey("port")),
                ctx: try d.decode(Int.self, forKey: AnyKey("ctx")),
                owned: try d.decode(Bool.self, forKey: AnyKey("owned")))
        case "failed":
            self = .failed(message: try data().decode(String.self, forKey: AnyKey("message")))
        default:
            self = .unknown(type: type)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: TypeData.self)
        func data() -> KeyedEncodingContainer<AnyKey> {
            c.nestedContainer(keyedBy: AnyKey.self, forKey: .data)
        }
        switch self {
        case .stopped:
            try c.encode("stopped", forKey: .type)
        case .loading(let needed, let budget, let stage, let progress, let etaMs, let parts):
            try c.encode("loading", forKey: .type)
            var d = data()
            try d.encodeIfPresent(needed, forKey: AnyKey("needed_mib"))
            try d.encodeIfPresent(budget, forKey: AnyKey("budget_mib"))
            try d.encodeIfPresent(stage, forKey: AnyKey("stage"))
            try d.encodeIfPresent(progress, forKey: AnyKey("progress"))
            try d.encodeIfPresent(etaMs, forKey: AnyKey("eta_ms"))
            try d.encodeIfPresent(parts, forKey: AnyKey("parts"))
        case .ready(let port, let ctx, let owned):
            try c.encode("ready", forKey: .type)
            var d = data()
            try d.encode(port, forKey: AnyKey("port"))
            try d.encode(ctx, forKey: AnyKey("ctx"))
            try d.encode(owned, forKey: AnyKey("owned"))
        case .failed(let message):
            try c.encode("failed", forKey: .type)
            var d = data()
            try d.encode(message, forKey: AnyKey("message"))
        case .unknown(let type):
            try c.encode(type, forKey: .type)
        }
    }
}

/// What another LOW process asks the app to do (`host.external`): `low app PATH`,
/// `low app --resume ID`, `/app` in the terminal interface.
public enum ExternalRequest: Codable, Hashable, Sendable {
    /// Open a folder (adding it as a project), a saved session, or both, and come to the
    /// front. `ownedServer`: the local model id of a server the sender started and hands
    /// over.
    /// `at`: a handle in the session to scroll to and open (`#6.3`), from a
    /// `low://session/{id}#6.3` link.
    case open(
        project: String? = nil, session: SessionID? = nil, ownedServer: String? = nil,
        at: String? = nil)
    /// Come to the front.
    case focus
    /// A request this client does not know; ignore it.
    case unknown(kind: String)

    enum Keys: String, CodingKey {
        case kind
        case project
        case session
        case ownedServer = "owned_server"
        case at
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "open":
            self = .open(
                project: try c.decodeIfPresent(String.self, forKey: .project),
                session: try c.decodeIfPresent(SessionID.self, forKey: .session),
                ownedServer: try c.decodeIfPresent(String.self, forKey: .ownedServer),
                at: try c.decodeIfPresent(String.self, forKey: .at))
        case "focus":
            self = .focus
        default:
            self = .unknown(kind: kind)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .open(let project, let session, let ownedServer, let at):
            try c.encode("open", forKey: .kind)
            try c.encodeIfPresent(project, forKey: .project)
            try c.encodeIfPresent(session, forKey: .session)
            try c.encodeIfPresent(ownedServer, forKey: .ownedServer)
            try c.encodeIfPresent(at, forKey: .at)
        case .focus:
            try c.encode("focus", forKey: .kind)
        case .unknown(let kind):
            try c.encode(kind, forKey: .kind)
        }
    }
}

/// The stages of a local model's load, as the server's log marks them. The apps draw four:
/// `weights` and `setup` are both "Load".
public enum LoadStage: String, WireEnum {
    case start
    case read
    case weights
    case setup
    case warm
    case unknown
}

/// What a loading model takes, in MiB, from the server's memory breakdown.
public struct LoadParts: Codable, Hashable, Sendable {
    public var weightsMib: Int
    public var kvMib: Int
    public var computeMib: Int

    public init(weightsMib: Int, kvMib: Int, computeMib: Int) {
        self.weightsMib = weightsMib
        self.kvMib = kvMib
        self.computeMib = computeMib
    }

    enum CodingKeys: String, CodingKey {
        case weightsMib = "weights_mib"
        case kvMib = "kv_mib"
        case computeMib = "compute_mib"
    }
}

/// A profile a session can run with (`profiles.list`).
public struct ProfileInfo: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    /// One line about it.
    public var about: String
    public var builtin: Bool
    /// The mode a session starts in; `nil` is the configured default.
    public var defaultMode: PermissionMode?
    /// The tools it offers by name; empty is all of them.
    public var tools: [String]

    public init(
        id: String, name: String, about: String, builtin: Bool,
        defaultMode: PermissionMode? = nil, tools: [String] = []
    ) {
        self.id = id
        self.name = name
        self.about = about
        self.builtin = builtin
        self.defaultMode = defaultMode
        self.tools = tools
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case about
        case builtin
        case defaultMode = "default_mode"
        case tools
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        about = try c.decode(String.self, forKey: .about)
        builtin = try c.decode(Bool.self, forKey: .builtin)
        defaultMode = try c.decodeIfPresent(PermissionMode.self, forKey: .defaultMode)
        tools = try c.decodeIfPresent([String].self, forKey: .tools) ?? []
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(about, forKey: .about)
        try c.encode(builtin, forKey: .builtin)
        try c.encodeIfPresent(defaultMode, forKey: .defaultMode)
        if !tools.isEmpty { try c.encode(tools, forKey: .tools) }
    }
}

/// Where a skill was found.
public enum SkillSource: String, WireEnum {
    /// `<config>/skills`.
    case user
    /// A trusted project's `.low/skills`.
    case project
    case unknown
}

/// A skill (`skills.list`).
public struct SkillInfo: Codable, Hashable, Sendable, Identifiable {
    public var name: String
    public var description: String
    public var source: SkillSource
    /// The skill's folder.
    public var path: String

    public var id: String { name }

    public init(name: String, description: String, source: SkillSource, path: String) {
        self.name = name
        self.description = description
        self.source = source
        self.path = path
    }
}
