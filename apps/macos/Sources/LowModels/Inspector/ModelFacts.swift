import Foundation
import LowProtocol

/// What the Model tab shows (ui-spec 6.1.5): the model the session runs on, and the
/// session's totals.
public struct ModelFacts: Equatable, Sendable {
    /// A stat tile of "This session" (5.10, D2-09): its value `nil` when not known ("—").
    public struct Tile: Equatable, Sendable, Identifiable {
        public var label: String
        public var value: String?
        /// The line under the value: "48K cached".
        public var note: String
        /// The Input tile's cached share, 0 to 1, for its 4 pt bar.
        public var share: Double?
        public var id: String { label }
    }

    /// A part of the time bar: reading, writing or tools.
    public struct TimePart: Equatable, Sendable, Identifiable {
        public var label: String
        public var ms: Int
        /// "3.2 s".
        public var shown: String
        public var id: String { label }
    }

    /// What an unknown fact reads (`low_view::format::UNKNOWN`): never 0, never "Stopped".
    public static let unknown = "\u{2014}"

    /// The model's name without its provider: "granite-4.2-3b".
    public var name: String
    /// The provider, for the quiet chip: "local", "anthropic".
    public var provider: String
    /// "Effort: medium"; `nil` for a level this client does not know.
    public var effort: String?
    /// The model runs on this computer.
    public var isLocal: Bool
    /// A local model's state chip: "Ready", "Loading", or "Stopped" while it has no
    /// server (it loads when a message needs it). Without a server, the app's model
    /// overview says whether it runs; when neither knows, "—" (bug 14).
    public var state: String?
    /// A local model: "port 41231 · 32.8K context", then "· q8_0 KV cache" when its
    /// running server says. A cloud model: the window LOW uses, "200K context".
    public var detail: String?
    /// A local model's running server's memory, for the memory-fit bar (5.10); `nil`: no
    /// bar.
    public var memory: ModelsModel.MemoryParts?
    /// "1 other session is waiting for this model"; `nil` when none is.
    public var waiting: String?
    /// A local model's last speeds: "Input 413 tok/s", "Output 46.7 tok/s".
    public var speeds: [String]
    /// A cloud model: who pays and the session's cost (7.9), "$0.042", "Included in your
    /// ChatGPT plan", "No price for this model".
    public var cost: String?
    /// The "This session" card: turns, requests, tokens, time, cost and folder.
    public var session: [ContextFacts.Fact]
    /// "This session" as the tab draws it (D2-09): a 2 x 2 grid of turns, requests, input
    /// (with the cached share) and output.
    public var tiles: [Tile]
    /// The time bar: reading, writing and tools; empty while none was spent.
    public var time: [TimePart]
    /// The rows after the grid and the time bar: cache writes and reasoning when there
    /// are any, cost, price and folder.
    public var details: [ContextFacts.Fact]
    /// The session's id, shown in the mono font with a copy button.
    public var sessionID: String
    /// What "Copy resume command" copies.
    public var resumeCommand: String

    /// - Parameters:
    ///   - running: the session's local model's server in the model overview
    ///     (`models.overview`, 11.4 D8), when it runs: its memory, KV cache type and queue.
    ///   - overviewKnown: whether the app has the model overview, so a local model with no
    ///     server and none running there is known to be stopped; else its state is "—".
    public init(
        status: Status, session id: SessionID, cwd: String, running: RunningServer? = nil,
        overviewKnown: Bool = true
    ) {
        typealias W = InspectorWords
        let ref = ModelRef(status.model)
        name = ref?.model ?? status.model
        provider = ref?.provider ?? ""
        effort = ModelFacts.effort(status.reasoning)
        isLocal = ModelFacts.isLocal(status)
        let stats = status.stats
        if isLocal {
            state = ModelFacts.localState(
                status, running: running != nil, overviewKnown: overviewKnown)
            let kv = running?.memory?.kv ?? ""
            detail = status.server.map {
                "port \($0.port) · \(W.tokens($0.ctx)) context"
                    + (kv.isEmpty ? "" : " · \(kv) KV cache")
            }
            memory = running?.memory.map(ModelsModel.MemoryParts.init)
            waiting = ModelFacts.waiting((running?.queued ?? []).filter { $0 != id }.count)
            speeds = StatusFormat.speedFacts(input: stats.lastReadTps, output: stats.lastGenTps)
                .map { "\($0.label) \($0.value)" }
            cost = nil
        } else {
            state = nil
            memory = nil
            waiting = nil
            detail = status.meter.window > 0 ? "\(W.tokens(status.meter.window)) context" : nil
            speeds = []
            cost = nil
        }
        // Who pays (7.9); an older host, which does not say, words it as before.
        let words: String? =
            switch status.billing {
            case nil, .unknown: isLocal ? nil : W.money(stats.costUsd)
            default:
                UsageWords.sessionCost(stats, billing: status.billing, price: status.price)
                    .inspector
            }
        if !isLocal { cost = words }
        var rows = [
            ContextFacts.Fact("Turns", W.count(stats.turns)),
            ContextFacts.Fact("Requests", W.count(stats.requests)),
        ]
        rows += StatusFormat.tokenFacts(stats.usage).map { ContextFacts.Fact($0.label, $0.value) }
        rows += [
            ContextFacts.Fact("Time reading", W.took(ms: ModelFacts.ms(stats.readMs))),
            ContextFacts.Fact("Time writing", W.took(ms: ModelFacts.ms(stats.genMs))),
            ContextFacts.Fact("Time in tools", W.took(ms: stats.toolMs)),
        ]
        if let words { rows.append(ContextFacts.Fact("Cost", words)) }
        if let price = status.price, status.billing == .metered {
            rows.append(ContextFacts.Fact("Price", UsageWords.price(price)))
        }
        if !cwd.isEmpty { rows.append(ContextFacts.Fact("Folder", cwd)) }
        session = rows

        let u = stats.usage
        let input = u.input + u.cacheRead + u.cacheWrite
        func known(_ n: Int, _ words: (Int) -> String) -> String? { n > 0 ? words(n) : nil }
        tiles = [
            Tile(label: "Turns", value: known(stats.turns, W.count), note: "", share: nil),
            Tile(label: "Requests", value: known(stats.requests, W.count), note: "", share: nil),
            Tile(
                label: "Input", value: known(input, W.tokens),
                note: u.cacheRead > 0 ? "\(W.tokens(u.cacheRead)) cached" : "",
                share: input > 0 ? Double(u.cacheRead) / Double(input) : nil),
            Tile(label: "Output", value: known(u.output, W.tokens), note: "", share: nil),
        ]
        let parts = [
            ("Reading", ModelFacts.ms(stats.readMs)), ("Writing", ModelFacts.ms(stats.genMs)),
            ("Tools", max(0, stats.toolMs)),
        ]
        time =
            parts.allSatisfy({ $0.1 == 0 })
            ? [] : parts.map { TimePart(label: $0.0, ms: $0.1, shown: W.took(ms: $0.1)) }
        var details = StatusFormat.tokenFacts(stats.usage).dropFirst(2).map {
            ContextFacts.Fact($0.label, $0.value)
        }
        if let words { details.append(ContextFacts.Fact("Cost", words)) }
        if let price = status.price, status.billing == .metered {
            details.append(ContextFacts.Fact("Price", UsageWords.price(price)))
        }
        if !cwd.isEmpty { details.append(ContextFacts.Fact("Folder", cwd)) }
        self.details = details
        sessionID = id.rawValue
        resumeCommand = ModelFacts.resumeCommand(id)
    }

    /// A local model's state: "Loading" while it loads, "Ready" with a ready server, and
    /// without one the app's overview: "Ready" when it runs there, "Stopped" when the
    /// overview is known and it does not, else "—".
    public static func localState(_ status: Status, running: Bool, overviewKnown: Bool) -> String {
        if status.loading != nil { return "Loading" }
        if let server = status.server { return server.ready ? "Ready" : "Loading" }
        if running { return "Ready" }
        return overviewKnown ? "Stopped" : unknown
    }

    /// The tiles' value as drawn: "—" when not known.
    public static func shown(_ value: String?) -> String { value ?? unknown }

    /// "1 other session is waiting for this model", "2 other sessions are waiting for this
    /// model"; `nil` for none.
    public static func waiting(_ others: Int) -> String? {
        switch others {
        case ...0: nil
        case 1: "1 other session is waiting for this model"
        default: "\(others) other sessions are waiting for this model"
        }
    }

    /// The command that resumes a session in a terminal (6.1.2): `low --resume <id>`.
    public static func resumeCommand(_ id: SessionID) -> String {
        "low --resume \(id.rawValue)"
    }

    /// The model runs on this computer: a local server is behind the session, or the model
    /// is one of `local/`.
    public static func isLocal(_ status: Status) -> Bool {
        status.server != nil || ModelRef(status.model)?.provider == "local"
    }

    /// A local model's id in config.toml (`granite-4.2-3b`): the server's, or the model's
    /// own when it is one of `local/`. `nil` for any other model.
    public static func localID(_ status: Status) -> String? {
        if let server = status.server { return server.model }
        guard let ref = ModelRef(status.model), ref.provider == "local" else { return nil }
        return ref.model
    }

    /// The effort as the effort picker names it (5.17), "Effort: extra high"; `nil` is the
    /// provider's default.
    public static func effort(_ level: ReasoningLevel?) -> String? {
        let word: String? =
            switch level {
            case nil: "default"
            case .off: "off"
            case .low: "low"
            case .medium: "medium"
            case .high: "high"
            case .xhigh: "extra high"
            case .max: "max"
            case .unknown: nil
            }
        return word.map { "Effort: \($0)" }
    }

    /// Where a cloud model's key comes from, as Settings › Providers words it (6.4).
    public static func key(_ status: KeyStatus) -> String? {
        switch status.source {
        case .keychain: "Key in the keychain"
        case .env:
            status.env.map { "Key from \($0) in your environment" } ?? "Key from your environment"
        case .file: "Key in credentials.toml"
        case .missing: "No key"
        case .unknown: nil
        }
    }

    private static func ms(_ v: Double) -> Int {
        v.isFinite ? Int(min(max(v, 0), 1e15).rounded()) : 0
    }
}
