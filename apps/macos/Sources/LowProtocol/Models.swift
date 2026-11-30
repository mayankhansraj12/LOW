import Foundation

/// `models.overview`: this machine, the local models, the running servers and the catalog.
public struct ModelsOverview: Codable, Hashable, Sendable {
    public var machine: Machine
    public var installed: [InstalledModel]
    public var running: [RunningServer]
    public var catalog: [CatalogEntry]

    public init(
        machine: Machine, installed: [InstalledModel] = [], running: [RunningServer] = [],
        catalog: [CatalogEntry] = []
    ) {
        self.machine = machine
        self.installed = installed
        self.running = running
        self.catalog = catalog
    }
}

public struct Machine: Codable, Hashable, Sendable {
    public var os: String
    public var osVersion: String
    public var arch: String
    public var cpu: String
    public var cpuThreads: Int
    public var ramTotalMb: Int
    public var ramAvailableMb: Int
    public var appleSilicon: Bool
    public var gpus: [Gpu]
    /// Memory a local model may use, after the headroom left for the system.
    public var budgetMb: Int
    /// The llama-server LOW would start, if one was found.
    public var serverBinary: String?
    /// That server's version as the machine line shows it, e.g. `b6123`; `nil` when unknown.
    public var serverVersion: String?

    public init(
        os: String, osVersion: String, arch: String, cpu: String, cpuThreads: Int,
        ramTotalMb: Int, ramAvailableMb: Int, appleSilicon: Bool, gpus: [Gpu] = [],
        budgetMb: Int, serverBinary: String? = nil, serverVersion: String? = nil
    ) {
        self.os = os
        self.osVersion = osVersion
        self.arch = arch
        self.cpu = cpu
        self.cpuThreads = cpuThreads
        self.ramTotalMb = ramTotalMb
        self.ramAvailableMb = ramAvailableMb
        self.appleSilicon = appleSilicon
        self.gpus = gpus
        self.budgetMb = budgetMb
        self.serverBinary = serverBinary
        self.serverVersion = serverVersion
    }

    enum CodingKeys: String, CodingKey {
        case os
        case osVersion = "os_version"
        case arch
        case cpu
        case cpuThreads = "cpu_threads"
        case ramTotalMb = "ram_total_mb"
        case ramAvailableMb = "ram_available_mb"
        case appleSilicon = "apple_silicon"
        case gpus
        case budgetMb = "budget_mb"
        case serverBinary = "server_binary"
        case serverVersion = "server_version"
    }
}

public struct Gpu: Codable, Hashable, Sendable {
    public var name: String
    /// `metal`, `cuda`, `vulkan`, `rocm`, `sycl`, `cpu` or `other`.
    public var backend: String
    public var totalMb: Int
    public var freeMb: Int
    /// Shares memory with the CPU.
    public var unified: Bool

    public init(name: String, backend: String, totalMb: Int, freeMb: Int, unified: Bool) {
        self.name = name
        self.backend = backend
        self.totalMb = totalMb
        self.freeMb = freeMb
        self.unified = unified
    }

    enum CodingKeys: String, CodingKey {
        case name
        case backend
        case totalMb = "total_mb"
        case freeMb = "free_mb"
        case unified
    }
}

public struct InstalledModel: Codable, Hashable, Sendable, Identifiable {
    /// The id in config.toml, e.g. `granite-4.2-3b`.
    public var id: String
    /// The model to choose, e.g. `local/granite-4.2-3b`.
    public var model: String
    public var path: String
    public var bytes: Int
    public var source: String?
    public var fit: Fit
    /// The context the fit planner would choose.
    public var ctx: Int?
    /// What it would take of the budget, by part; `nil` when the header cannot be read.
    public var plan: MemoryParts?

    public init(
        id: String, model: String, path: String, bytes: Int, source: String? = nil,
        fit: Fit, ctx: Int? = nil, plan: MemoryParts? = nil
    ) {
        self.id = id
        self.model = model
        self.path = path
        self.bytes = bytes
        self.source = source
        self.fit = fit
        self.ctx = ctx
        self.plan = plan
    }
}

/// A fit plan's memory, in MiB, against the budget it was planned with (`plan` of an
/// installed model, `memory` of a running server; UI spec 11.4 D8).
public struct MemoryParts: Codable, Hashable, Sendable {
    public var weightsMib: Int
    /// The KV cache, with the sliding-window and recurrent state.
    public var kvMib: Int
    public var computeMib: Int
    /// GPU memory free less the headroom.
    public var budgetMib: Int
    public var ctx: Int
    /// The KV cache type, e.g. `q8_0`.
    public var kv: String

    public init(
        weightsMib: Int, kvMib: Int, computeMib: Int, budgetMib: Int, ctx: Int, kv: String
    ) {
        self.weightsMib = weightsMib
        self.kvMib = kvMib
        self.computeMib = computeMib
        self.budgetMib = budgetMib
        self.ctx = ctx
        self.kv = kv
    }

    /// What it uses of the budget.
    public var usedMib: Int { weightsMib + kvMib + computeMib }

    enum CodingKeys: String, CodingKey {
        case weightsMib = "weights_mib"
        case kvMib = "kv_mib"
        case computeMib = "compute_mib"
        case budgetMib = "budget_mib"
        case ctx
        case kv
    }
}

public struct RunningServer: Codable, Hashable, Sendable {
    /// The local model id.
    public var model: String
    public var pid: Int
    public var port: Int
    public var ctx: Int?
    /// Unix seconds.
    public var started: Int
    /// Started by this host, so it stops when the app quits.
    public var owned: Bool
    /// The memory it was planned with, by part, when known.
    public var memory: MemoryParts?
    /// The open sessions that use this model, in the order they opened.
    public var sessions: [SessionID]?
    /// The session whose turn has the model now.
    public var holder: SessionID?
    /// Sessions waiting for the model, first in line first.
    public var queued: [SessionID]?

    public init(
        model: String, pid: Int, port: Int, ctx: Int? = nil, started: Int, owned: Bool,
        memory: MemoryParts? = nil, sessions: [SessionID]? = nil, holder: SessionID? = nil,
        queued: [SessionID]? = nil
    ) {
        self.model = model
        self.pid = pid
        self.port = port
        self.ctx = ctx
        self.started = started
        self.owned = owned
        self.memory = memory
        self.sessions = sessions
        self.holder = holder
        self.queued = queued
    }
}

public struct CatalogEntry: Codable, Hashable, Sendable, Identifiable {
    public var id: String
    public var name: String
    public var about: String
    public var license: String
    /// Hugging Face repo, `owner/name`.
    public var repo: String
    /// Smallest quantised file, in GB.
    public var smallestGb: Double
    public var fit: Fit
    public var installed: Bool
    /// Filter tags: `small`, `coding`, `vision`.
    public var tags: [String]
    /// The context size the catalog suggests, in tokens.
    public var ctx: Int?

    public init(
        id: String, name: String, about: String, license: String, repo: String,
        smallestGb: Double, fit: Fit, installed: Bool = false, tags: [String] = [],
        ctx: Int? = nil
    ) {
        self.id = id
        self.name = name
        self.about = about
        self.license = license
        self.repo = repo
        self.smallestGb = smallestGb
        self.fit = fit
        self.installed = installed
        self.tags = tags
        self.ctx = ctx
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case about
        case license
        case repo
        case smallestGb = "smallest_gb"
        case fit
        case installed
        case tags
        case ctx
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        name = try c.decode(String.self, forKey: .name)
        about = try c.decode(String.self, forKey: .about)
        license = try c.decode(String.self, forKey: .license)
        repo = try c.decode(String.self, forKey: .repo)
        smallestGb = try c.decode(Double.self, forKey: .smallestGb)
        fit = try c.decode(Fit.self, forKey: .fit)
        installed = try c.decode(Bool.self, forKey: .installed)
        tags = try c.decodeIfPresent([String].self, forKey: .tags) ?? []
        ctx = try c.decodeIfPresent(Int.self, forKey: .ctx)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(about, forKey: .about)
        try c.encode(license, forKey: .license)
        try c.encode(repo, forKey: .repo)
        try c.encode(smallestGb, forKey: .smallestGb)
        try c.encode(fit, forKey: .fit)
        try c.encode(installed, forKey: .installed)
        if !tags.isEmpty { try c.encode(tags, forKey: .tags) }
        try c.encodeIfPresent(ctx, forKey: .ctx)
    }
}

/// Whether a model fits this machine.
public enum Fit: String, WireEnum {
    case fits
    /// Fits, with little room to spare.
    case tight
    case noFit = "no_fit"
    /// Not checked yet.
    case unknown
}

/// `models.list`: every model the user can choose.
public struct ModelChoiceList: Codable, Hashable, Sendable {
    public var models: [ModelChoice]

    public init(models: [ModelChoice]) {
        self.models = models
    }
}

/// A model to choose, as the pickers and the sidebar foot list it (`ModelRow` on the wire).
public struct ModelChoice: Codable, Hashable, Sendable, Identifiable {
    /// `provider/model`: `local/granite-4.2-3b`, `chatgpt/gpt-6.2-sol`.
    public var id: String
    /// A display name when one is known, otherwise the model's id.
    public var name: String
    /// The provider id: `local`, `chatgpt` (or another ChatGPT slot), `anthropic`, ...
    public var provider: String
    /// The heading it is listed under; rows of a group come together.
    public var group: String
    public var source: ModelChoiceSource
    /// A local model's server, as the host knows it now.
    public var state: LocalState?
    /// A local model: whether it fits, as last planned.
    public var fit: Fit?
    /// Prompt-reading speed, tokens a second, for the price of switching to it.
    public var readTps: Double?
    /// The picker row's hint: "$4 / $20", "Plan", "Local · 118 tok/s".
    public var hint: String?

    public init(
        id: String, name: String, provider: String, group: String, source: ModelChoiceSource,
        state: LocalState? = nil, fit: Fit? = nil, readTps: Double? = nil, hint: String? = nil
    ) {
        self.id = id
        self.name = name
        self.provider = provider
        self.group = group
        self.source = source
        self.state = state
        self.fit = fit
        self.readTps = readTps
        self.hint = hint
    }

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case provider
        case group
        case source
        case state
        case fit
        case readTps = "read_tps"
        case hint
    }
}

/// Where a model to choose comes from.
public enum ModelChoiceSource: String, WireEnum {
    /// A local model in config.toml.
    case local
    /// A signed-in ChatGPT account's plan.
    case chatgptPlan = "chatgpt_plan"
    /// A cloud provider with an API key.
    case apiKey = "api_key"
    /// A server config.toml names.
    case server
    case unknown
}

/// `models.plan` params: a local model's fit at a context size and KV cache type, from
/// its header only; `nil` is the model's configured one.
public struct PlanParams: Codable, Hashable, Sendable {
    public var model: String
    public var ctx: Int?
    /// `f16`, `q8_0` or `q4_0`.
    public var kv: String?

    public init(model: String, ctx: Int? = nil, kv: String? = nil) {
        self.model = model
        self.ctx = ctx
        self.kv = kv
    }
}

/// `models.run` and `models.stop` params: a local model by its id in config.toml.
public struct ModelParams: Codable, Hashable, Sendable {
    public var model: String

    public init(model: String) {
        self.model = model
    }
}

/// `models.delete`: the local id, and whether the model file goes too.
public struct ModelDeleteParams: Codable, Hashable, Sendable {
    public var id: String
    /// Delete the model file too. Left out on the wire when false.
    public var deleteFile: Bool

    public init(id: String, deleteFile: Bool = false) {
        self.id = id
        self.deleteFile = deleteFile
    }

    enum CodingKeys: String, CodingKey {
        case id
        case deleteFile = "delete_file"
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        deleteFile = try c.decodeIfPresent(Bool.self, forKey: .deleteFile) ?? false
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        if deleteFile { try c.encode(true, forKey: .deleteFile) }
    }
}

/// `server.log`: a local model's id and how many of the last lines (at most 500).
public struct ServerLogQuery: Codable, Hashable, Sendable {
    public var model: String
    public var lines: Int

    public init(model: String, lines: Int = 500) {
        self.model = model
        self.lines = lines
    }
}

/// The answer to `server.log`: the log's last lines, oldest first.
public struct ServerLog: Codable, Hashable, Sendable {
    public var lines: [String]

    public init(lines: [String] = []) {
        self.lines = lines
    }
}

/// `models.add_file`'s answer: the new local model's id in config.toml.
public struct ModelAdded: Codable, Hashable, Sendable {
    /// The file's name without `.gguf`, in lower case, made unique; a file configured
    /// before keeps its id.
    public var id: String

    public init(id: String) {
        self.id = id
    }
}

/// `models.files`: a catalog id, `owner/repo`, `owner/repo:QUANT` or a huggingface.co
/// link, as `jobs.start` `pull` takes it.
public struct FilesSpec: Codable, Hashable, Sendable {
    public var spec: String

    public init(spec: String) {
        self.spec = spec
    }
}

/// The files a repository offers and how each would run here (`models.files`): the file
/// table of the catalog and of "Add from Hugging Face…".
public struct RepoFiles: Codable, Hashable, Sendable {
    public var repo: String
    public var files: [RepoFile]
    /// The file LOW recommends, as an index into `files`.
    public var recommended: Int?
    /// The context LOW aims for with this model, when a header was read.
    public var targetCtx: Int?

    public init(repo: String, files: [RepoFile], recommended: Int? = nil, targetCtx: Int? = nil) {
        self.repo = repo
        self.files = files
        self.recommended = recommended
        self.targetCtx = targetCtx
    }

    enum CodingKeys: String, CodingKey {
        case repo
        case files
        case recommended
        case targetCtx = "target_ctx"
    }
}

/// One file (or set of split parts) of a repository.
public struct RepoFile: Codable, Hashable, Sendable {
    /// `file.gguf`, or `first-part.gguf (3 parts)`.
    public var label: String
    /// In bytes.
    public var size: Int64
    /// `unknown` when the header could not be read.
    public var fit: Fit
    /// The context it would run with; `nil` when it does not fit or is not known.
    public var ctx: Int?
    /// The KV cache type, when it is not `f16`.
    public var kv: String?

    public init(label: String, size: Int64, fit: Fit, ctx: Int? = nil, kv: String? = nil) {
        self.label = label
        self.size = size
        self.fit = fit
        self.ctx = ctx
        self.kv = kv
    }

    /// The name `jobs.start` `pull` takes as `file`: the label without " (N parts)".
    public var file: String {
        label.range(of: " (").map { String(label[..<$0.lowerBound]) } ?? label
    }
}
