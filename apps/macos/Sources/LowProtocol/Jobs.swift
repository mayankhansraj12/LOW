import Foundation

/// Work for the host to run in the background.
public enum JobSpec: Codable, Hashable, Sendable {
    /// Download a GGUF model and add it to config.toml. `spec` is a catalog id,
    /// `owner/repo`, `owner/repo:QUANT` or a huggingface.co link; `file` picks one file.
    case pull(spec: String, file: String? = nil)
    /// Ask a provider whether an API key works. The key goes to the host once; the host
    /// never sends it back, so specs from the host have `key == nil`.
    case validateKey(provider: String, key: String? = nil)
    /// The models a provider offers, or an OpenAI-compatible server at an address.
    case listModels(provider: String)
    case unknown(kind: String)

    enum Keys: String, CodingKey {
        case kind
        case spec
        case file
        case provider
        case key
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        let kind = try c.decode(String.self, forKey: .kind)
        switch kind {
        case "pull":
            self = .pull(
                spec: try c.decode(String.self, forKey: .spec),
                file: try c.decodeIfPresent(String.self, forKey: .file))
        case "validate_key":
            self = .validateKey(
                provider: try c.decode(String.self, forKey: .provider),
                key: try c.decodeIfPresent(String.self, forKey: .key))
        case "list_models":
            self = .listModels(provider: try c.decode(String.self, forKey: .provider))
        default:
            self = .unknown(kind: kind)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .pull(let spec, let file):
            try c.encode("pull", forKey: .kind)
            try c.encode(spec, forKey: .spec)
            try c.encodeIfPresent(file, forKey: .file)
        case .validateKey(let provider, let key):
            try c.encode("validate_key", forKey: .kind)
            try c.encode(provider, forKey: .provider)
            try c.encodeIfPresent(key, forKey: .key)
        case .listModels(let provider):
            try c.encode("list_models", forKey: .kind)
            try c.encode(provider, forKey: .provider)
        case .unknown(let kind):
            try c.encode(kind, forKey: .kind)
        }
    }
}

public enum JobState: String, WireEnum {
    case queued
    case running
    case done
    case failed
    /// A cancelled download resumes when started again.
    case cancelled
    case unknown

    public var isFinished: Bool { self == .done || self == .failed || self == .cancelled }
}

/// A job as the app shows it. `job.event` sends the whole job each time it changes.
public struct Job: Codable, Hashable, Sendable, Identifiable {
    public var id: JobID
    public var spec: JobSpec
    public var title: String
    public var state: JobState
    /// Progress (bytes for downloads); never goes down within a job.
    public var done: Int
    /// 0 when not known yet.
    public var total: Int
    /// What it is doing now.
    public var note: String?
    /// How it ended, for people.
    public var message: String?
    /// What a finished job produced.
    public var result: JobResult?
    /// Unix seconds.
    public var started: Int
    public var updated: Int

    public init(
        id: JobID, spec: JobSpec, title: String, state: JobState, done: Int = 0,
        total: Int = 0, note: String? = nil, message: String? = nil,
        result: JobResult? = nil, started: Int, updated: Int
    ) {
        self.id = id
        self.spec = spec
        self.title = title
        self.state = state
        self.done = done
        self.total = total
        self.note = note
        self.message = message
        self.result = result
        self.started = started
        self.updated = updated
    }

    /// 0 to 1, or `nil` while the total is not known.
    public var fraction: Double? { total > 0 ? min(1, Double(done) / Double(total)) : nil }
}

public enum JobResult: Codable, Hashable, Sendable {
    case pull(PulledModel)
    case validateKey(KeyCheckResult)
    case listModels(ModelList)
    case unknown(kind: String)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        let kind = try c.decode(String.self, forKey: AnyKey("kind"))
        switch kind {
        case "pull": self = .pull(try PulledModel(from: decoder))
        case "validate_key": self = .validateKey(try KeyCheckResult(from: decoder))
        case "list_models": self = .listModels(try ModelList(from: decoder))
        default: self = .unknown(kind: kind)
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: AnyKey.self)
        switch self {
        case .pull(let r):
            try c.encode("pull", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .validateKey(let r):
            try c.encode("validate_key", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .listModels(let r):
            try c.encode("list_models", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .unknown(let kind):
            try c.encode(kind, forKey: AnyKey("kind"))
        }
    }
}

public struct PulledModel: Codable, Hashable, Sendable {
    /// `local/<id>`, once the model is in config.toml.
    public var model: String?
    public var path: String
    public var bytes: Int
    /// Bytes fetched by this run (fewer than `bytes` after a resume).
    public var fetched: Int
    /// The Hugging Face page of the file, at the commit it came from.
    public var source: String

    public init(model: String?, path: String, bytes: Int, fetched: Int, source: String) {
        self.model = model
        self.path = path
        self.bytes = bytes
        self.fetched = fetched
        self.source = source
    }
}

public enum KeyCheck: String, WireEnum {
    case works
    /// The provider refused it (HTTP 401 or 403).
    case rejected
    /// Offline, or another answer from the provider.
    case unknown
}

public struct KeyCheckResult: Codable, Hashable, Sendable {
    public var provider: String
    public var check: KeyCheck
    /// Models the key can use, when the check listed them.
    public var models: [String]

    public init(provider: String, check: KeyCheck, models: [String] = []) {
        self.provider = provider
        self.check = check
        self.models = models
    }
}

public struct ModelList: Codable, Hashable, Sendable {
    public var provider: String
    /// For a server address: the base URL that answered.
    public var baseUrl: String?
    public var models: [ListedModel]
    /// The suggested model, as an index into `models`.
    public var `default`: Int?

    public init(
        provider: String, baseUrl: String? = nil, models: [ListedModel], default: Int? = nil
    ) {
        self.provider = provider
        self.baseUrl = baseUrl
        self.models = models
        self.default = `default`
    }

    enum CodingKeys: String, CodingKey {
        case provider
        case baseUrl = "base_url"
        case models
        case `default`
    }
}

public struct ListedModel: Codable, Hashable, Sendable {
    public var id: String
    public var name: String?
    /// More about it, e.g. prices.
    public var detail: String?

    public init(id: String, name: String? = nil, detail: String? = nil) {
        self.id = id
        self.name = name
        self.detail = detail
    }
}

public struct JobStart: Codable, Hashable, Sendable {
    public var spec: JobSpec
    public init(spec: JobSpec) { self.spec = spec }
}

public struct JobStarted: Codable, Hashable, Sendable {
    public var job: Job
    public init(job: Job) { self.job = job }
}

public struct JobRef: Codable, Hashable, Sendable {
    public var job: JobID
    public init(job: JobID) { self.job = job }
}

public struct JobList: Codable, Hashable, Sendable {
    public var jobs: [Job]
    public init(jobs: [Job]) { self.jobs = jobs }
}
