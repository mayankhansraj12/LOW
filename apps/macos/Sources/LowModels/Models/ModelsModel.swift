import Foundation
import LowClient
import LowProtocol
import Observation

/// The model manager (ui-spec 6.5): this computer, then one of three views, Library (the
/// installed and running models, and the cloud providers), Discover (the catalog) and
/// Activity (downloads, loads and benchmarks), from the model overview, the jobs and the
/// models to choose (plan-frontier 5.4). A Library card opens the detail panel, whose
/// context and KV cache controls ask the host for a fit plan (`models.plan`).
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
    /// The model whose detail panel is open, by its id in config.toml.
    public private(set) var detail: String?
    /// The detail panel's fit plan: the context and KV cache type asked for, and the
    /// host's answer.
    public private(set) var plan: DetailPlan?
    /// Discover's filter chips in effect.
    public var filters: Set<CatalogFilter> = []
    /// Discover's search field: a model's name, or a Hugging Face address.
    public var query = ""
    @ObservationIgnored private var planning: Task<Void, Never>?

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

    /// The count each view shows in the switch, or `nil` for none: the Library's cards;
    /// downloads not finished, loads and Benchmarks under way. The catalog has none.
    public func count(_ tab: Tab) -> Int? {
        let n: Int
        switch tab {
        case .library: n = libraryCards.count
        case .discover: return nil
        case .activity:
            n =
                jobs.downloads.filter { $0.state != .finished }.count
                + loads.filter { $0.failure == nil }.count
                + benchmarks.filter { $0.state == .running }.count
        }
        return n > 0 ? n : nil
    }

    /// The Library's cards: each installed model, then a running server of a model this
    /// config does not list.
    public var libraryCards: [Card] {
        guard let overview else { return [] }
        let stray = overview.running.filter { server in
            !overview.installed.contains { $0.id == server.model }
        }
        return installedCards + stray.map(strayCard)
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
            return strayCard(server)
        }
    }

    /// A server of a model this config does not list (another LOW started it): no buttons
    /// but Details.
    private func strayCard(_ server: RunningServer) -> Card {
        let model = JobsModel.localPrefix + server.model
        var card = Card(
            id: server.model, model: model, state: .running, isDefault: isDefault(model),
            fit: .unknown, file: nil, path: nil,
            facts: Card.serverFacts(server, ctx: nil).joined(separator: " · "),
            server: server, actions: [], memory: server.memory.map(MemoryParts.init))
        card.menu = [.details]
        return card
    }

    /// The downloads (6.5), from the jobs.
    public var downloads: [JobsModel.Download] { jobs.downloads }

    /// The downloads under way, which Installed lists first.
    public var activeDownloads: [JobsModel.Download] { jobs.activeDownloads }

    private func isDefault(_ model: String) -> Bool {
        jobs.defaultModel == model
    }

    /// A card's one button and its `more` menu (D2-10): Run or Stop, Cancel while it
    /// loads, Try again after a failed start; then Benchmark, Make default, Details and
    /// Remove… as they apply.
    /// - Parameter details: the menu offers Details (the Library's cards do).
    private func card(_ installed: InstalledModel, server: RunningServer?, details: Bool) -> Card {
        let isDefault = isDefault(installed.model)
        var facts = ["\(ModelsFormat.bytes(installed.bytes)) \(ModelsWords.onDisk)"]
        var actions: [Card.Action]
        var menu: [Card.Action]
        let local = jobs.modelChoices.state(ofLocal: installed.id)
        var state: Card.State = server == nil ? .stopped : .running
        var load: LoadProgress?
        let detailsItem: [Card.Action] = details ? [.details] : []
        let makeDefault: [Card.Action] = isDefault ? [] : [.makeDefault]
        if let server {
            facts += Card.serverFacts(server, ctx: installed.ctx)
            actions = [.stop]
            menu = [.benchmark] + makeDefault + detailsItem
        } else if case .loading(_, _, let stage, let progress, let etaMs, _) = local {
            // Cancel stops the load.
            state = .loading
            load = LoadProgress(stage: stage, progress: progress, etaMs: etaMs)
            actions = [.cancel]
            menu = detailsItem
        } else if case .failed(let message) = local {
            state = .failed(message)
            actions = [.tryAgain]
            menu = detailsItem + [.remove]
        } else {
            // What it would use: the plan's caption says the context; without a plan, the
            // meta line does.
            if let ctx = installed.ctx, installed.plan == nil {
                facts.append("\(ModelsFormat.context(ctx)) context")
            }
            actions = [.run]
            menu = [.benchmark] + makeDefault + detailsItem + [.remove]
        }
        var card = Card(
            id: installed.id, model: installed.model, state: state,
            isDefault: isDefault, fit: installed.fit,
            file: URL(fileURLWithPath: installed.path).lastPathComponent, path: installed.path,
            facts: facts.joined(separator: " · "), server: server,
            actions: actions.filter(Self.served.contains),
            // What the running server uses, else the plan for starting it (11.4, D8).
            memory: (server?.memory ?? installed.plan).map(MemoryParts.init))
        card.menu = menu.filter(Self.served.contains)
        card.load = load
        card.planContext = server == nil ? installed.plan?.ctx : nil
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
        case .details: openDetail(card.id)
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
        var downloading: [String: Double?] = [:]
        for download in jobs.activeDownloads {
            if let id = JobsModel.Download.entry(for: download.job.spec, in: overview.catalog)?.id {
                downloading[id] = download.fraction
            }
        }
        return overview.catalog.compactMap { entry in
            let tooBig = CatalogRow.isTooBig(entry)
            if tooBig && !showTooBig { return nil }
            let action: CatalogRow.Action =
                entry.installed
                ? .installed
                : downloading[entry.id] != nil ? .downloading : tooBig ? .tooBig : .download
            var row = CatalogRow(entry: entry, action: action)
            row.fraction = downloading[entry.id] ?? nil
            if entry.installed {
                let installed = overview.installed.first {
                    $0.id == entry.id || ($0.source?.contains(entry.repo) ?? false)
                }
                row.installedID = installed?.id
                row.isRunning =
                    installed.map { m in overview.running.contains { $0.model == m.id } }
                    ?? false
            }
            return row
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

// MARK: - The detail panel

extension ModelsModel {
    /// The context sizes the detail panel offers, in tokens.
    public nonisolated static let contextSizes = [4096, 8192, 16_384, 32_768, 65_536, 131_072]
    /// The KV cache types it offers.
    public nonisolated static let kvTypes = ["f16", "q8_0", "q4_0"]
    /// How long the context control waits after the last move before it asks for a plan.
    public nonisolated static let planDebounce = Duration.milliseconds(150)

    /// The detail panel's fit plan (6.5): what was asked for and what the host answered.
    public struct DetailPlan: Hashable, Sendable {
        public var model: String
        public var ctx: Int
        public var kv: String
        /// The host's plan for them; at first the one the overview had.
        public var parts: LowProtocol.MemoryParts?
        /// A plan is being asked for.
        public var isAsking = false
        /// Why the last plan could not be made.
        public var failure: String?

        public init(
            model: String, ctx: Int, kv: String, parts: LowProtocol.MemoryParts? = nil
        ) {
            self.model = model
            self.ctx = ctx
            self.kv = kv
            self.parts = parts
        }

        /// The verdict on the plan, as the fit planner gives it: over the budget is too
        /// big, above 95 % of it tight.
        public var fit: Fit {
            guard let parts, parts.budgetMib > 0 else { return .unknown }
            if parts.usedMib > parts.budgetMib { return .noFit }
            return Double(parts.usedMib) > Double(parts.budgetMib) * 0.95 ? .tight : .fits
        }
    }

    /// The card whose panel is open.
    public var detailCard: Card? {
        guard let detail else { return nil }
        return libraryCards.first { $0.id == detail }
    }

    /// Details: the panel of a model opens, with the plan the overview had (the running
    /// server's, else the plan for starting it), and a running model's log is read.
    public func openDetail(_ id: String) {
        planning?.cancel()
        detail = id
        let installed = overview?.installed.first { $0.id == id }
        let server = overview?.running.first { $0.model == id }
        let parts = server?.memory ?? installed?.plan
        let ctx = parts?.ctx ?? server?.ctx ?? installed?.ctx ?? 32_768
        plan = DetailPlan(model: id, ctx: ctx, kv: parts?.kv ?? "f16", parts: parts)
        if server != nil { Task { await loadLog(id) } }
    }

    /// The panel closes.
    public func closeDetail() {
        planning?.cancel()
        planning = nil
        detail = nil
        plan = nil
    }

    /// The context control moved: the plan for it is asked for once it rests.
    public func planContext(_ ctx: Int) {
        guard var next = plan, next.ctx != ctx else { return }
        next.ctx = ctx
        plan = next
        askForPlan()
    }

    /// Another KV cache type: the plan for it is asked for once the choice rests.
    public func planKV(_ kv: String) {
        guard var next = plan, next.kv != kv else { return }
        next.kv = kv
        plan = next
        askForPlan()
    }

    /// `models.plan` `planDebounce` after the last change; an answer for what is no longer
    /// asked is dropped.
    private func askForPlan() {
        planning?.cancel()
        guard let asked = plan else { return }
        let ticker = env.ticker
        planning = Task { [weak self] in
            await ticker.sleep(until: ticker.now() + Self.planDebounce)
            guard !Task.isCancelled, let self else { return }
            self.plan?.isAsking = true
            do {
                let parts = try await self.client.modelPlan(
                    asked.model, ctx: asked.ctx, kv: asked.kv)
                guard !Task.isCancelled, var now = self.plan, now.model == asked.model,
                    now.ctx == asked.ctx, now.kv == asked.kv
                else { return }
                now.parts = parts
                now.isAsking = false
                now.failure = nil
                self.plan = now
            } catch {
                guard !Task.isCancelled else { return }
                self.plan?.isAsking = false
                self.plan?.failure = (error as? RPCError)?.message ?? "\(error)"
            }
        }
    }

    /// Wait until no plan is being asked for (for tests).
    public func settlePlan() async {
        while let task = planning {
            await task.value
            if planning == task { planning = nil }
        }
    }

    /// The sessions a running model serves, for the panel: the one that has it, then those
    /// waiting for it.
    public func sessions(of id: String) -> [DetailSession] {
        guard let server = overview?.running.first(where: { $0.model == id }) else { return [] }
        let waiting = server.queued ?? []
        var out: [DetailSession] = []
        for session in server.sessions ?? [] where !out.contains(where: { $0.id == session }) {
            let state: DetailSession.State =
                session == server.holder
                ? .holding : waiting.contains(session) ? .waiting : .using
            out.append(DetailSession(id: session, state: state))
        }
        for session in waiting where !out.contains(where: { $0.id == session }) {
            out.append(DetailSession(id: session, state: .waiting))
        }
        return out.sorted { $0.state.rawValue < $1.state.rawValue }
    }

    /// A session a running model serves.
    public struct DetailSession: Hashable, Sendable, Identifiable {
        public enum State: Int, Hashable, Sendable {
            /// It has the model now.
            case holding
            case using
            /// It waits for the model.
            case waiting

            /// "Has the model", "Uses the model", "Waiting".
            public var words: String {
                switch self {
                case .holding: "Has the model"
                case .using: "Uses the model"
                case .waiting: "Waiting"
                }
            }
        }

        public var id: SessionID
        public var state: State
    }
}

// MARK: - The machine line, the cloud

extension ModelsModel {
    /// The machine line's memory rail (plan-frontier 5.4): a segment per running model, on
    /// the budget LOW may use.
    public struct MemoryRail: Hashable, Sendable {
        public struct Part: Hashable, Sendable {
            public var model: String
            public var mib: Int
        }

        public var parts: [Part]
        public var budgetMib: Int

        public var usedMib: Int { parts.reduce(0) { $0 + $1.mib } }

        /// "7.9 of 10.6 GB".
        public var line: String { ModelsFormat.memory(usedMib, of: budgetMib) }

        /// Its value for assistive technology: "7.9 of 10.6 gigabytes. bonsai-2.5-27b 7.9",
        /// or "Nothing running. 10.6 gigabytes free".
        public var spoken: String {
            func gb(_ mib: Int) -> String {
                let t = (max(0, mib) * 10 + 512) / 1024
                return "\(t / 10).\(t % 10)"
            }
            guard !parts.isEmpty else { return "Nothing running. \(gb(budgetMib)) gigabytes free" }
            let each = parts.map { "\($0.model) \(gb($0.mib))" }.joined(separator: ", ")
            return "\(gb(usedMib)) of \(gb(budgetMib)) gigabytes. " + each
        }
    }

    /// The rail, once the overview is in: what each running server takes (its memory
    /// parts, else its model's plan; a server that says neither takes nothing on it).
    public var memoryRail: MemoryRail? {
        guard let overview else { return nil }
        let parts = overview.running.compactMap { server in
            let plan = overview.installed.first { $0.id == server.model }?.plan
            return (server.memory ?? plan).map {
                MemoryRail.Part(model: server.model, mib: $0.usedMib)
            }
        }
        return MemoryRail(parts: parts, budgetMib: overview.machine.budgetMb)
    }

    /// A cloud provider under the Library's cards (plan-frontier 5.4): a group of the
    /// models to choose that is not this computer's.
    public struct CloudRow: Hashable, Sendable, Identifiable {
        /// The group's heading: "Anthropic", "ChatGPT plan · ada@example.com".
        public var title: String
        public var models: Int
        /// The default model, when it is one of this provider's.
        public var defaultModel: String?

        public var id: String { title }

        /// "14 models", "1 model · default claude-opus-5-5".
        public var line: String {
            var words = models == 1 ? "1 model" : "\(models) models"
            if let defaultModel { words += " · default \(defaultModel)" }
            return words
        }
    }

    /// The cloud providers, in the order the host lists them.
    public var cloudRows: [CloudRow] {
        let chosen = jobs.defaultModel
        return jobs.modelChoices.groups.compactMap { group in
            guard !group.rows.contains(where: { $0.localID != nil }) else { return nil }
            let fallback = group.rows.first { $0.id == chosen }
            return CloudRow(
                title: group.title, models: group.rows.count, defaultModel: fallback?.name)
        }
    }
}

// MARK: - Discover

extension ModelsModel {
    /// Discover's filter chips (plan-frontier 5.4).
    public enum CatalogFilter: String, CaseIterable, Hashable, Sendable {
        case fits
        case small
        case coding
        case vision

        /// "Fits this Mac", "Small", "Coding", "Vision".
        public var label: String {
            switch self {
            case .fits: "Fits this Mac"
            case .small: "Small"
            case .coding: "Coding"
            case .vision: "Vision"
            }
        }

        /// The catalog's models the chip keeps: one that fits, or one with the tag.
        public func keeps(_ entry: CatalogEntry) -> Bool {
            switch self {
            case .fits: entry.fit == .fits
            case .small, .coding, .vision: entry.tags.contains(rawValue)
            }
        }
    }

    /// Turn a chip on or off.
    public func toggle(_ filter: CatalogFilter) {
        if filters.contains(filter) {
            filters.remove(filter)
        } else {
            filters.insert(filter)
        }
    }

    /// Discover's rows: the catalog's, kept by every chip on and by the search field's
    /// words (in the name, what it is or its id).
    public var discoverRows: [CatalogRow] {
        let words = query.trimmingCharacters(in: .whitespaces).lowercased()
        let address = queryAddress != nil
        return catalogRows.filter { row in
            guard filters.allSatisfy({ $0.keeps(row.entry) }) else { return false }
            guard !words.isEmpty, !address else { return true }
            return [row.entry.name, row.entry.about, row.entry.id].contains {
                $0.lowercased().contains(words)
            }
        }
    }

    /// The search field holds a Hugging Face address ("owner/repo", "hf.co/…", a
    /// huggingface.co link): the repository to look up, as typed.
    public var queryAddress: String? {
        let text = query.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty, !text.contains(" ") else { return nil }
        if text.contains("huggingface.co/") || text.hasPrefix("hf.co/") { return text }
        let parts = text.split(separator: "/", omittingEmptySubsequences: false)
        return parts.count == 2 && parts.allSatisfy({ !$0.isEmpty }) ? text : nil
    }

    /// "Fits · 64K context": what a catalog row leads with.
    public nonisolated static func verdict(_ entry: CatalogEntry) -> String {
        var parts = [FitWords.word(entry.fit)]
        if let ctx = entry.ctx { parts.append("\(ModelsFormat.context(ctx)) context") }
        return parts.joined(separator: " · ")
    }
}

/// The fit planner's verdict in words (5.10), for the model layer.
public enum FitWords {
    public static func word(_ fit: Fit) -> String {
        switch fit {
        case .fits: "Fits"
        case .tight: "Tight"
        case .noFit: "Too big"
        case .unknown: "Unknown"
        }
    }
}

// MARK: - Activity

extension ModelsModel {
    /// A local model loading, or whose last start failed, as Activity lists it.
    public struct LoadRow: Hashable, Sendable, Identifiable {
        /// The model's id in config.toml.
        public var id: String
        public var progress: LoadProgress
        /// Why the start failed; `nil` while it loads.
        public var failure: String?
    }

    /// A Benchmark, as Activity lists it.
    public struct BenchRow: Hashable, Sendable, Identifiable {
        public enum State: Hashable, Sendable {
            case running
            case done
            case failed
        }

        public var id: JobID
        public var model: String
        public var state: State
        /// "Measuring", "Input 413 tok/s · Output 38 tok/s", or why it failed.
        public var words: String
        public var started: Int
    }

    /// One line of Activity.
    public enum ActivityItem: Hashable, Sendable, Identifiable {
        case load(LoadRow)
        case download(JobsModel.Download)
        case benchmark(BenchRow)

        public var id: String {
            switch self {
            case .load(let row): "load:" + row.id
            case .download(let d): "download:\(d.id)"
            case .benchmark(let b): "bench:\(b.id)"
            }
        }
    }

    /// The local models loading now, and those whose last start failed.
    public var loads: [LoadRow] {
        jobs.modelChoices.local.compactMap { row in
            guard let id = row.localID else { return nil }
            switch row.state {
            case .loading(_, _, let stage, let progress, let etaMs, _)?:
                return LoadRow(
                    id: id, progress: LoadProgress(stage: stage, progress: progress, etaMs: etaMs))
            case .failed(let message)?:
                return LoadRow(id: id, progress: LoadProgress(), failure: message)
            default:
                return nil
            }
        }
    }

    /// The Benchmarks of this run, newest first.
    public var benchmarks: [BenchRow] {
        jobs.list.compactMap { job in
            guard case .bench(let model) = job.spec else { return nil }
            let state: BenchRow.State
            let words: String
            switch job.state {
            case .done:
                state = .done
                if case .bench(let r)? = job.result {
                    words = StatusFormat.speedFacts(input: r.readTPS, output: r.genTPS)
                        .map { "\($0.label) \($0.value)" }.joined(separator: " · ")
                } else {
                    words = job.message.map(ModelsFormat.sentence) ?? ModelsWords.measured
                }
            case .failed, .cancelled:
                state = .failed
                words = ModelsFormat.sentence(job.message ?? ModelsWords.benchmarkFailed)
            case .queued, .running, .unknown:
                state = .running
                words = job.note.map(ModelsFormat.sentence) ?? ModelsWords.measuring
            }
            return BenchRow(
                id: job.id, model: model, state: state, words: words, started: job.started)
        }
    }

    /// Activity (plan-frontier 5.4): loads first, then downloads and Benchmarks, newest
    /// first.
    public var activity: [ActivityItem] {
        var timed: [(Int, JobID, ActivityItem)] = downloads.map {
            ($0.job.started, $0.id, .download($0))
        }
        timed += benchmarks.map { ($0.started, $0.id, .benchmark($0)) }
        timed.sort { ($0.0, $0.1) > ($1.0, $1.1) }
        return loads.map(ActivityItem.load) + timed.map(\.2)
    }
}

/// A local model's load as the host reports it (`LocalState::Loading`): the stage, the
/// share done and the time left against the last recorded load of the model.
public struct LoadProgress: Hashable, Sendable {
    public var stage: LoadStage?
    public var progress: Double?
    public var etaMs: Int?

    public init(stage: LoadStage? = nil, progress: Double? = nil, etaMs: Int? = nil) {
        self.stage = stage
        self.progress = progress
        self.etaMs = etaMs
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

    /// A local model's card, in the Library (6.5, plan-frontier 5.4).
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
            /// Opens the detail panel.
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
        /// The card's one button (D2-10): Run, Stop, Cancel or Try again; none for a server
        /// this config does not list.
        public var actions: [Action]
        /// The `more` menu's items, in order: Benchmark, Make default, Details, Remove….
        public var menu: [Action] = []
        /// While it loads: the stage and time the host reports, for the load sequence.
        public var load: LoadProgress?
        /// A stopped model's plan's context, for its caption ("would use 3.1 of 10.6 GB at
        /// 64K context"); `nil`: no caption.
        public var planContext: Int?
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
        /// While it downloads: the share done, for the ring in place of Download.
        public var fraction: Double?
        /// Installed: the local model it became, which "Run" starts.
        public var installedID: String?
        /// Installed and its server runs.
        public var isRunning = false

        public init(entry: CatalogEntry, action: Action) {
            self.entry = entry
            self.action = action
        }

        public var id: String { entry.id }

        /// What the row leads with: "Fits · 64K context".
        public var verdict: String { ModelsModel.verdict(entry) }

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
