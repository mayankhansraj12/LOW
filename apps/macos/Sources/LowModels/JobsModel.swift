import Foundation
import LowClient
import LowProtocol
import Observation

/// Background jobs (downloads, key checks, model lists), kept up to date by `job.event`, and
/// the local-model state the sidebar foot shows: the models to choose (`models.list`, with
/// each local server's state) and the default model. The model overview
/// (`models.overview`) is asked for by the model manager, and by the inspector's Model tab
/// when it shows a local model; server events keep it fresh. (Package S7.)
///
/// Downloads follow ui-spec 6.5: `Download` turns each job into its state, bar, facts and
/// buttons. Pausing is `jobs.cancel`, since the host keeps the part downloaded and starting
/// the same spec again resumes it. Remove and Cancel forget a stopped download and delete
/// its part with `jobs.discard`.
@MainActor @Observable public final class JobsModel: AppPart {
    public private(set) var jobs: [JobID: Job] = [:]
    /// This machine, the local models, the running servers and the catalog; `nil` until
    /// loaded.
    public private(set) var overview: ModelsOverview?
    /// `load()` is under way.
    public private(set) var isLoading = false
    /// What went wrong with the last call, for the model manager's banner.
    public private(set) var problem: String?
    /// Jobs with a call of the user's in flight: their buttons wait.
    public private(set) var busy: Set<JobID> = []
    /// Downloads the user cancelled, and finished ones cleared, left out of `downloads`
    /// until LOW quits.
    public private(set) var hidden: Set<JobID> = []
    /// The file each download fetches, as its notes named it (they stop naming it once it
    /// ends).
    private var files: [JobID: String] = [:]
    /// Each download's transfer rates in bytes a second, one per progress event that had
    /// one, the last `rateSamples` (plan-frontier 5.4: the area behind Activity's bar).
    public private(set) var rates: [JobID: [Double]] = [:]
    /// How many rate samples a download keeps.
    public static let rateSamples = 60
    /// The default model chosen in this run ("Make default").
    private var chosenDefault: String?

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment
    /// The models to choose, which the app keeps.
    @ObservationIgnored public let modelChoices: ModelChoices
    @ObservationIgnored private var loading: Task<Void, Never>?
    @ObservationIgnored private var loadingJobs: Task<Void, Never>?
    @ObservationIgnored private var refreshing: Task<Void, Never>?
    @ObservationIgnored private var refreshAgain = false

    /// `jobs.discard` (bridge-protocol 16): served by the host, so a stopped download can be
    /// removed with its partial file.
    public nonisolated static let servesDiscard = true

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        modelChoices = ModelChoices.of(env, client: client)
    }

    /// Newest first.
    public var list: [Job] { jobs.values.sorted { $0.id > $1.id } }
    public var running: [Job] { list.filter { !$0.state.isFinished } }

    /// The model sessions start with (`default_model`): the host's, or the one made the
    /// default since.
    public var defaultModel: String? { chosenDefault ?? env.info.hello?.defaultModel }

    // MARK: Loading

    /// The jobs (`jobs.list`: running ones, then downloads that stopped, also in an earlier
    /// run) and the model overview. Both are asked for; the first failure is thrown.
    public func load() async throws {
        isLoading = true
        defer { isLoading = false }
        var failure: (any Error)?
        do {
            merge(try await client.jobs())
        } catch {
            failure = error
        }
        do {
            overview = try await client.modelsOverview()
        } catch {
            failure = failure ?? error
        }
        if let failure { throw failure }
    }

    /// `load()` once: the first caller loads, the others wait for it. After a failure the
    /// next call tries again.
    public func loadIfNeeded() async {
        if let loading {
            await loading.value
            return
        }
        let task = Task {
            do {
                try await load()
            } catch {
                problem = "\(error)"
                loading = nil
            }
        }
        loading = task
        await task.value
    }

    /// The jobs alone, once (`jobs.list`), for the sidebar foot's downloads: cheap, and it
    /// asks nothing about models.
    public func loadJobsIfNeeded() async {
        if let loading {
            await loading.value
            return
        }
        if let loadingJobs {
            await loadingJobs.value
            return
        }
        let task = Task {
            do {
                merge(try await client.jobs())
            } catch {
                problem = "\(error)"
                loadingJobs = nil
            }
        }
        loadingJobs = task
        await task.value
    }

    /// A server started or stopped: the overview, when the model manager has it, says
    /// what it uses now.
    public func refreshOverviewIfLoaded() async {
        guard overview != nil else { return }
        await refreshOverview()
    }

    /// Ask for the overview again: a download finished, a session opened or closed, the
    /// user pressed "Check again". Calls made while one is in flight share one more.
    public func refreshOverview() async {
        await scheduleRefresh().value
    }

    /// The fetch in flight, or a new one; it is known at once, so `settle()` waits for it.
    @discardableResult
    private func scheduleRefresh() -> Task<Void, Never> {
        if let refreshing {
            refreshAgain = true
            return refreshing
        }
        let task = Task {
            repeat {
                refreshAgain = false
                do {
                    overview = try await client.modelsOverview()
                } catch {
                    problem = "\(error)"
                }
            } while refreshAgain
            refreshing = nil
        }
        refreshing = task
        return task
    }

    /// Wait until no overview is being fetched (for tests and the self-test).
    public func settle() async {
        while let refreshing { await refreshing.value }
    }

    // MARK: Actions

    @discardableResult
    public func start(_ spec: JobSpec) async throws -> Job {
        let job = try await client.startJob(spec)
        if jobs[job.id] == nil { jobs[job.id] = job }
        return job
    }

    /// `jobs.cancel`: the job stops; a download keeps its part and resumes when its spec
    /// starts again.
    public func cancel(_ id: JobID) async throws {
        try await client.cancelJob(id)
    }

    /// A download's button (6.5), through the call that does it.
    public func perform(_ action: Download.Action, on id: JobID) async {
        guard let job = jobs[id] else { return }
        switch action {
        case .pause:
            await run(id) { try await self.cancel(id) }
        case .resume, .retry:
            // Starting the same spec again resumes from the part downloaded.
            await run(id) { _ = try await self.start(job.spec) }
        case .cancel:
            // Stop it, forget it and delete its part, and leave it out of the list. A host
            // without `jobs.discard` keeps the part, and lists the download again after a
            // restart.
            if !job.state.isFinished {
                guard await run(id, { try await self.cancel(id) }) else { return }
            }
            if Download.state(of: job) != .finished { try? await client.discardJob(id) }
            hidden.insert(id)
        case .remove:
            // A failed download: forget it and delete its part.
            guard await run(id, { try await self.client.discardJob(id) }) else { return }
            hidden.insert(id)
        case .startSession:
            // Starting a session is the app's (the view's `onStartSession`).
            break
        }
    }

    /// "Clear finished": the finished downloads leave the list.
    public func clearFinished() {
        for download in downloads where download.state == .finished {
            hidden.insert(download.id)
        }
    }

    /// The banner was closed.
    public func dismissProblem() {
        problem = nil
    }

    /// Runs a call for a job, marked busy meanwhile; a failure becomes `problem`.
    @discardableResult
    private func run(_ id: JobID, _ work: () async throws -> Void) async -> Bool {
        busy.insert(id)
        defer { busy.remove(id) }
        do {
            try await work()
            return true
        } catch {
            problem = "\(error)"
            return false
        }
    }

    /// "Make default" succeeded (`settings.set default_model`).
    func defaultChanged(to model: String) {
        chosenDefault = model
    }

    // MARK: Events

    public func apply(_ event: HostEvent) {
        switch event {
        case .job(let job):
            let before = jobs[job.id]
            jobs[job.id] = job
            if let file = Download.file(in: job.note) { files[job.id] = file }
            if case .pull = job.spec, !job.state.isFinished, before != job,
                let rate = Download.rate(of: job)
            {
                var samples = rates[job.id] ?? []
                samples.append(rate)
                if samples.count > Self.rateSamples {
                    samples.removeFirst(samples.count - Self.rateSamples)
                }
                rates[job.id] = samples
            }
            // A finished download is a new local model.
            if case .pull = job.spec, job.state == .done, before?.state != .done {
                overviewChanged()
            }
        case .app(.sessionOpened(_, _, let model)) where model.hasPrefix(Self.localPrefix):
            // A local model's server starts for a session.
            overviewChanged()
        case .app(.sessionClosed), .app(.openFailed):
            overviewChanged()
        case .app(.server(_, let state)):
            // Started, stopped or failed: the overview's running servers changed. A load
            // that only progressed changes nothing there.
            if case .loading = state { break }
            overviewChanged()
        case .reconnected:
            // A new host: downloads that were running were cut off, and servers may be gone.
            Task {
                if let list = try? await client.jobs() { replace(list) }
                await refreshOverviewIfLoaded()
            }
        default:
            break
        }
    }

    /// The overview may be out of date: fetch it again, if anyone has asked for it.
    private func overviewChanged() {
        guard overview != nil else { return }
        scheduleRefresh()
    }

    /// Jobs from `jobs.list`: each replaces the one known, unless an event since is newer.
    private func merge(_ list: [Job]) {
        for job in list {
            if let known = jobs[job.id], known.updated > job.updated { continue }
            jobs[job.id] = job
        }
    }

    /// Jobs from a new host: what it lists, and the finished ones seen in this run.
    private func replace(_ list: [Job]) {
        var next = jobs.filter { $0.value.state.isFinished }
        for job in list { next[job.id] = job }
        jobs = next
    }

    static let localPrefix = "local/"

    // MARK: Downloads

    /// The Downloads view's rows (6.5), newest first: every download of this run and those
    /// the host kept from an earlier one, but not those cancelled or cleared, and of a
    /// download started again only the newest job. The host gives a download started again
    /// a new id, so a hidden job still hides the older jobs of its spec.
    public var downloads: [Download] {
        let catalog = overview?.catalog ?? []
        var specs: Set<JobSpec> = []
        var fetched: Set<String> = []
        var out: [Download] = []
        for job in list where job.spec.isPull {
            let file = fileName(job)
            if specs.contains(job.spec) || file.map(fetched.contains) == true { continue }
            specs.insert(job.spec)
            if let file { fetched.insert(file) }
            if hidden.contains(job.id) { continue }
            var download = Download(job, file: file, catalog: catalog)
            download.rates = rates[job.id] ?? []
            out.append(download)
        }
        return out
    }

    /// The downloads under way: starting, downloading or checking.
    public var activeDownloads: [Download] {
        downloads.filter(\.state.isActive)
    }

    /// The file a download fetches: from its notes, or once done from its result.
    private func fileName(_ job: Job) -> String? {
        if let file = files[job.id] { return file }
        if case .pull(let pulled) = job.result {
            return URL(fileURLWithPath: pulled.path).lastPathComponent
        }
        return nil
    }

    // MARK: The sidebar foot

    /// What the sidebar foot shows (6.1.1, plan-frontier 5.4): the local model row, and
    /// the transfers row for the downloads under way.
    public var foot: Foot {
        let active = activeDownloads
        return Foot(
            local: localModel, downloads: Array(active.prefix(2)),
            more: max(0, active.count - 2), transfers: Foot.Transfers(active))
    }

    /// The local model row: shown while a server runs or loads, or when the default model
    /// is local; from the models to choose, which say each server's state.
    private var localModel: Foot.Local? {
        let local = modelChoices.local
        let prefix = Self.localPrefix
        let chosen = defaultModel.flatMap { model -> String? in
            model.hasPrefix(prefix) ? String(model.dropFirst(prefix.count)) : nil
        }
        func named(_ row: ModelChoice) -> String { row.localID ?? row.name }
        let running = local.filter { if case .ready = $0.state { true } else { false } }
        if running.count > 1 {
            let name = running.first { named($0) == chosen }.map(named) ?? named(running[0])
            return Foot.Local(
                name: name, state: .several(running.count),
                memory: memory(of: running.map(named)))
        }
        if let server = running.first {
            let id = named(server)
            let queued = overview?.running.first { $0.model == id }?.queued?.count
            return Foot.Local(
                name: id, state: .ready, memory: memory(of: [id]),
                waiting: LocalQueues.of(env).queues[id]?.waiting.count ?? queued ?? 0)
        }
        if let loading = local.first(where: { if case .loading = $0.state { true } else { false } })
        {
            var row = Foot.Local(name: named(loading), state: .loading)
            if case .loading(_, _, let stage, let progress, let etaMs, _) = loading.state {
                row.load = LoadProgress(stage: stage, progress: progress, etaMs: etaMs)
            }
            return row
        }
        guard let chosen else { return nil }
        if case .failed = modelChoices.state(ofLocal: chosen) {
            return Foot.Local(name: chosen, state: .failed)
        }
        // Known only once the model manager has looked at this computer.
        if let overview, overview.machine.serverBinary == nil {
            return Foot.Local(name: chosen, state: .serverMissing)
        }
        return Foot.Local(name: chosen, state: .stopped)
    }

    /// What these running models take of the budget, from the overview's servers; `nil`
    /// while the overview, or a server's plan, is not known.
    private func memory(of ids: [String]) -> (usedMib: Int, budgetMib: Int)? {
        guard let overview else { return nil }
        var used = 0
        for id in ids {
            guard let parts = overview.running.first(where: { $0.model == id })?.memory else {
                return nil
            }
            used += parts.usedMib
        }
        return (used, overview.machine.budgetMb)
    }
}

extension JobSpec {
    /// A model download.
    fileprivate var isPull: Bool {
        if case .pull = self { return true }
        return false
    }
}

// MARK: - A download

extension JobsModel {
    /// A download as the Downloads view (6.5), the Installed view and the sidebar foot show
    /// it: its state, the file, the bar, the line of facts and the buttons the host can
    /// serve. A pure function of the job.
    public struct Download: Identifiable, Hashable, Sendable {
        /// The states of 6.5. "Waiting for a connection" is not among them: the host never
        /// waits; a lost connection fails the download, which shows as failed.
        public enum State: String, Hashable, Sendable, CaseIterable {
            /// Under way, its size not known yet: finding the file that fits, checking the
            /// part downloaded earlier. No bar: the spinner glyph and the host's words.
            case starting
            case downloading
            /// Every byte is in; the file's checksum is checked and it is added.
            case verifying
            /// Stopped (`cancelled`): it resumes when started again.
            case paused
            case failed
            case finished

            /// Under way.
            public var isActive: Bool {
                self == .starting || self == .downloading || self == .verifying
            }
        }

        /// The buttons of a download row (6.5).
        public enum Action: String, Hashable, Sendable, CaseIterable {
            case pause
            case resume
            case retry
            case cancel
            case remove
            case startSession

            public var label: String {
                switch self {
                case .pause: "Pause"
                case .resume: "Resume"
                case .retry: "Retry"
                case .cancel: "Cancel"
                case .remove: "Remove"
                case .startSession: "Start a session"
                }
            }
        }

        public var job: Job
        public var state: State
        /// The file in the mono font: the one being fetched, or what was asked for while
        /// it is not known.
        public var file: String
        /// The model's name, as the sidebar foot shows it: the catalog id, or what was
        /// asked for.
        public var name: String
        /// "62 %", beside the file while the size is known.
        public var percent: String?
        /// The bar's fraction; `nil`: no bar.
        public var fraction: Double?
        /// The line of facts: "2.1 of 3.4 GB · 14 MB/s · about 4 min left".
        public var facts: String
        /// What a finished download added: `local/granite-4.2-3b`.
        public var model: String?
        /// The buttons, in order.
        public var actions: [Action]
        /// The sidebar foot's line: "62 % · 4 min".
        public var footLine: String
        /// The transfer rates seen, oldest first, at most `JobsModel.rateSamples`: the area
        /// behind Activity's bar.
        public var rates: [Double] = []

        public var id: JobID { job.id }

        /// - Parameters:
        ///   - file: the file its notes named earlier, if any.
        ///   - catalog: the catalog, for the model's name.
        ///   - servesDiscard: the host serves `jobs.discard`, so a failed download can be
        ///     removed.
        public init(
            _ job: Job, file: String? = nil, catalog: [CatalogEntry] = [],
            servesDiscard: Bool = JobsModel.servesDiscard
        ) {
            self.job = job
            let state = Download.state(of: job)
            self.state = state
            let asked = Download.asked(job.spec)
            self.file = file ?? Download.file(in: job.note) ?? asked
            name = Download.entry(for: job.spec, in: catalog)?.id ?? asked
            if case .pull(let pulled) = job.result { model = pulled.model }

            let known = job.total > 0
            let rate = Download.rate(of: job)
            let left = Double(max(0, job.total - job.done))
            let percent = ModelsFormat.percent(Double(job.done), of: Double(job.total))
            self.percent = known && state != .finished && state != .starting ? percent : nil
            switch state {
            case .starting:
                fraction = nil
                facts = job.note.map(ModelsFormat.sentence) ?? ModelsWords.starting
                footLine = facts
                actions = [.pause, .cancel]
            case .downloading:
                fraction = job.fraction
                var parts = [ModelsFormat.bytes(job.done, of: job.total)]
                var foot = [percent]
                if let rate {
                    parts.append(ModelsFormat.bytesPerSecond(Int(rate.rounded())))
                    if left > 0 {
                        let eta = ModelsFormat.estimate(left / rate)
                        parts.append("about \(eta) left")
                        foot.append(eta)
                    }
                }
                facts = parts.joined(separator: " · ")
                footLine = foot.joined(separator: " · ")
                actions = [.pause, .cancel]
            case .verifying:
                fraction = 1
                facts = ModelsWords.checkingSHA
                footLine = percent
                actions = []
            case .paused:
                fraction = known ? job.fraction : nil
                facts =
                    known
                    ? "Paused at \(ModelsFormat.bytes(job.done, of: job.total))"
                    : job.done > 0 ? "Paused at \(ModelsFormat.bytes(job.done))" : "Paused"
                footLine = facts
                actions = [.resume, .cancel]
            case .failed:
                fraction = known ? job.fraction : nil
                var reason = ModelsFormat.stop(
                    ModelsFormat.sentence(job.message ?? ModelsWords.downloadFailed))
                if job.done > 0 { reason += " " + ModelsWords.partKept }
                facts = reason
                footLine = reason
                actions = servesDiscard ? [.retry, .remove] : [.retry]
            case .finished:
                fraction = nil
                var parts = ["Finished"]
                if case .pull(let pulled) = job.result {
                    parts.append(ModelsFormat.bytes(pulled.bytes))
                    if let model = pulled.model { parts.append("added as \(model)") }
                }
                facts = parts.joined(separator: " · ")
                footLine = facts
                actions = model == nil ? [] : [.startSession]
            }
        }

        /// The state of 6.5 a job is in.
        public static func state(of job: Job) -> State {
            switch job.state {
            case .done: .finished
            case .failed: .failed
            case .cancelled: .paused
            case .queued, .running, .unknown:
                job.total <= 0 ? .starting : job.done >= job.total ? .verifying : .downloading
            }
        }

        /// What a pull asked for, as a spec is written: `granite-4.2-3b`,
        /// `ibm-granite/granite-4.2-8b-GGUF:Q4_K_M`.
        static func asked(_ spec: JobSpec) -> String {
            switch spec {
            case .pull(let spec, let file): file.map { "\(spec):\($0)" } ?? spec
            case .validateKey(let provider, _), .listModels(let provider),
                .signIn(let provider, _, _), .signOut(let provider):
                provider
            case .bench(let model): model
            case .usageImport: "usage_import"
            case .update: "update"
            case .unknown(let kind): kind
            }
        }

        /// A download's rate in bytes a second: the host's (`JobEvent::Progress.rate`), else
        /// the speed its progress note ends with.
        public static func rate(of job: Job) -> Double? {
            if let rate = job.rate, rate > 0 { return Double(rate) }
            return rate(in: job.note)
        }

        /// The download speed a progress note ends with (", 18.4 MB/s"), in bytes a second.
        public static func rate(in note: String?) -> Double? {
            guard let note, let comma = note.range(of: ", ", options: .backwards) else {
                return nil
            }
            let words = note[comma.upperBound...].split(separator: " ")
            guard words.count == 2, let value = Double(words[0]), value > 0 else { return nil }
            let unit: Double
            switch words[1] {
            case "B/s": unit = 1
            case "KB/s": unit = 1e3
            case "MB/s": unit = 1e6
            case "GB/s": unit = 1e9
            default: return nil
            }
            return value * unit
        }

        /// The file a note names: a progress note is the file ("x.gguf", or "x.gguf (2/3)"
        /// for a part), then its speed once known (bridge-protocol 11); the host's line
        /// about the file it chose starts with it ("x.gguf · 2.0 GB · fits · 32K context").
        /// Other notes name no file.
        public static func file(in note: String?) -> String? {
            guard var text = note else { return nil }
            if rate(in: text) != nil, let comma = text.range(of: ", ", options: .backwards) {
                text = String(text[..<comma.lowerBound])
            }
            if let dot = text.range(of: " · ") {
                text = String(text[..<dot.lowerBound])
            }
            let name = text.trimmingCharacters(in: .whitespaces)
            let base = name.range(of: " (").map { String(name[..<$0.lowerBound]) } ?? name
            guard base.lowercased().hasSuffix(".gguf"), !base.contains(" ") else { return nil }
            return name
        }

        /// The catalog model a spec names: its id or repo, with a file or quantisation
        /// after a colon, or a huggingface.co link into the repo.
        public static func entry(for spec: JobSpec, in catalog: [CatalogEntry]) -> CatalogEntry? {
            guard case .pull(let text, _) = spec else { return nil }
            var name = text.trimmingCharacters(in: .whitespaces)
            if let host = name.range(of: "huggingface.co/") {
                name = name[host.upperBound...].split(separator: "/").prefix(2)
                    .joined(separator: "/")
            } else if let colon = name.lastIndex(of: ":") {
                name = String(name[..<colon])
            }
            return catalog.first {
                $0.id.caseInsensitiveCompare(name) == .orderedSame
                    || $0.repo.caseInsensitiveCompare(name) == .orderedSame
            }
        }
    }
}

// MARK: - The sidebar foot

extension JobsModel {
    /// What the sidebar foot shows (6.1.1).
    public struct Foot: Hashable, Sendable {
        /// The local model row.
        public struct Local: Hashable, Sendable {
            public enum State: Hashable, Sendable {
                case ready
                /// Several servers run.
                case several(Int)
                case loading
                case stopped
                /// The last start failed.
                case failed
                /// No llama-server was found.
                case serverMissing
            }

            /// How the second line is coloured.
            public enum Tone: Hashable, Sendable {
                case muted
                case warning
                case error
            }

            /// The model's id, `bonsai-2.5-27b`.
            public var name: String
            public var state: State
            /// What the running models take of the memory LOW may use, in MiB, once the
            /// model manager has the overview: "7.9 of 10.6 GB".
            public var memory: (usedMib: Int, budgetMib: Int)? {
                get { used.map { ($0, budget) } }
                set {
                    used = newValue?.usedMib
                    budget = newValue?.budgetMib ?? 0
                }
            }
            private var used: Int?
            private var budget = 0
            /// Sessions waiting for the model.
            public var waiting = 0
            /// While it loads: the stage and time the host reports, for the load sequence.
            public var load: LoadProgress?

            public init(
                name: String, state: State, memory: (usedMib: Int, budgetMib: Int)? = nil,
                waiting: Int = 0
            ) {
                self.name = name
                self.state = state
                self.memory = memory
                self.waiting = waiting
            }

            /// " · 7.9 of 10.6 GB", or nothing while it is not known.
            private var memoryWords: String {
                guard let used, budget > 0 else { return "" }
                return " · " + StatusFormat.memory(used, of: budget)
            }

            /// The second line: "Ready · 7.9 of 10.6 GB · 1 waiting", "Stopped · starts
            /// when a session needs it".
            public var line: String {
                switch state {
                case .ready: "Ready" + memoryWords + (waiting > 0 ? " · \(waiting) waiting" : "")
                case .several(let n): "\(n) models running" + memoryWords
                case .loading: "Loading"
                case .stopped: "Stopped · starts when a session needs it"
                case .failed: "Could not load"
                case .serverMissing: "llama.cpp not found"
                }
            }

            public var tone: Tone {
                switch state {
                case .serverMissing: .warning
                case .failed: .error
                case .ready, .several, .loading, .stopped: .muted
                }
            }

            /// The row has a Stop button: the model runs or loads.
            public var canStop: Bool {
                switch state {
                case .ready, .several, .loading: true
                case .stopped, .failed, .serverMissing: false
                }
            }

            /// The row's value for assistive technology (8.3: "Ready, 7.9 of 10.6
            /// gigabytes, 1 waiting").
            public var spoken: String {
                line.replacingOccurrences(of: " · ", with: ", ")
                    .replacingOccurrences(of: " GB", with: " gigabytes")
                    .replacingOccurrences(of: " MB", with: " megabytes")
            }
        }

        public var local: Local?
        /// The first two downloads under way.
        public var downloads: [Download]
        /// Downloads under way beyond those.
        public var more: Int
        /// The one transfers row (plan-frontier 5.4): the downloads under way, with a ring;
        /// `nil` when none is.
        public var transfers: Transfers?

        public init(
            local: Local?, downloads: [Download], more: Int, transfers: Transfers? = nil
        ) {
            self.local = local
            self.downloads = downloads
            self.more = more
            self.transfers = transfers
        }

        /// The transfers row: "2 downloads · 62 %", its ring the bytes done of all of them;
        /// a click opens the tray of their rows.
        public struct Transfers: Hashable, Sendable {
            /// Every download under way, newest first.
            public var downloads: [Download]
            /// The share done of the bytes known; `nil` while no size is known.
            public var fraction: Double?

            /// `nil` when nothing is under way.
            public init?(_ downloads: [Download]) {
                guard !downloads.isEmpty else { return nil }
                self.downloads = downloads
                let sized = downloads.filter { $0.job.total > 0 }
                let total = sized.reduce(0) { $0 + $1.job.total }
                let done = sized.reduce(0) { $0 + min($1.job.done, $1.job.total) }
                fraction = total > 0 ? Double(done) / Double(total) : nil
            }

            /// "1 download", "2 downloads".
            public var count: String {
                downloads.count == 1 ? "1 download" : "\(downloads.count) downloads"
            }

            /// "2 downloads · 62 %", or the count alone while no size is known.
            public var line: String {
                guard let fraction else { return count }
                return count + " · " + ModelsFormat.percent(fraction, of: 1)
            }

            /// The row's value for assistive technology: "62 percent".
            public var spoken: String {
                guard let fraction else { return "" }
                return "\(ModelsFormat.percentValue(fraction, of: 1)) percent"
            }
        }

        /// "1 more download", "2 more downloads".
        public var moreLine: String? {
            switch more {
            case 0: nil
            case 1: "1 more download"
            default: "\(more) more downloads"
            }
        }
    }
}
