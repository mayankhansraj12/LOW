import Foundation

// Sub-agents on the wire (bridge protocol 9.10; plan-parallel-agents 3.5): a session's
// sub-agents as `SessionState.agents`, the nodes that changed and the steps of the running
// turn's sub-agents in `SessionUpdate`, one sub-agent in full from `session.agent`, and its
// transcript as a view of its own from `session.agent_attach` (7.3).

/// Where a sub-agent is in its life.
public enum AgentStatus: String, WireEnum {
    case queued
    case running
    /// It has at least one request that waits for the user.
    case waiting
    case done
    case failed
    /// A limit, the user or the turn's stop ended it (`AgentView.limit` says which).
    case stopped
    case unknown
}

/// Why a session's model is not offered sub-agents, for the Agents tab's empty state.
public enum AgentsOff: String, WireEnum {
    /// A model on this computer, and `[agents] local` is off.
    case model
    /// `[agents] enabled` is off.
    case off
    case unknown
}

/// What a running sub-agent does now.
public enum AgentPhase: String, WireEnum {
    /// Waiting for the model's answer.
    case model
    case thinking
    case writing
    case tool
    /// Refused for rate; it goes again at `retryAtMs`.
    case retry
    /// Its command waits for another sub-agent's command to end.
    case turn
    case compacting
    case unknown
}

/// Why a sub-agent stopped or did not start: `{"type":"steps","data":25}`, `{"type":"user"}`.
public enum AgentLimit: Codable, Hashable, Sendable {
    case steps(Int)
    /// Seconds.
    case time(Int)
    case tokens(Int)
    case turnTokens(Int)
    /// Seconds.
    case turnTime(Int)
    /// Dollars.
    case turnCost(Double)
    case user
    case turn
    case usageLimit
    case tooMany(Int)
    case unknown(String)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: TypeData.self)
        let type = try c.decode(String.self, forKey: .type)
        func int() throws -> Int { try c.decode(Int.self, forKey: .data) }
        switch type {
        case "steps": self = .steps(try int())
        case "time": self = .time(try int())
        case "tokens": self = .tokens(try int())
        case "turn_tokens": self = .turnTokens(try int())
        case "turn_time": self = .turnTime(try int())
        case "turn_cost": self = .turnCost(try c.decode(Double.self, forKey: .data))
        case "user": self = .user
        case "turn": self = .turn
        case "usage_limit": self = .usageLimit
        case "too_many": self = .tooMany(try int())
        default: self = .unknown(type)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: TypeData.self)
        switch self {
        case .steps(let n): try c.encode("steps", forKey: .type); try c.encode(n, forKey: .data)
        case .time(let n): try c.encode("time", forKey: .type); try c.encode(n, forKey: .data)
        case .tokens(let n): try c.encode("tokens", forKey: .type); try c.encode(n, forKey: .data)
        case .turnTokens(let n):
            try c.encode("turn_tokens", forKey: .type)
            try c.encode(n, forKey: .data)
        case .turnTime(let n):
            try c.encode("turn_time", forKey: .type)
            try c.encode(n, forKey: .data)
        case .turnCost(let n):
            try c.encode("turn_cost", forKey: .type)
            try c.encode(n, forKey: .data)
        case .user: try c.encode("user", forKey: .type)
        case .turn: try c.encode("turn", forKey: .type)
        case .usageLimit: try c.encode("usage_limit", forKey: .type)
        case .tooMany(let n):
            try c.encode("too_many", forKey: .type)
            try c.encode(n, forKey: .data)
        case .unknown(let type): try c.encode(type, forKey: .type)
        }
    }
}

/// One sub-agent of the session: the engine's `AgentNode`, flat, and `cell`, the index of
/// its `task` cell. Its identity is `call`, the parent's `task` call.
public struct AgentView: Codable, Hashable, Sendable, Identifiable {
    public var call: String
    /// Its `task` cell: "Show in chat" goes there; a `truncate` at or before it drops the
    /// node. `nil` when the host has no cell for it.
    public var cell: Int?
    /// The call of the sub-agent that started this one; `nil` at depth 1 (always, now).
    public var parent: String?
    public var turn: Int
    /// The task's description, at most 60 characters.
    public var title: String
    public var status: AgentStatus
    public var phase: AgentPhase?
    /// Its newest tool call's title: "grep parse src".
    public var step: String?
    /// Model steps so far.
    public var steps: Int
    /// Tool calls so far.
    public var actions: Int
    public var tokensIn: Int
    public var tokensOut: Int
    public var costUsd: Double?
    /// A request had no price, so `costUsd` is less than the whole.
    public var unpriced: Bool
    /// Unix ms; `nil` while queued.
    public var startedMs: Int?
    public var endedMs: Int?
    /// Spent waiting for the user.
    public var waitedMs: Int
    public var retryAtMs: Int?
    public var limit: AgentLimit?
    /// Failed: the error's first line.
    public var error: String?
    /// The sub-agent's own session, once started.
    public var session: SessionID?
    /// Its log, an absolute path.
    public var log: String?
    /// Its requests that wait for the user.
    public var pending: [RequestID]
    /// Its own step and input-token limits, when known ("2 of 25", "12.4K of 300K").
    public var maxSteps: Int?
    public var maxTokens: Int?

    public var id: String { call }

    public init(
        call: String, cell: Int? = nil, parent: String? = nil, turn: Int, title: String,
        status: AgentStatus, phase: AgentPhase? = nil, step: String? = nil, steps: Int = 0,
        actions: Int = 0, tokensIn: Int = 0, tokensOut: Int = 0, costUsd: Double? = nil,
        unpriced: Bool = false, startedMs: Int? = nil, endedMs: Int? = nil, waitedMs: Int = 0,
        retryAtMs: Int? = nil, limit: AgentLimit? = nil, error: String? = nil,
        session: SessionID? = nil, log: String? = nil, pending: [RequestID] = [],
        maxSteps: Int? = nil, maxTokens: Int? = nil
    ) {
        self.call = call
        self.cell = cell
        self.parent = parent
        self.turn = turn
        self.title = title
        self.status = status
        self.phase = phase
        self.step = step
        self.steps = steps
        self.actions = actions
        self.tokensIn = tokensIn
        self.tokensOut = tokensOut
        self.costUsd = costUsd
        self.unpriced = unpriced
        self.startedMs = startedMs
        self.endedMs = endedMs
        self.waitedMs = waitedMs
        self.retryAtMs = retryAtMs
        self.limit = limit
        self.error = error
        self.session = session
        self.log = log
        self.pending = pending
        self.maxSteps = maxSteps
        self.maxTokens = maxTokens
    }

    enum CodingKeys: String, CodingKey {
        case call
        case cell
        case parent
        case turn
        case title
        case status
        case phase
        case step
        case steps
        case actions
        case tokensIn = "tokens_in"
        case tokensOut = "tokens_out"
        case costUsd = "cost_usd"
        case unpriced
        case startedMs = "started_ms"
        case endedMs = "ended_ms"
        case waitedMs = "waited_ms"
        case retryAtMs = "retry_at_ms"
        case limit
        case error
        case session
        case log
        case pending
        case maxSteps = "max_steps"
        case maxTokens = "max_tokens"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        call = try c.decode(String.self, forKey: .call)
        cell = try c.decodeIfPresent(Int.self, forKey: .cell)
        parent = try c.decodeIfPresent(String.self, forKey: .parent)
        turn = try c.decode(Int.self, forKey: .turn)
        title = try c.decode(String.self, forKey: .title)
        status = try c.decode(AgentStatus.self, forKey: .status)
        phase = try c.decodeIfPresent(AgentPhase.self, forKey: .phase)
        step = try c.decodeIfPresent(String.self, forKey: .step)
        steps = try c.decodeIfPresent(Int.self, forKey: .steps) ?? 0
        actions = try c.decodeIfPresent(Int.self, forKey: .actions) ?? 0
        tokensIn = try c.decodeIfPresent(Int.self, forKey: .tokensIn) ?? 0
        tokensOut = try c.decodeIfPresent(Int.self, forKey: .tokensOut) ?? 0
        costUsd = try c.decodeIfPresent(Double.self, forKey: .costUsd)
        unpriced = try c.decodeIfPresent(Bool.self, forKey: .unpriced) ?? false
        startedMs = try c.decodeIfPresent(Int.self, forKey: .startedMs)
        endedMs = try c.decodeIfPresent(Int.self, forKey: .endedMs)
        waitedMs = try c.decodeIfPresent(Int.self, forKey: .waitedMs) ?? 0
        retryAtMs = try c.decodeIfPresent(Int.self, forKey: .retryAtMs)
        limit = try c.decodeIfPresent(AgentLimit.self, forKey: .limit)
        error = try c.decodeIfPresent(String.self, forKey: .error)
        session = try c.decodeIfPresent(SessionID.self, forKey: .session)
        log = try c.decodeIfPresent(String.self, forKey: .log)
        pending = try c.decodeIfPresent([RequestID].self, forKey: .pending) ?? []
        maxSteps = try c.decodeIfPresent(Int.self, forKey: .maxSteps)
        maxTokens = try c.decodeIfPresent(Int.self, forKey: .maxTokens)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(call, forKey: .call)
        try c.encodeIfPresent(cell, forKey: .cell)
        try c.encodeIfPresent(parent, forKey: .parent)
        try c.encode(turn, forKey: .turn)
        try c.encode(title, forKey: .title)
        try c.encode(status, forKey: .status)
        try c.encodeIfPresent(phase, forKey: .phase)
        try c.encodeIfPresent(step, forKey: .step)
        try c.encode(steps, forKey: .steps)
        try c.encode(actions, forKey: .actions)
        try c.encode(tokensIn, forKey: .tokensIn)
        try c.encode(tokensOut, forKey: .tokensOut)
        try c.encodeIfPresent(costUsd, forKey: .costUsd)
        if unpriced { try c.encode(true, forKey: .unpriced) }
        try c.encodeIfPresent(startedMs, forKey: .startedMs)
        try c.encodeIfPresent(endedMs, forKey: .endedMs)
        if waitedMs != 0 { try c.encode(waitedMs, forKey: .waitedMs) }
        try c.encodeIfPresent(retryAtMs, forKey: .retryAtMs)
        try c.encodeIfPresent(limit, forKey: .limit)
        try c.encodeIfPresent(error, forKey: .error)
        try c.encodeIfPresent(session, forKey: .session)
        try c.encodeIfPresent(log, forKey: .log)
        if !pending.isEmpty { try c.encode(pending, forKey: .pending) }
        try c.encodeIfPresent(maxSteps, forKey: .maxSteps)
        try c.encodeIfPresent(maxTokens, forKey: .maxTokens)
    }
}

/// How one step of a sub-agent went.
public enum AgentStepState: String, WireEnum {
    case running
    case waiting
    case done
    case failed
    case denied
    case stopped
    case unknown
}

/// One tool call of a sub-agent.
public struct AgentStep: Codable, Hashable, Sendable, Identifiable {
    /// The sub-agent's own call id.
    public var id: String
    /// "bash cargo test lexer"
    public var title: String
    /// "Run the lexer tests"
    public var label: String?
    public var state: AgentStepState
    /// "23 matches", "exit 101", "not found"
    public var detail: String?
    /// When it started, Unix ms.
    public var atMs: Int
    /// Once it ended.
    public var elapsedMs: Int?

    public init(
        id: String, title: String, label: String? = nil, state: AgentStepState,
        detail: String? = nil, atMs: Int, elapsedMs: Int? = nil
    ) {
        self.id = id
        self.title = title
        self.label = label
        self.state = state
        self.detail = detail
        self.atMs = atMs
        self.elapsedMs = elapsedMs
    }

    enum CodingKeys: String, CodingKey {
        case id
        case title
        case label
        case state
        case detail
        case atMs = "at_ms"
        case elapsedMs = "elapsed_ms"
    }
}

/// Steps of one sub-agent of the running turn that started or changed (`agent_steps`):
/// each is put by its `id`.
public struct AgentSteps: Codable, Hashable, Sendable {
    public var call: String
    public var steps: [AgentStep]

    public init(call: String, steps: [AgentStep]) {
        self.call = call
        self.steps = steps
    }
}

/// `session.agent` params: a sub-agent of the session, by its `task` call.
public struct AgentQuery: Codable, Hashable, Sendable {
    public var id: SessionID
    public var call: String

    public init(id: SessionID, call: String) {
        self.id = id
        self.call = call
    }
}

/// One sub-agent in full (`session.agent`): for a live one the steps the host has, for a
/// finished one its log read. Apply `agent_steps` on top.
public struct AgentDetail: Codable, Hashable, Sendable {
    public var call: String
    /// The task's prompt; `nil` when not known.
    public var prompt: String?
    /// Its steps, oldest first: the newest of them when `earlier` is above 0.
    public var steps: [AgentStep]
    /// Steps before the first of `steps` that are not given.
    public var earlier: Int
    /// Its log is gone: no steps can be read.
    public var missing: Bool

    public init(
        call: String, prompt: String? = nil, steps: [AgentStep] = [], earlier: Int = 0,
        missing: Bool = false
    ) {
        self.call = call
        self.prompt = prompt
        self.steps = steps
        self.earlier = earlier
        self.missing = missing
    }

    enum CodingKeys: String, CodingKey {
        case call
        case prompt
        case steps
        case earlier
        case missing
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        call = try c.decode(String.self, forKey: .call)
        prompt = try c.decodeIfPresent(String.self, forKey: .prompt)
        steps = try c.decode([AgentStep].self, forKey: .steps)
        earlier = try c.decodeIfPresent(Int.self, forKey: .earlier) ?? 0
        missing = try c.decodeIfPresent(Bool.self, forKey: .missing) ?? false
    }
}

/// A sub-agent's transcript (`session.agent_attach`): a view of its own, addressed by its
/// own session id. `session.update`, `session.cells`, `session.cell_text` and
/// `session.detach` work for that id as for a session; it is read-only.
public struct AgentAttached: Codable, Hashable, Sendable {
    public var call: String
    /// The sub-agent's own session id; `nil` when it has not started.
    public var session: SessionID?
    /// Its engine runs: `session.update` notifications follow for `state.id`. A finished
    /// one's view sends none.
    public var live: Bool
    /// Its log is gone.
    public var missing: Bool
    /// Its state with its last `window` cells, its task the first user cell; `nil` when it
    /// has not started, or when `missing`.
    public var state: SessionState?

    public init(
        call: String, session: SessionID? = nil, live: Bool = false, missing: Bool = false,
        state: SessionState? = nil
    ) {
        self.call = call
        self.session = session
        self.live = live
        self.missing = missing
        self.state = state
    }

    enum CodingKeys: String, CodingKey {
        case call
        case session
        case live
        case missing
        case state
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        call = try c.decode(String.self, forKey: .call)
        session = try c.decodeIfPresent(SessionID.self, forKey: .session)
        live = try c.decodeIfPresent(Bool.self, forKey: .live) ?? false
        missing = try c.decodeIfPresent(Bool.self, forKey: .missing) ?? false
        state = try c.decodeIfPresent(SessionState.self, forKey: .state)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(call, forKey: .call)
        try c.encodeIfPresent(session, forKey: .session)
        try c.encode(live, forKey: .live)
        if missing { try c.encode(true, forKey: .missing) }
        try c.encodeIfPresent(state, forKey: .state)
    }
}
