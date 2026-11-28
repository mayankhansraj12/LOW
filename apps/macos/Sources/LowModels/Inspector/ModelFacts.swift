import Foundation
import LowProtocol

/// What the Model tab shows (ui-spec 6.1.5): the model the session runs on, and the
/// session's totals.
public struct ModelFacts: Equatable, Sendable {
    /// The model's name without its provider: "granite-4.2-3b".
    public var name: String
    /// The provider, for the quiet chip: "local", "anthropic".
    public var provider: String
    /// "Effort: medium"; `nil` for a level this client does not know.
    public var effort: String?
    /// The model runs on this computer.
    public var isLocal: Bool
    /// A local model's state chip: "Ready", "Loading", or "Stopped" while it has no
    /// server (it loads when a message needs it).
    public var state: String?
    /// A local model: "port 41231 · 32.8K context", then "· q8_0 KV cache" when its
    /// running server says. A cloud model: the window LOW uses, "200K context".
    public var detail: String?
    /// A local model's running server's memory, for the memory-fit bar (5.10); `nil`: no
    /// bar.
    public var memory: ModelsModel.MemoryParts?
    /// "1 other session is waiting for this model"; `nil` when none is.
    public var waiting: String?
    /// A local model's last speeds: "Reads 413 tok/s", "Writes 46.7 tok/s".
    public var speeds: [String]
    /// A cloud model: who pays and the session's cost (7.9), "$0.042", "Included in your
    /// ChatGPT plan", "No price for this model".
    public var cost: String?
    /// The "This session" card: turns, requests, tokens, time, cost and folder.
    public var session: [ContextFacts.Fact]
    /// The session's id, shown in the mono font with a copy button.
    public var sessionID: String
    /// What "Copy resume command" copies.
    public var resumeCommand: String

    /// - Parameter running: the session's local model's server in the model overview
    ///   (`models.overview`, 11.4 D8), when it runs: its memory, KV cache type and queue.
    public init(status: Status, session id: SessionID, cwd: String, running: RunningServer? = nil) {
        typealias W = InspectorWords
        let ref = ModelRef(status.model)
        name = ref?.model ?? status.model
        provider = ref?.provider ?? ""
        effort = ModelFacts.effort(status.reasoning)
        isLocal = ModelFacts.isLocal(status)
        let stats = status.stats
        if isLocal {
            state =
                status.loading != nil
                ? "Loading" : status.server.map { $0.ready ? "Ready" : "Loading" } ?? "Stopped"
            let kv = running?.memory?.kv ?? ""
            detail = status.server.map {
                "port \($0.port) · \(W.tokens($0.ctx)) context"
                    + (kv.isEmpty ? "" : " · \(kv) KV cache")
            }
            memory = running?.memory.map(ModelsModel.MemoryParts.init)
            waiting = ModelFacts.waiting((running?.queued ?? []).filter { $0 != id }.count)
            var speeds: [String] = []
            if let read = stats.lastReadTps { speeds.append("Reads \(W.speed(read))") }
            if let gen = stats.lastGenTps { speeds.append("Writes \(W.speed(gen))") }
            self.speeds = speeds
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
        let usage = stats.usage
        var read =
            "\(W.tokens(usage.input + usage.cacheRead + usage.cacheWrite)) · "
            + "\(W.tokens(usage.cacheRead)) from cache"
        if usage.cacheWrite > 0 { read += " · \(W.tokens(usage.cacheWrite)) written to cache" }
        var rows = [
            ContextFacts.Fact("Turns", W.count(stats.turns)),
            ContextFacts.Fact("Requests", W.count(stats.requests)),
            ContextFacts.Fact("Tokens read", read),
            ContextFacts.Fact("Tokens written", W.tokens(usage.output)),
        ]
        if let reasoning = usage.reasoning, reasoning > 0 {
            rows.append(ContextFacts.Fact("Reasoning tokens", W.tokens(reasoning)))
        }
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
        sessionID = id.rawValue
        resumeCommand = ModelFacts.resumeCommand(id)
    }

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
