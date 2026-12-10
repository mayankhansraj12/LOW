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
    /// Sign in to a provider that signs in (`chatgpt`) in the system browser. `consent`
    /// asks for plan use again; `fresh` registers LOW again. No secret travels either way.
    case signIn(provider: String, consent: Bool = false, fresh: Bool = false)
    /// Revoke the provider's tokens, then forget them.
    case signOut(provider: String)
    /// Measure a local model's speeds (`model`: its id in config.toml) and write them to
    /// config.toml. It waits for the model like a session's turn.
    case bench(model: String)
    /// Read the usage of sessions saved before LOW kept each request into the usage history.
    case usageImport
    /// Download the latest LOW, check it and get it ready; it is put in place when LOW
    /// quits or restarts (`app.update_restart`). One at a time.
    case update
    case unknown(kind: String)

    enum Keys: String, CodingKey {
        case kind
        case spec
        case file
        case provider
        case key
        case consent
        case fresh
        case model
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
        case "sign_in":
            self = .signIn(
                provider: try c.decode(String.self, forKey: .provider),
                consent: try c.decodeIfPresent(Bool.self, forKey: .consent) ?? false,
                fresh: try c.decodeIfPresent(Bool.self, forKey: .fresh) ?? false)
        case "sign_out":
            self = .signOut(provider: try c.decode(String.self, forKey: .provider))
        case "bench":
            self = .bench(model: try c.decode(String.self, forKey: .model))
        case "usage_import":
            self = .usageImport
        case "update":
            self = .update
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
        case .signIn(let provider, let consent, let fresh):
            try c.encode("sign_in", forKey: .kind)
            try c.encode(provider, forKey: .provider)
            // Left out when false, as the host writes them.
            if consent { try c.encode(true, forKey: .consent) }
            if fresh { try c.encode(true, forKey: .fresh) }
        case .signOut(let provider):
            try c.encode("sign_out", forKey: .kind)
            try c.encode(provider, forKey: .provider)
        case .bench(let model):
            try c.encode("bench", forKey: .kind)
            try c.encode(model, forKey: .model)
        case .usageImport:
            try c.encode("usage_import", forKey: .kind)
        case .update:
            try c.encode("update", forKey: .kind)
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
    /// Downloads: the transfer rate in bytes a second, smoothed by the host.
    public var rate: Int?
    /// A sign-in's page for the system browser, opened once per job: an address on this
    /// computer that forwards to the provider. It never holds a token.
    public var openUrl: String?
    /// How it ended, for people.
    public var message: String?
    /// What a finished job produced.
    public var result: JobResult?
    /// Unix seconds.
    public var started: Int
    public var updated: Int

    public init(
        id: JobID, spec: JobSpec, title: String, state: JobState, done: Int = 0,
        total: Int = 0, note: String? = nil, openUrl: String? = nil, message: String? = nil,
        result: JobResult? = nil, started: Int, updated: Int, rate: Int? = nil
    ) {
        self.id = id
        self.spec = spec
        self.title = title
        self.state = state
        self.done = done
        self.total = total
        self.note = note
        self.rate = rate
        self.openUrl = openUrl
        self.message = message
        self.result = result
        self.started = started
        self.updated = updated
    }

    enum CodingKeys: String, CodingKey {
        case id
        case spec
        case title
        case state
        case done
        case total
        case note
        case rate
        case openUrl = "open_url"
        case message
        case result
        case started
        case updated
    }

    /// 0 to 1, or `nil` while the total is not known.
    public var fraction: Double? { total > 0 ? min(1, Double(done) / Double(total)) : nil }
}

public enum JobResult: Codable, Hashable, Sendable {
    case pull(PulledModel)
    case validateKey(KeyCheckResult)
    case listModels(ModelList)
    case signIn(SignInResult)
    case signOut(SignOutResult)
    case bench(BenchResult)
    case usageImport(UsageImportResult)
    case update(UpdateDone)
    case unknown(kind: String)

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: AnyKey.self)
        let kind = try c.decode(String.self, forKey: AnyKey("kind"))
        switch kind {
        case "pull": self = .pull(try PulledModel(from: decoder))
        case "validate_key": self = .validateKey(try KeyCheckResult(from: decoder))
        case "list_models": self = .listModels(try ModelList(from: decoder))
        case "sign_in": self = .signIn(try SignInResult(from: decoder))
        case "sign_out": self = .signOut(try SignOutResult(from: decoder))
        case "bench": self = .bench(try BenchResult(from: decoder))
        case "usage_import": self = .usageImport(try UsageImportResult(from: decoder))
        case "update": self = .update(try UpdateDone(from: decoder))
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
        case .signIn(let r):
            try c.encode("sign_in", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .signOut(let r):
            try c.encode("sign_out", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .bench(let r):
            try c.encode("bench", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .usageImport(let r):
            try c.encode("usage_import", forKey: AnyKey("kind"))
            try r.encode(to: encoder)
        case .update(let r):
            try c.encode("update", forKey: AnyKey("kind"))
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

/// Whether a provider that signs in can be used.
public enum SignInState: String, WireEnum {
    /// Nobody has signed in.
    case none
    /// Signed out: the registration is kept, the tokens are gone.
    case signedOut = "signed_out"
    /// The sign-in expired or was disconnected; signing in again fixes it.
    case expired
    case signedIn = "signed_in"
    case unknown
}

/// Who is signed in to a provider that signs in. Never holds a token.
public struct Account: Codable, Hashable, Sendable {
    public var state: SignInState
    /// What to call the account: its email, with the provider id when that is not
    /// `chatgpt`.
    public var label: String?
    public var email: String?
    /// The sign-in allows requests on the user's ChatGPT plan.
    public var planUsage: Bool

    public init(
        state: SignInState, label: String? = nil, email: String? = nil, planUsage: Bool = false
    ) {
        self.state = state
        self.label = label
        self.email = email
        self.planUsage = planUsage
    }

    enum CodingKeys: String, CodingKey {
        case state
        case label
        case email
        case planUsage = "plan_usage"
    }
}

public struct SignInResult: Codable, Hashable, Sendable {
    public var provider: String
    public var account: Account
    /// The first sign-in that allows plan use: say "You're using your ChatGPT plan" once.
    public var firstTime: Bool

    public init(provider: String, account: Account, firstTime: Bool = false) {
        self.provider = provider
        self.account = account
        self.firstTime = firstTime
    }

    enum CodingKeys: String, CodingKey {
        case provider
        case account
        case firstTime = "first_time"
    }
}

public struct SignOutResult: Codable, Hashable, Sendable {
    public var provider: String
    /// The provider confirmed it; when false the tokens are still gone from this computer.
    public var revoked: Bool
    public var account: Account

    public init(provider: String, revoked: Bool, account: Account) {
        self.provider = provider
        self.revoked = revoked
        self.account = account
    }
}

/// What an `update` job got ready: the version, put in place when LOW quits or restarts,
/// and a command the user runs to finish when LOW cannot put it in place itself.
public struct UpdateDone: Codable, Hashable, Sendable {
    public var version: String
    public var command: String?

    public init(version: String, command: String? = nil) {
        self.version = version
        self.command = command
    }
}

/// What a `bench` job measured, in tokens a second, as written to config.toml.
public struct BenchResult: Codable, Hashable, Sendable {
    /// The local model id.
    public var model: String
    public var readTPS: Double
    public var genTPS: Double

    public init(model: String, readTPS: Double, genTPS: Double) {
        self.model = model
        self.readTPS = readTPS
        self.genTPS = genTPS
    }

    enum CodingKeys: String, CodingKey {
        case model
        case readTPS = "read_tps"
        case genTPS = "gen_tps"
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
