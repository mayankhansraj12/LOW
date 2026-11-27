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

    public init(
        os: String, osVersion: String, arch: String, cpu: String, cpuThreads: Int,
        ramTotalMb: Int, ramAvailableMb: Int, appleSilicon: Bool, gpus: [Gpu] = [],
        budgetMb: Int, serverBinary: String? = nil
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

    public init(
        id: String, model: String, path: String, bytes: Int, source: String? = nil,
        fit: Fit, ctx: Int? = nil
    ) {
        self.id = id
        self.model = model
        self.path = path
        self.bytes = bytes
        self.source = source
        self.fit = fit
        self.ctx = ctx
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

    public init(model: String, pid: Int, port: Int, ctx: Int? = nil, started: Int, owned: Bool) {
        self.model = model
        self.pid = pid
        self.port = port
        self.ctx = ctx
        self.started = started
        self.owned = owned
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

    public init(
        id: String, name: String, about: String, license: String, repo: String,
        smallestGb: Double, fit: Fit, installed: Bool = false
    ) {
        self.id = id
        self.name = name
        self.about = about
        self.license = license
        self.repo = repo
        self.smallestGb = smallestGb
        self.fit = fit
        self.installed = installed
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
