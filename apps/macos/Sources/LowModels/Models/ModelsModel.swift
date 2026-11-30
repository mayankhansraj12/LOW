import Foundation
import LowClient
import LowProtocol
import Observation

/// The model manager (ui-spec 6.5): this computer, then one of three views, Library (the
/// installed and running models), Discover (the catalog) and Activity (downloads, loads
/// and benchmarks), from the model overview and the jobs (plan-frontier 5.4).
///
/// The overview and the jobs live in a `JobsModel`, which the sidebar foot shows too. The
/// manager makes its own unless it is given the app's (`init(client:env:jobs:)`).
///
/// Of the model buttons the host serves "Make default" (`settings.set default_model`), Run
/// (`models.run`), Stop (`models.stop`, which asks first while sessions use the model),
/// Benchmark (a `bench` job, which waits for a session's turn to end, measures the model
/// and writes its speeds to config.toml) and Remove… (`models.delete` with the file, after
/// the app's question). Running shows each server's log (`server.log`).
@MainActor @Observable public final class ModelsModel: AppPart {
    /// The three views of the page (`low_view::app::ModelsView`).
    public enum Tab: String, CaseIterable, Codable, Hashable, Sendable {
        case library
        case discover
        case activity

        public var label: String {
            switch self {
            case .library: "Library"
            case .discover: "Discover"
            case .activity: "Activity"
            }
        }

        /// A view remembered by an earlier version keeps its place: Installed and Running
        /// are Library, Catalog is Discover, Downloads is Activity.
        public init(from decoder: any Decoder) throws {
            let raw = try decoder.singleValueContainer().decode(String.self)
            switch raw {
            case "installed", "running": self = .library
            case "catalog": self = .discover
            case "downloads": self = .activity
            default: self = Tab(rawValue: raw) ?? .library
            }
        }
    }

    /// The view on show; remembered for the next start (4.6).
    public var tab: Tab {
        didSet {
            if tab != oldValue { env.defaults.setValue(tab, forKey: Self.tabKey) }
        }
    }
    /// The catalog shows the models that are too big for this computer.
    public var showTooBig = false
    /// "Add from Hugging Face…": its look-up's state.
    public var lookup: Lookup = .idle
    /// "Check again" is asking the host to look at this computer.
    public private(set) var checking = false
    /// Catalog models and local models with a call of the user's in flight.
    public private(set) var busy: Set<String> = []
    private var ownProblem: String?

    /// The overview, the jobs and the default model.
    public let jobs: JobsModel

    @ObservationIgnored private let ownsJobs: Bool
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    static let tabKey = "models.view"

    /// The model buttons the host serves (`served.contains(action)`).
    public nonisolated static let served: Set<Card.Action> = [
        .run, .stop, .cancel, .tryAgain, .benchmark, .details, .makeDefault, .remove,
    ]

    /// The last lines of each running model's server log, by its id, as Running shows them.
    public private(set) var logs: [String: [String]] = [:]
    /// How many lines of a server log Running shows (6.5).
    public static let logLines = 50

    /// Set by the app: Stop asks first while sessions use the model (the app's dialog).
    /// Without it, Stop stops at once.
    @ObservationIgnored public var onStop: (@MainActor (String) async -> Void)?
    /// Set by the app: "Make default" succeeded, with the model (`local/<id>`).
    @ObservationIgnored public var onDefaultChanged: (@MainActor (String) -> Void)?
    /// Set by the app: Remove… asks first (the app's dialog), then calls `remove(_:)`.
    /// Without it, Remove… removes at once.
    @ObservationIgnored public var onRemove: (@MainActor (Card) async -> Void)?

    /// With a `JobsModel` of its own, fed the events this part gets.
    public convenience init(client: any LowClient, env: AppEnvironment) {
        self.init(client: client, env: env, jobs: nil)
    }

    /// - Parameter jobs: the app's `JobsModel`, which gets its events from the app; `nil`
    ///   makes one for this part.
    public init(client: any LowClient, env: AppEnvironment, jobs: JobsModel?) {
        self.client = client
        self.env = env
        self.jobs = jobs ?? JobsModel(client: client, env: env)
        ownsJobs = jobs == nil
        tab = env.defaults.value(Tab.self, forKey: Self.tabKey) ?? .library
    }

    public var overview: ModelsOverview? { jobs.overview }

    public func load() async throws {
        try await jobs.load()
    }

    /// The first `load()`, shared with the sidebar foot.
    public func loadIfNeeded() async {
        await jobs.loadIfNeeded()
    }

    public func apply(_ event: HostEvent) {
        if ownsJobs { jobs.apply(event) }
        LocalQueues.of(env).apply(event)
        // A Benchmark that ended: the speeds are in config.toml, or why not is said.
        if case .job(let job) = event, case .bench = job.spec, job.state.isFinished {
            if job.state == .failed {
                ownProblem = job.message ?? ModelsWords.benchmarkFailed
            }
            jobs.modelChoices.refresh()
        }
    }

    /// What went wrong with the last call, for the page's banner.
    public var problem: String? { ownProblem ?? jobs.problem }

    public func dismissProblem() {
        ownProblem = nil
        jobs.dismissProblem()
    }

    // MARK: This computer

    /// The machine card (6.5); `nil` until the overview is in.
    public var machine: MachineSummary? { overview.map { MachineSummary($0.machine) } }

    /// "Check again": the host looks at this computer again (the overview).
    public func checkAgain() async {
        checking = true
        await jobs.refreshOverview()
        checking = false
    }

    /// "Locate…": use this llama-server (`local.server_binary`), then look again.
    public func locateServer(at path: String) async {
        do {
            try await client.setSetting("local.server_binary", .string(path))
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
            return
        }
        await checkAgain()
    }

    /// Where downloaded models are kept, `<data>/models`, the home folder written `~`.
    public var modelsFolder: String? {
        env.info.hello.map {
            Self.pretty(($0.paths.data as NSString).appendingPathComponent("models"))
        }
    }

    /// A path with the home folder written `~`, as the host writes paths for people.
    static func pretty(_ path: String, home: String = NSHomeDirectory()) -> String {
        guard path == home || path.hasPrefix(home + "/") else { return path }
        return "~" + path.dropFirst(home.count)
    }

    /// The host is looking at this computer: the first load, or "Check again".
    public var isLooking: Bool { checking || (overview == nil && jobs.isLoading) }

    // MARK: Views

    /// The count each view shows in the switch, or `nil` for none: installed models,
    /// downloads not finished, running servers. The catalog has none.
    public func count(_ tab: Tab) -> Int? {
        let n: Int
        switch tab {
        case .library: n = overview?.installed.count ?? 0
        case .discover: return nil
        case .activity: n = jobs.downloads.filter { $0.state != .finished }.count
        }
        return n > 0 ? n : nil
    }

    /// Installed: one card per local model, in config order.
    public var installedCards: [Card] {
        guard let overview else { return [] }
        return overview.installed.map { installed in
            let server = overview.running.first { $0.model == installed.id }
            return card(installed, server: server, details: true)
        }
    }

    /// Running: a card per running server.
    public var runningCards: [Card] {
        guard let overview else { return [] }
        return overview.running.map { server in
            if let installed = overview.installed.first(where: { $0.id == server.model }) {
                return card(installed, server: server, details: false)
            }
            // A server of a model this config does not list (another LOW started it).
            let model = JobsModel.localPrefix + server.model
            return Card(
                id: server.model, model: model, state: .running, isDefault: isDefault(model),
                fit: .unknown, file: nil, path: nil,
                facts: Card.serverFacts(server, ctx: nil).joined(separator: " · "),
                server: server, actions: [], memory: server.memory.map(MemoryParts.init))
        }
    }

    /// The downloads (6.5), from the jobs.
    public var downloads: [JobsModel.Download] { jobs.downloads }

    /// The downloads under way, which Installed lists first.
    public var activeDownloads: [JobsModel.Download] { jobs.activeDownloads }

    private func isDefault(_ model: String) -> Bool {
        jobs.defaultModel == model
    }

    /// - Parameter details: a running model's card offers Details (the installed list's).
    private func card(_ installed: InstalledModel, server: RunningServer?, details: Bool) -> Card {
        let isDefault = isDefault(installed.model)
        var facts = ["\(ModelsFormat.bytes(installed.bytes)) \(ModelsWords.onDisk)"]
        var actions: [Card.Action]
        let local = jobs.modelChoices.state(ofLocal: installed.id)
        var state: Card.State = server == nil ? .stopped : .running
        if let server {
            facts += Card.serverFacts(server, ctx: installed.ctx)
            actions = [.stop, .benchmark] + (details ? [.details] : [])
        } else if case .loading = local {
            // Cancel stops the load.
            state = .loading
            actions = [.cancel]
        } else if case .failed(let message) = local {
            state = .failed(message)
            actions = [.tryAgain, .details]
        } else {
            // What it would use: the plan's total is not sent (11.4, D8); its context is.
            if let ctx = installed.ctx { facts.append("\(ModelsFormat.context(ctx)) context") }
            actions = [.run, .benchmark] + (isDefault ? [] : [.makeDefault]) + [.remove]
        }
        var card = Card(
            id: installed.id, model: installed.model, state: state,
            isDefault: isDefault, fit: installed.fit,
            file: URL(fileURLWithPath: installed.path).lastPathComponent, path: installed.path,
            facts: facts.joined(separator: " · "), server: server,
            actions: actions.filter(Self.served.contains),
            // What the running server uses, else the plan for starting it (11.4, D8).
            memory: (server?.memory ?? installed.plan).map(MemoryParts.init))
        card.benchmarking = isBenchmarking(installed.id)
        if server == nil, env.info.lowMemory, let machine = overview?.machine,
            let left = Self.leavesLittle(installed.plan, on: machine)
        {
            card.warning = ModelsWords.leavesLittle(left)
        }
        if server != nil {
            // A running model's facts (6.5): its speeds, then who uses it.
            let (reads, writes) = speeds(installed.id)
            card.measured += StatusFormat.speedFacts(input: reads, output: writes).map {
                .init(label: $0.label, value: $0.value)
            }
            if let sessions = server?.sessions, !sessions.isEmpty {
                var value = "\(sessions.count)"
                if let queued = server?.queued, !queued.isEmpty {
                    value += " · \(queued.count) waiting"
                }
                card.measured.append(.init(label: "Sessions", value: value))
            }
        }
        return card
    }

    /// A card's button.
    public func perform(_ action: Card.Action, on card: Card) async {
        switch action {
        // MAC-MODELS opens the detail panel; until then Details shows the Library.
        case .details: tab = .library
        case .makeDefault: await makeDefault(card.id)
        case .run, .tryAgain: await run(card.id)
        case .stop:
            if let onStop {
                await onStop(card.id)
            } else {
                await stop(card.id)
            }
        case .cancel: await stop(card.id)
        case .benchmark: await benchmark(card.id)
        case .remove:
            if let onRemove {
                await onRemove(card)
            } else {
                await remove(card.id)
            }
        }
    }

    /// Remove…, once asked: `models.delete` with the file. The host refuses while the model
    /// runs or a session uses it, and says why.
    public func remove(_ id: String) async {
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await client.deleteModel(id, deleteFile: true)
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
        }
        jobs.modelChoices.refresh()
        await jobs.refreshOverviewIfLoaded()
    }

    // MARK: Server logs

    /// Read the last lines of each running model's log (`server.log`), for Running. A host
    /// that does not serve it leaves the logs empty.
    public func loadLogs() async {
        for server in overview?.running ?? [] {
            await loadLog(server.model)
        }
    }

    /// Read one model's log again.
    public func loadLog(_ id: String) async {
        guard let lines = try? await client.serverLog(id, lines: Self.logLines) else { return }
        if logs[id] != lines { logs[id] = lines }
    }

    /// "Open the log file": the model's newest server log, `<state>/logs/server-<id>-<time>.log`
    /// (the folder when there is none).
    public func openLog(_ id: String) {
        if let url = Self.logURL(of: id, env: env) { env.urls.open(url) }
    }

    /// A model's newest server log, or the logs folder when it has none; `nil` before
    /// `hello`.
    public static func logURL(of id: String, env: AppEnvironment) -> URL? {
        guard let state = env.info.hello?.paths.state else { return nil }
        let folder = URL(fileURLWithPath: state, isDirectory: true).appendingPathComponent("logs")
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        return newestLog(of: id, in: names).map { folder.appendingPathComponent($0) } ?? folder
    }

    /// The newest of a model's server logs among file names: `server-<id>-<unix time>.log`,
    /// the id's characters other than letters, digits, `-`, `_` and `.` written `_`.
    public static func newestLog(of id: String, in names: [String]) -> String? {
        let safe = String(
            id.map { $0.isASCII && ($0.isLetter || $0.isNumber || "-_.".contains($0)) ? $0 : "_" })
        let prefix = "server-\(safe)-"
        return names.compactMap { name -> (Int, String)? in
            guard name.hasPrefix(prefix), name.hasSuffix(".log") else { return nil }
            let time = name.dropFirst(prefix.count).dropLast(4)
            guard !time.isEmpty, time.allSatisfy(\.isASCII), let t = Int(time) else { return nil }
            return (t, name)
        }
        .max { $0.0 < $1.0 }?.1
    }

    /// "Benchmark": a `bench` job for the model, unless one runs; its end arrives as job
    /// events.
    public func benchmark(_ id: String) async {
        guard !isBenchmarking(id) else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            _ = try await jobs.start(.bench(model: id))
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
        }
    }

    /// The latest Benchmark of a model in this run.
    private func benchJob(_ id: String) -> Job? {
        jobs.jobs.values
            .filter {
                if case .bench(let model) = $0.spec { return model == id }
                return false
            }
            .max { $0.id < $1.id }
    }

    /// A Benchmark of the model runs now: the button shows the spinner.
    public func isBenchmarking(_ id: String) -> Bool {
        benchJob(id).map { !$0.state.isFinished } ?? false
    }

    /// The model's speeds in tokens a second: as Benchmark measured them in this run, else
    /// the reading speed config.toml has from an earlier one.
    public func speeds(_ id: String) -> (reads: Double?, writes: Double?) {
        if let job = benchJob(id), case .bench(let r)? = job.result {
            return (r.readTPS, r.genTPS)
        }
        let row = jobs.modelChoices.rows.first { $0.id == JobsModel.localPrefix + id }
        return (row?.readTps.flatMap { $0 > 0 ? $0 : nil }, nil)
    }

    /// "Run": `models.run`; the reply comes once the load has started, and `server`
    /// events say the rest.
    public func run(_ id: String) async {
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await client.runModel(id)
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
        }
        jobs.modelChoices.refresh()
        await jobs.refreshOverviewIfLoaded()
    }

    /// "Stop": `models.stop`, which also stops a load under way.
    public func stop(_ id: String) async {
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await client.stopModel(id)
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
        }
        jobs.modelChoices.refresh()
        await jobs.refreshOverviewIfLoaded()
    }

    /// "Make default": `settings.set default_model local/<id>`.
    public func makeDefault(_ id: String) async {
        guard let installed = overview?.installed.first(where: { $0.id == id }) else { return }
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await client.setSetting("default_model", .string(installed.model))
            jobs.defaultChanged(to: installed.model)
            jobs.modelChoices.refresh()
            ownProblem = nil
            onDefaultChanged?(installed.model)
        } catch {
            ownProblem = "\(error)"
        }
    }

    // MARK: Catalog

    /// The catalog's rows, smallest first; the models too big for this computer are left
    /// out unless `showTooBig`.
    public var catalogRows: [CatalogRow] {
        guard let overview else { return [] }
        let downloading = Set(
            jobs.activeDownloads.compactMap {
                JobsModel.Download.entry(for: $0.job.spec, in: overview.catalog)?.id
            })
        return overview.catalog.compactMap { entry in
            let tooBig = CatalogRow.isTooBig(entry)
            if tooBig && !showTooBig { return nil }
            let action: CatalogRow.Action =
                entry.installed
                ? .installed
                : downloading.contains(entry.id) ? .downloading : tooBig ? .tooBig : .download
            return CatalogRow(entry: entry, action: action)
        }
    }

    /// How many models the folded last row stands for; 0 when they are shown.
    public var hiddenCount: Int {
        guard !showTooBig, let overview else { return 0 }
        return overview.catalog.filter(CatalogRow.isTooBig).count
    }

    /// "Download": `jobs.start` with the catalog id; the host picks the file that fits,
    /// unless `file` names one.
    public func download(_ id: String, file: String? = nil) async {
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            _ = try await jobs.start(.pull(spec: id, file: file))
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
        }
    }

    /// "Add a .gguf file…", once the file chooser picked one: `models.add_file`. The
    /// model lists follow; the host's `models_changed` says so too.
    public func addFile(_ path: String) async {
        do {
            _ = try await client.addModelFile(path)
            ownProblem = nil
        } catch {
            ownProblem = "\(error)"
        }
        jobs.modelChoices.refresh()
        await jobs.refreshOverviewIfLoaded()
    }

    /// The file table of "Add from Hugging Face…" (6.5): what the last look-up gave.
    public enum Lookup: Hashable, Sendable {
        case idle
        /// "Reading the file list".
        case reading(spec: String)
        case files(spec: String, RepoFiles)
        case failed(spec: String, message: String)
    }

    /// Look a repository up for "Add from Hugging Face…": `models.files`. An answer for a
    /// spec that is no longer the one asked for is dropped.
    public func lookUp(_ spec: String) async {
        let spec = spec.trimmingCharacters(in: .whitespaces)
        guard !spec.isEmpty else { return }
        lookup = .reading(spec: spec)
        do {
            let files = try await client.repoFiles(spec)
            if lookup == .reading(spec: spec) { lookup = .files(spec: spec, files) }
        } catch let e as RPCError {
            if lookup == .reading(spec: spec) { lookup = .failed(spec: spec, message: e.message) }
        } catch {
            if lookup == .reading(spec: spec) {
                lookup = .failed(spec: spec, message: "\(error)")
            }
        }
    }
}

// MARK: - What the views show

extension ModelsModel {
    /// The machine card (6.5): "16 GB memory · Apple M5 · 10.6 GB usable for models", the
    /// installed memory in whole GB. Nothing about llama.cpp when it is found: the host
    /// sends llama-server's path, not its version (12.5).
    public struct MachineSummary: Hashable, Sendable {
        public var line: String
        /// The llama-server LOW would start; `nil`: none was found.
        public var serverPath: String?

        public var serverMissing: Bool { serverPath == nil }

        public init(_ machine: Machine) {
            var parts = ["\(ModelsFormat.wholeGB(machine.ramTotalMb)) memory"]
            if !machine.cpu.isEmpty { parts.append(machine.cpu) }
            parts.append("\(ModelsFormat.memory(machine.budgetMb)) usable for models")
            // The llama-server's version, when the host could tell (12.5): "llama.cpp b6123".
            if let version = machine.serverVersion, !version.isEmpty {
                parts.append("llama.cpp \(version)")
            }
            line = parts.joined(separator: " · ")
            serverPath = machine.serverBinary
        }
    }

    /// What a plan leaves of this computer's memory, in MiB, when it is under 1 GB (12.7):
    /// `machine.ram_available_mb − plan.used_mib`, 0 when the plan needs more than is
    /// available. Only on a computer whose models take the system's memory: one with no GPU
    /// or a unified one. `nil`: no plan, a GPU of its own, or 1 GB or more is left.
    public nonisolated static func leavesLittle(
        _ plan: LowProtocol.MemoryParts?, on machine: Machine
    ) -> Int? {
        guard let plan, machine.gpus.isEmpty || machine.gpus.contains(where: \.unified) else {
            return nil
        }
        let left = machine.ramAvailableMb - plan.usedMib
        return left < 1024 ? max(0, left) : nil
    }

    /// A local model's card, on Installed and Running (6.5).
    public struct Card: Identifiable, Hashable, Sendable {
        public enum State: Hashable, Sendable {
            case running
            case stopped
            /// Its server is starting: the "Loading" chip, and Cancel.
            case loading
            /// The last start failed, for this reason: "Could not load", Try again.
            case failed(String)
        }

        /// The buttons of 6.5's table, in its order.
        public enum Action: String, Hashable, Sendable, CaseIterable {
            case run
            case stop
            /// Stops a load under way.
            case cancel
            /// Starts a model whose last start failed.
            case tryAgain
            case benchmark
            /// Goes to Running.
            case details
            case makeDefault
            case remove

            public var label: String {
                switch self {
                case .run: "Run"
                case .stop: "Stop"
                case .cancel: "Cancel"
                case .tryAgain: "Try again"
                case .benchmark: "Benchmark"
                case .details: "Details"
                case .makeDefault: "Make default"
                case .remove: "Remove…"
                }
            }
        }

        /// The id in config.toml: `granite-4.2-3b`.
        public var id: String
        /// The model to choose: `local/granite-4.2-3b`.
        public var model: String
        public var state: State
        public var isDefault: Bool
        /// The fit planner's verdict, the chip of a stopped model.
        public var fit: Fit
        /// The file's name, in the mono font.
        public var file: String?
        public var path: String?
        /// The rest of the meta line: "1.9 GB on disk · port 41231 · 32K context".
        public var facts: String
        public var server: RunningServer?
        /// The buttons the host serves, in order.
        public var actions: [Action]
        /// The plan's parts for the memory-fit bar (5.10); `nil`: no bar.
        public var memory: MemoryParts?
        /// A Benchmark runs: its button shows the spinner and cannot be pressed.
        public var benchmarking = false
        /// A stopped model's warning banner in low-memory mode (10.3): "This model leaves
        /// 614 MB for everything else. …"; `nil`: none.
        public var warning: String?
        /// A running model's facts under a line: "Input 118 tok/s", "Output 12.4 tok/s",
        /// "Sessions 2 · 1 waiting".
        public var measured: [Fact] = []

        /// One of a running model's facts: a label over a value.
        public struct Fact: Hashable, Sendable {
            public var label: String
            public var value: String

            public init(label: String, value: String) {
                self.label = label
                self.value = value
            }
        }

        public init(
            id: String, model: String, state: State, isDefault: Bool, fit: Fit,
            file: String?, path: String?, facts: String, server: RunningServer?,
            actions: [Action], memory: MemoryParts?
        ) {
            self.id = id
            self.model = model
            self.state = state
            self.isDefault = isDefault
            self.fit = fit
            self.file = file
            self.path = path
            self.facts = facts
            self.server = server
            self.actions = actions
            self.memory = memory
        }

        /// "port 41231 · 32K context" (the KV cache type is not sent).
        static func serverFacts(_ server: RunningServer, ctx: Int?) -> [String] {
            var facts = ["port \(server.port)"]
            if let ctx = server.ctx ?? ctx { facts.append("\(ModelsFormat.context(ctx)) context") }
            return facts
        }
    }

    /// What a local model takes of the memory budget, in MiB (5.10).
    public struct MemoryParts: Hashable, Sendable {
        public var weightsMib: Int
        public var kvCacheMib: Int
        public var computeMib: Int
        /// GPU memory free minus the headroom: the bar's full width.
        public var budgetMib: Int

        public init(weightsMib: Int, kvCacheMib: Int, computeMib: Int, budgetMib: Int) {
            self.weightsMib = weightsMib
            self.kvCacheMib = kvCacheMib
            self.computeMib = computeMib
            self.budgetMib = budgetMib
        }

        /// The parts the host sends: a running server's, or the plan for starting one.
        public init(_ parts: LowProtocol.MemoryParts) {
            self.init(
                weightsMib: parts.weightsMib, kvCacheMib: parts.kvMib,
                computeMib: parts.computeMib, budgetMib: parts.budgetMib)
        }
    }

    /// A row of the catalog (6.5).
    public struct CatalogRow: Identifiable, Hashable, Sendable {
        public enum Action: Hashable, Sendable {
            /// "Download": the file LOW recommends.
            case download
            /// `check` and "Installed".
            case installed
            /// The spinner glyph and "Downloading".
            case downloading
            /// "Download", disabled: it needs more memory than this computer has.
            case tooBig
        }

        public var entry: CatalogEntry
        public var action: Action

        public var id: String { entry.id }

        /// "1.5 GB", after "from".
        public var size: String {
            ModelsFormat.bytes(Int((entry.smallestGb * 1e9).rounded()))
        }

        /// A model whose smallest file cannot fit, folded into the last row.
        public static func isTooBig(_ entry: CatalogEntry) -> Bool {
            entry.fit == .noFit && !entry.installed
        }
    }
}
