import Foundation

/// What keeps a session from going on as it is (`Status.problem`): one per row of
/// ui-spec.md 6.11 that has a session banner or an error block, with the facts its words
/// need. `model` is the local id.
public enum SessionProblem: Codable, Hashable, Sendable {
    /// "bonsai-2.5-27b could not be loaded.", with the server log's last lines.
    case loadFailed(model: String, logTail: [String] = [])
    /// "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available.", then
    /// one row per remedy, in order.
    case noMemory(model: String, neededMb: Int, availableMb: Int, remedies: [MemoryRemedy] = [])
    /// "The model stopped (exit code 137). … It will re-read 18K tokens, about 2.5 min, when
    /// it starts again."
    case modelStopped(
        model: String, exitCode: Int? = nil, rereadTokens: Int, rereadSecs: Int? = nil)
    /// "No connection to api.anthropic.com."
    case offline(provider: String, host: String)
    /// "Anthropic rejected the key (401)."
    case keyRejected(provider: String, status: Int? = nil)
    /// "llama.cpp was not found. Local models need it."
    case llamaMissing
    /// "The context is full. Compact it to continue."
    case contextFull
    /// "The folder ~/code/api-server was not found."
    case folderMissing(path: String)
    /// A problem this client does not know (from a newer host): no banner.
    case unknown(kind: String)

    enum Keys: String, CodingKey {
        case kind
        case model
        case logTail = "log_tail"
        case neededMb = "needed_mb"
        case availableMb = "available_mb"
        case remedies
        case exitCode = "exit_code"
        case rereadTokens = "reread_tokens"
        case rereadSecs = "reread_secs"
        case provider
        case host
        case status
        case path
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "load_failed":
            self = .loadFailed(
                model: try c.decode(String.self, forKey: .model),
                logTail: try c.decodeIfPresent([String].self, forKey: .logTail) ?? [])
        case "no_memory":
            self = .noMemory(
                model: try c.decode(String.self, forKey: .model),
                neededMb: try c.decode(Int.self, forKey: .neededMb),
                availableMb: try c.decode(Int.self, forKey: .availableMb),
                remedies: try c.decodeIfPresent([MemoryRemedy].self, forKey: .remedies) ?? [])
        case "model_stopped":
            self = .modelStopped(
                model: try c.decode(String.self, forKey: .model),
                exitCode: try c.decodeIfPresent(Int.self, forKey: .exitCode),
                rereadTokens: try c.decode(Int.self, forKey: .rereadTokens),
                rereadSecs: try c.decodeIfPresent(Int.self, forKey: .rereadSecs))
        case "offline":
            self = .offline(
                provider: try c.decode(String.self, forKey: .provider),
                host: try c.decode(String.self, forKey: .host))
        case "key_rejected":
            self = .keyRejected(
                provider: try c.decode(String.self, forKey: .provider),
                status: try c.decodeIfPresent(Int.self, forKey: .status))
        case "llama_missing":
            self = .llamaMissing
        case "context_full":
            self = .contextFull
        case "folder_missing":
            self = .folderMissing(path: try c.decode(String.self, forKey: .path))
        default:
            self = .unknown(kind: kind)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .loadFailed(let model, let logTail):
            try c.encode("load_failed", forKey: .kind)
            try c.encode(model, forKey: .model)
            if !logTail.isEmpty { try c.encode(logTail, forKey: .logTail) }
        case .noMemory(let model, let neededMb, let availableMb, let remedies):
            try c.encode("no_memory", forKey: .kind)
            try c.encode(model, forKey: .model)
            try c.encode(neededMb, forKey: .neededMb)
            try c.encode(availableMb, forKey: .availableMb)
            if !remedies.isEmpty { try c.encode(remedies, forKey: .remedies) }
        case .modelStopped(let model, let exitCode, let rereadTokens, let rereadSecs):
            try c.encode("model_stopped", forKey: .kind)
            try c.encode(model, forKey: .model)
            try c.encodeIfPresent(exitCode, forKey: .exitCode)
            try c.encode(rereadTokens, forKey: .rereadTokens)
            try c.encodeIfPresent(rereadSecs, forKey: .rereadSecs)
        case .offline(let provider, let host):
            try c.encode("offline", forKey: .kind)
            try c.encode(provider, forKey: .provider)
            try c.encode(host, forKey: .host)
        case .keyRejected(let provider, let status):
            try c.encode("key_rejected", forKey: .kind)
            try c.encode(provider, forKey: .provider)
            try c.encodeIfPresent(status, forKey: .status)
        case .llamaMissing:
            try c.encode("llama_missing", forKey: .kind)
        case .contextFull:
            try c.encode("context_full", forKey: .kind)
        case .folderMissing(let path):
            try c.encode("folder_missing", forKey: .kind)
            try c.encode(path, forKey: .path)
        case .unknown(let kind):
            try c.encode(kind, forKey: .kind)
        }
    }
}

/// One way to make a local model fit (ui-spec.md 6.11, "Not enough memory").
public enum MemoryRemedy: Codable, Hashable, Sendable {
    /// "Use a 32K context (needs 8.9 GB)".
    case context(ctx: Int, neededMb: Int)
    /// "Use a q8_0 KV cache (needs 9.6 GB)".
    case kvCache(kv: String, neededMb: Int)
    /// "Pick a smaller file".
    case smallerFile
    /// "Close other applications, then try again".
    case closeApps
    /// A remedy this client does not know: leave its row out.
    case unknown(kind: String)

    enum Keys: String, CodingKey {
        case kind
        case ctx
        case kv
        case neededMb = "needed_mb"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "context":
            self = .context(
                ctx: try c.decode(Int.self, forKey: .ctx),
                neededMb: try c.decode(Int.self, forKey: .neededMb))
        case "kv_cache":
            self = .kvCache(
                kv: try c.decode(String.self, forKey: .kv),
                neededMb: try c.decode(Int.self, forKey: .neededMb))
        case "smaller_file":
            self = .smallerFile
        case "close_apps":
            self = .closeApps
        default:
            self = .unknown(kind: kind)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .context(let ctx, let neededMb):
            try c.encode("context", forKey: .kind)
            try c.encode(ctx, forKey: .ctx)
            try c.encode(neededMb, forKey: .neededMb)
        case .kvCache(let kv, let neededMb):
            try c.encode("kv_cache", forKey: .kind)
            try c.encode(kv, forKey: .kv)
            try c.encode(neededMb, forKey: .neededMb)
        case .smallerFile:
            try c.encode("smaller_file", forKey: .kind)
        case .closeApps:
            try c.encode("close_apps", forKey: .kind)
        case .unknown(let kind):
            try c.encode(kind, forKey: .kind)
        }
    }
}

/// config.toml does not read, so the host runs on defaults: "config.toml has an error on
/// line 14: expected a string." (`Hello.configProblem`, `AppEvent.configProblem`).
public struct ConfigProblem: Codable, Hashable, Sendable {
    /// The file as the user writes it: `~/.config/low/config.toml`.
    public var file: String
    /// The line the error is on, when the parser says.
    public var line: Int?
    /// What is wrong, e.g. `expected a string`.
    public var message: String

    public init(file: String, line: Int? = nil, message: String) {
        self.file = file
        self.line = line
        self.message = message
    }
}
