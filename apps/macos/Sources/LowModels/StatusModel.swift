import Foundation
import LowClient
import LowProtocol
import Observation

// The chat status line and the context meter (ui-spec 5.18). The texts mirror
// `crates/low-view/src/format.rs`, so both apps say the same things; the tests check them
// against the same tables.

// MARK: - The status line (5.18)

/// What a session is doing, as the left side of the chat status line tells it.
public enum ChatActivity: Hashable, Sendable {
    /// Idle, and nothing was sent yet (or the last turn's totals are not known).
    case fresh
    /// Idle after a turn.
    case done(TurnStats)
    /// A local model loads; what it needs of the memory budget in MiB, when known; the
    /// stage the host reported and the time left against the model's last recorded load
    /// (5.10, F4-02), when known.
    case loading(
        model: String, needsMib: Int?, budgetMib: Int?, stage: LoadStage? = nil,
        etaMs: Int? = nil)
    /// A local model reads the prompt.
    case reading(ReadProgressInfo)
    /// A cloud model has the request and has not answered yet.
    case waiting
    case thinking
    /// Writing the reply, at this speed when known.
    case writing(tokPerS: Double?)
    /// Running a tool, by the title of its cell (`bash cargo test parser`).
    case tool(String)
    /// A tool waits for the user's decision.
    case approval
    /// The model asked the user something.
    case question
    /// The turn waits for a local model another session's turn has: behind that session's
    /// title, and what reading this session's prompt again costs when the server's cache
    /// holds another's (`LocalQueues`).
    case queued(model: String, behind: String?, rereadTokens: Int?, rereadSecs: Double?)
    /// A tool waits for the user's decision, and meanwhile the model serves the session it
    /// was lent to (6.8).
    case approvalLent
    /// The model sums up the conversation for a new epoch, whatever phase that is in.
    case compacting
    /// The turn's sub-agents are live (plan-parallel-agents 4.5): how many are in each
    /// state, and the newest step of the one working when one is.
    case agents(AgentCounts, step: String?)

    /// What a session's status says it is doing, and its running turn's sub-agents: while
    /// one is live, the line counts them in place of the tool or the approval.
    public static func of(
        _ status: Status, pending: [PendingView], agents: AgentCounts, step: String? = nil
    ) -> ChatActivity {
        let own = of(status, pending: pending)
        guard status.busy, agents.live > 0 else { return own }
        switch own {
        case .tool, .approval: return .agents(agents, step: step)
        default: return own
        }
    }

    /// What a session's status says it is doing. A local model loads while the status
    /// says so (`loading`, with what it needs of the memory LOW may use once the server
    /// has said), or while its server is not ready yet. The host does not say how fast a
    /// reply is written right now.
    public static func of(_ status: Status, pending: [PendingView]) -> ChatActivity {
        if let loading = status.loading {
            return .loading(
                model: loading.model, needsMib: loading.neededMb, budgetMib: loading.budgetMb,
                stage: loading.stage, etaMs: loading.etaMs)
        }
        if let server = status.server, !server.ready {
            return .loading(model: server.model, needsMib: nil, budgetMib: nil)
        }
        if status.compacting { return .compacting }
        switch status.phase {
        case .idle, .unknown:
            return status.lastTurn.map(ChatActivity.done) ?? .fresh
        case .reading:
            return status.reading.map(ChatActivity.reading) ?? .waiting
        case .thinking:
            return .thinking
        case .writing:
            return .writing(tokPerS: nil)
        case .tool:
            return .tool(status.phaseLabel ?? "")
        case .waiting:
            if case .ask = pending.first { return .question }
            return .approval
        }
    }

    /// The line shows a time that counts from the phase's start, so it changes while it
    /// is on screen: every `tickSeconds`.
    public var showsClock: Bool {
        switch self {
        case .waiting, .thinking, .writing, .tool, .approval, .compacting: true
        // No clock while someone waits, but a wait for the only one says how long.
        case .agents(let c, _): c.waiting == 0 || c.live == c.waiting
        // A load the host reports stages of counts its time (left, or so far).
        case .loading(_, _, _, let stage, let eta): stage != nil || eta != nil
        case .fresh, .done, .reading, .question, .queued, .approvalLent: false
        }
    }

    /// How often the time changes: once a minute while it waits for the user ("4 min"),
    /// else once a second ("0:12").
    public var tickSeconds: Double {
        switch self {
        case .approval: 60
        case .agents(let c, _): c.waiting > 0 ? 60 : 1
        default: 1
        }
    }
}

/// The glyph before the status line's text.
public enum ChatStatusGlyph: Hashable, Sendable {
    /// The spinner, 14, in `accent`, 8 steps a second.
    case spinner
    /// The spinner, 4 steps a second, while a local model reads the prompt.
    case spinnerReading
    /// `diamond_filled` in `warning`.
    case approval
    /// `diamond_dot` in `warning`.
    case question
    /// `clock` in `text_muted`: queued for a local model.
    case clock
}

/// The left side of the chat status line (5.18).
public struct ChatStatusLine: Hashable, Sendable {
    public var glyph: ChatStatusGlyph?
    /// Drawn in `text`.
    public var text: String
    /// Drawn after it in `text_muted`; it starts with " · " when there is text before it.
    public var detail: String
    /// The turn can be stopped: the line ends with the keycap Esc and "stops".
    public var stops: Bool

    public init(glyph: ChatStatusGlyph?, text: String, detail: String, stops: Bool) {
        self.glyph = glyph
        self.text = text
        self.detail = detail
        self.stops = stops
    }

    /// The line as one string, as it reads.
    public var spoken: String { text + detail }

    /// The running background commands, counted ("1 background command running",
    /// `AgentsModel.processStatus`): before an idle line's words, after a busy one's. As
    /// the egui app's status line.
    public func withBackground(_ said: String?, idle: Bool) -> ChatStatusLine {
        guard let said else { return self }
        var l = self
        if idle {
            var rest = (text + detail).trimmingCharacters(in: .whitespaces)
            while rest.hasPrefix("· ") { rest = String(rest.dropFirst(2)) }
            rest = rest.trimmingCharacters(in: .whitespaces)
            l.text = said
            l.detail = rest.isEmpty ? "" : " · " + rest
        } else {
            l.detail = detail + " · " + said
        }
        return l
    }

    /// An idle session in Allow everything says so first (plan-frontier 3.1.3): "Allow
    /// everything · sandbox on" (or off, unavailable, …: the session's own chip words,
    /// left out while the host has not said), then what the line said. As the egui app's
    /// status line.
    public func allowingEverything(sandbox: SessionSandbox?) -> ChatStatusLine {
        let words = sandbox.flatMap(SessionSandboxWords.chip).map { " · " + $0.text } ?? ""
        let rest = text + detail
        let tail =
            rest.trimmingCharacters(in: .whitespaces).isEmpty
            ? "" : rest.hasPrefix(" · ") ? rest : " · " + rest
        return ChatStatusLine(
            glyph: nil, text: "Allow everything", detail: words + tail, stops: false)
    }

    /// The status element's value (8.3, 12.5): the detail after the words, the clock and
    /// speeds, without its " · ". The words are its name.
    public var spokenDetail: String {
        detail.hasPrefix(" · ") ? String(detail.dropFirst(3)) : detail
    }

    /// The line for an activity, `elapsed` seconds after its phase began.
    public static func of(_ activity: ChatActivity, elapsed: Double) -> ChatStatusLine {
        let clock = " · " + StatusFormat.elapsed(elapsed)
        switch activity {
        case .fresh:
            return ChatStatusLine(
                glyph: nil, text: "",
                detail:
                    "Enter to send · Shift+Enter for a new line · / for commands · @ for files",
                stops: false)
        case .done(let stats):
            return ChatStatusLine(
                glyph: nil, text: "", detail: "Last turn " + StatusFormat.turnSummary(stats),
                stops: false)
        case .loading(let model, let needs, let budget, let stage, let eta):
            var detail = ""
            if stage != nil || eta != nil {
                // The load sequence's words (`low_view::format::load_line`).
                detail = StatusFormat.loadDetail(stage: stage, etaMs: eta, elapsed: elapsed)
            } else if let needs, let budget {
                detail = " · needs " + StatusFormat.memory(needs, of: budget)
            }
            return ChatStatusLine(
                glyph: .spinner, text: "Loading \(model)", detail: detail, stops: true)
        case .reading(let r):
            var detail = ""
            if r.tokPerS > 0 {
                detail = " · " + StatusFormat.speed(r.tokPerS)
                if r.total > r.processed {
                    let left = Double(r.total - r.processed) / r.tokPerS
                    detail += " · about \(StatusFormat.estimate(left)) left"
                }
            }
            let text =
                "Reading \(StatusFormat.tokens(r.processed)) of \(StatusFormat.tokens(r.total)) tok"
            return ChatStatusLine(glyph: .spinnerReading, text: text, detail: detail, stops: true)
        case .waiting:
            return ChatStatusLine(
                glyph: .spinner, text: "Waiting for the model", detail: clock, stops: true)
        case .thinking:
            return ChatStatusLine(glyph: .spinner, text: "Thinking", detail: clock, stops: true)
        case .writing(let tps):
            let rate = tps.map { " · " + StatusFormat.speed($0) } ?? ""
            return ChatStatusLine(
                glyph: .spinner, text: "Writing", detail: clock + rate, stops: true)
        case .tool(let title):
            // A web search the provider runs: its row says what it searches.
            let trimmed = title.trimmingCharacters(in: .whitespaces)
            if trimmed == WebSearchWords.verb || trimmed.hasPrefix(WebSearchWords.verb + " ") {
                return ChatStatusLine(
                    glyph: .spinner, text: WebSearchWords.searching, detail: clock, stops: true)
            }
            // A command is named by itself; other tools by their whole title.
            var what = trimmed
            if let space = trimmed.firstIndex(of: " "), trimmed[..<space] == "bash" {
                what = trimmed[trimmed.index(after: space)...]
                    .trimmingCharacters(in: .whitespaces)
            }
            return ChatStatusLine(
                glyph: .spinner, text: "Running \(what)", detail: clock, stops: true)
        case .approval:
            // Counted from the phase's start, in words that change once a minute (bug 5).
            return ChatStatusLine(
                glyph: .approval, text: "Waiting for your approval",
                detail: " · " + StatusFormat.waited(elapsed), stops: false)
        case .question:
            return ChatStatusLine(
                glyph: .question, text: "Waiting for your answer", detail: "", stops: false)
        case .queued(let model, let behind, let tokens, let secs):
            var detail = ""
            if let behind { detail += " · behind \"\(behind)\"" }
            if let tokens {
                detail += " · will re-read \(StatusFormat.tokens(tokens)) tok"
                if let secs, secs > 0 { detail += ", about " + StatusFormat.estimate(secs) }
            }
            return ChatStatusLine(
                glyph: .clock, text: "Queued for \(model)", detail: detail, stops: true)
        case .approvalLent:
            return ChatStatusLine(
                glyph: .approval, text: "Waiting for your approval",
                detail: " · the model is serving another session", stops: false)
        case .compacting:
            return ChatStatusLine(glyph: .spinner, text: "Compacting", detail: clock, stops: true)
        case .agents(let c, let step):
            let waits = c.waiting > 0
            let (text, then) =
                AgentWords.status(c, step: step) ?? (c.workingWords ?? "Waiting", "")
            var detail = then.isEmpty ? "" : " · " + then
            if waits {
                // No clock while someone waits; a wait for the only one says how long.
                if c.live == c.waiting { detail += " · " + StatusFormat.waited(elapsed) }
            } else {
                detail += clock
            }
            return ChatStatusLine(
                glyph: waits ? .approval : .spinner, text: text, detail: detail, stops: !waits)
        }
    }
}

// MARK: - The context meter (5.18)

/// How full the context is: the meter's colour and cue.
public enum ContextMeterState: Hashable, Sendable {
    /// Below `warn_at`: `meter_ok`.
    case ok
    /// From `warn_at`: `meter_warn`, an `alert` glyph in `warning`, the label in `text`.
    case warning
    /// From `compact_at`: `meter_crit`, an `alert` glyph in `error`, the label in `text`.
    case critical

    /// The state of a meter. A mark of 0 is not known and never reached.
    public static func of(_ m: ContextMeter) -> ContextMeterState {
        if m.compactAt > 0 && m.used >= m.compactAt { return .critical }
        if m.warnAt > 0 && m.used >= m.warnAt { return .warning }
        return .ok
    }
}

/// What the context meter shows.
public struct ContextMeterReading: Hashable, Sendable {
    public var state: ContextMeterState
    /// The bar's fill: `used / window`, 0 to 1.
    public var fill: Double
    /// Where the 1 pt marks go, as fractions of the bar, when known.
    public var warnMark: Double?
    public var compactMark: Double?
    /// `18.2K / 64K · re-read ~2.5 min`.
    public var label: String
    /// `18.2K / 64K`: what the label keeps when the line is short of room, before the
    /// status words give any up.
    public var short: String
    /// The accessible value: `28 percent used, 18.2K of 64K tokens, re-reading takes about
    /// 2.5 minutes`.
    public var spoken: String
    /// What the tray's files will add (plan-attachments 7.7), as a share of the bar after
    /// the fill; 0 without files.
    public var pending: Double = 0
    /// Used plus pending reaches `compact_at`: the pending share is `meter_warn`.
    public var pendingCompacts = false

    /// The meter of a context. `local`: the model runs on this computer, so re-reading the
    /// context is a cost worth stating. `autoCompact`: `context.auto_compact` is on.
    public static func of(
        _ m: ContextMeter, local: Bool, autoCompact: Bool, pending: Int? = nil
    ) -> ContextMeterReading {
        let state = ContextMeterState.of(m)
        func fraction(_ n: Int) -> Double? {
            m.window > 0 ? min(max(Double(n) / Double(m.window), 0), 1) : nil
        }
        let used = StatusFormat.tokens(m.used)
        let window = StatusFormat.tokens(m.window)
        let reread: Double? =
            local && m.readTps > 0 && m.fullRereadSecs > 0 ? m.fullRereadSecs : nil
        var extra = ""
        var extraSpoken = ""
        switch state {
        case .ok:
            if let reread {
                extra = " · re-read ~" + StatusFormat.estimate(reread)
                extraSpoken = ", re-reading takes about " + StatusFormat.estimateSpoken(reread)
            }
        case .warning:
            extra = " · compacts at " + StatusFormat.tokens(m.compactAt)
            extraSpoken = ", compacts at " + StatusFormat.tokens(m.compactAt)
        case .critical:
            let next = autoCompact ? "compacting next turn" : "compact now"
            extra = " · " + next
            extraSpoken = ", " + next
        }
        let percent = StatusFormat.percent(Double(m.used), of: Double(m.window))
        let fill = fraction(m.used) ?? 0
        var reading = ContextMeterReading(
            state: state, fill: fill,
            warnMark: m.warnAt > 0 ? fraction(m.warnAt) : nil,
            compactMark: m.compactAt > 0 ? fraction(m.compactAt) : nil,
            label: "\(used) / \(window)\(extra)", short: "\(used) / \(window)",
            spoken: "\(percent) percent used, \(used) of \(window) tokens\(extraSpoken)")
        // The tray's share (plan-attachments 7.7): "18.2K + 45K / 1M", and "· compacts
        // first" when it would reach `compact_at`.
        if let pending, pending > 0 {
            let added = StatusFormat.tokens(pending)
            let compacts = m.compactAt > 0 && m.used + pending >= m.compactAt
            reading.pending = max(0, min(fraction(m.used + pending) ?? 0, 1) - fill)
            reading.pendingCompacts = compacts
            reading.short = "\(used) + \(added) / \(window)"
            reading.label = reading.short + (compacts ? " · compacts first" : "")
            reading.spoken += ", the attached files add \(added)"
        }
        return reading
    }
}

/// One row of the context popover: a non-zero category of `ContextMeter.by`.
public struct ContextCategoryRow: Hashable, Sendable, Identifiable {
    public var name: String
    public var tokens: Int
    /// Its share of the largest row, 0 to 1: the length of its bar.
    public var share: Double

    public var id: String { name }
}

/// What the context popover says (5.18).
public struct ContextSummary: Hashable, Sendable {
    /// `epoch 2`.
    public var epoch: String
    /// `18.2K of 64K tokens · 28 %`.
    public var total: String
    /// The non-zero categories, largest first.
    public var rows: [ContextCategoryRow]
    /// Lines in `small` `text_muted`: the cache and reading speed, the re-read time (local
    /// models), and what is free.
    public var facts: [String]
    /// What the confirmation of "Compact…" says (6.1.5); the sentence about time is left
    /// out for a cloud model.
    public var compactQuestion: String

    /// The names of the categories, in the order of `Categories`. The spec names six
    /// (5.18); pins, reasoning and images take the words the rest of the spec uses.
    public static func names(_ by: Categories) -> [(String, Int)] {
        [
            ("System prompt", by.system), ("Tool definitions", by.tools),
            ("Memory and summary", by.memory), ("Pinned notes", by.pins),
            ("Your messages", by.user), ("Replies", by.assistant), ("Reasoning", by.thinking),
            ("Tool results", by.toolResults), ("Images", by.images),
            ("Attached files", by.files ?? 0),
        ]
    }

    public static func of(_ m: ContextMeter, local: Bool) -> ContextSummary {
        let named = names(m.by).filter { $0.1 > 0 }
        // Largest first; equal ones keep the order of `Categories`.
        let sorted = named.enumerated().sorted {
            $0.element.1 != $1.element.1 ? $0.element.1 > $1.element.1 : $0.offset < $1.offset
        }
        let largest = Double(sorted.first?.element.1 ?? 0)
        let rows = sorted.map {
            ContextCategoryRow(
                name: $0.element.0, tokens: $0.element.1,
                share: largest > 0 ? Double($0.element.1) / largest : 0)
        }
        var facts: [String] = []
        var cache = "Cached on the server \(StatusFormat.tokens(m.cachedPrefix))"
        if local && m.readTps > 0 { cache += " · reads " + StatusFormat.speed(m.readTps) }
        facts.append(cache)
        let reread = local && m.readTps > 0 && m.fullRereadSecs > 0
        if reread {
            facts.append("Re-reading everything: about " + StatusFormat.estimate(m.fullRereadSecs))
        }
        // `free` leaves out what is kept for the reply; the popover counts it in.
        let free = StatusFormat.tokens(m.free + m.reservedOutput)
        facts.append(
            "\(free) free, \(StatusFormat.tokens(m.reservedOutput)) of it kept for the reply")
        var question = "Compact the conversation? LOW writes a summary and carries on from it."
        if reread {
            question +=
                " Re-reading everything now would take about "
                + StatusFormat.estimate(m.fullRereadSecs) + "; after compacting it takes less."
        }
        let percent = StatusFormat.percent(Double(m.used), of: Double(m.window))
        return ContextSummary(
            epoch: "epoch \(m.epoch)",
            total:
                "\(StatusFormat.tokens(m.used)) of \(StatusFormat.tokens(m.window)) tokens · \(percent) %",
            rows: rows, facts: facts, compactQuestion: question)
    }
}

// MARK: - The model

/// The chat status line and the context meter of one session (5.18): what the session is
/// doing, its speeds or cost, and how full its context is. The time in the line counts from
/// `Status.phase_since_ms` on the environment's clock; the view redraws it every
/// `tickSeconds`, and only while the line shows a time (`ticks`). Nothing here runs on a
/// timer.
@MainActor @Observable public final class StatusModel: SessionPart {
    public private(set) var status: Status?
    /// Approvals and questions waiting, oldest first: whether `waiting` is for an approval
    /// or an answer.
    public private(set) var pending: [PendingView] = []
    /// `context.auto_compact`: a full context compacts by itself next turn. The app sets
    /// it from the settings; it is on by default, as in config.toml.
    public var autoCompact = true
    /// "Open the Context tab" in the context popover: the app opens the inspector there.
    @ObservationIgnored public var onOpenContext: (@MainActor () -> Void)?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    @ObservationIgnored private let link: SessionLink

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
        link = SessionLink.of(session, env: env)
        link.status = self
    }

    public var busy: Bool { status?.busy ?? false }

    /// What the session is doing: waiting in line for its local model, or with it lent to
    /// another session while it waits for an approval, when `LocalQueues` says so.
    public var activity: ChatActivity? {
        guard let status else { return nil }
        let agents = link.agents
        let own = ChatActivity.of(
            status, pending: pending, agents: agents?.counts ?? AgentCounts(),
            step: agents?.workingStep)
        let queued = LocalQueues.of(env).activity(
            for: session, model: status.model, approval: own == .approval, meter: status.meter)
        return queued ?? own
    }

    /// When the current phase began.
    public var phaseSince: Date {
        Date(timeIntervalSince1970: Double(status?.phaseSinceMs ?? 0) / 1000)
    }

    /// The line shows a time that changes while it is on screen.
    public var ticks: Bool { activity?.showsClock ?? false }

    /// How often the line's time changes: every second, or every minute while it waits for
    /// an approval.
    public var tickSeconds: Double { activity?.tickSeconds ?? 1 }

    /// Now, on the environment's clock (the fixtures' fixed clock in tests and captures).
    public var now: Date { env.clock.now() }

    /// The left side of the line now, on the environment's clock.
    public func line() -> ChatStatusLine? { line(at: now) }

    /// The left side of the line at a moment.
    public func line(at now: Date) -> ChatStatusLine? {
        guard let activity else { return nil }
        var since = phaseSince
        // The sub-agents' time is the batch's, from when its first one started; a wait for
        // the user counts from the phase, as any wait.
        if case .agents(let c, _) = activity, c.waiting == 0,
            let start = link.agents?.batchStartMs
        {
            since = Date(timeIntervalSince1970: Double(start) / 1000)
        }
        var line = ChatStatusLine.of(activity, elapsed: now.timeIntervalSince(since))
        // Esc stops a turn only while one runs.
        line.stops = line.stops && busy
        let idle: Bool
        switch activity {
        case .fresh, .done: idle = true
        default: idle = false
        }
        line = line.withBackground(link.agents?.processStatus, idle: idle)
        switch activity {
        case .fresh, .done:
            if status?.mode == .allowAll {
                // The session's own sandbox, never the one Settings has now.
                return line.allowingEverything(sandbox: status?.sandbox)
            }
        default:
            break
        }
        return line
    }

    /// What the composer has to say instead of the line's own text: "Enter saves this line
    /// to LOW.md", "Drop to mention 2 files". Before sending, when the local model's cache
    /// holds another session's prompt, what reading this one again costs.
    public var hint: String? {
        if let h = link.composer?.statusHint { return h }
        guard let status, !status.busy else { return nil }
        return LocalQueues.of(env).cacheNote(for: session, model: status.model, meter: status.meter)
    }

    /// The hint is a warning: the `alert` glyph comes before it, and it is in `text`.
    public var hintAlerts: Bool { link.composer?.statusAlerts ?? false }

    /// The model runs on this computer.
    public var isLocal: Bool {
        guard let status else { return false }
        return status.server != nil || ModelPlace.of(status.model) == .computer
    }

    /// The right side before the meter: for a local model with known speeds "input 118
    /// tok/s · output 12.4 tok/s"; for a cloud model who pays (7.9): "$0.042", "$0.042 +"
    /// when some requests had no price, "no price", "ChatGPT plan". An older host, which
    /// does not say who pays, gets the cost when there is one.
    public var rates: String? {
        guard let status else { return nil }
        let stats = status.stats
        let speeds = StatusFormat.speeds(input: stats.lastReadTps, output: stats.lastGenTps)
        if status.billing == nil || status.billing == .unknown {
            if isLocal { return speeds }
            return stats.costUsd > 0 ? StatusFormat.money(stats.costUsd) : nil
        }
        let words = UsageWords.sessionCost(stats, billing: status.billing, price: status.price)
        return words.status ?? (status.billing == .local || isLocal ? speeds : nil)
    }

    /// The context meter.
    public var meter: ContextMeterReading? {
        status.map {
            ContextMeterReading.of(
                $0.meter, local: isLocal, autoCompact: autoCompact,
                pending: link.composer?.pendingTokens)
        }
    }

    /// The context popover.
    public var context: ContextSummary? {
        status.map { ContextSummary.of($0.meter, local: isLocal) }
    }

    /// "Compact" in the context popover, after it asked.
    public func compact() async throws {
        try await client.op(session, .command(.compact))
    }

    public func reset(_ state: SessionState) {
        status = state.status
        pending = state.pending
    }

    public func apply(_ update: SessionUpdate) {
        if let status = update.status { self.status = status }
        if let pending = update.pending { self.pending = pending }
    }
}
