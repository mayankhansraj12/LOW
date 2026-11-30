import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The recorded download conversation (`jobs_pull.jsonl`), played by a `FakeHost`.
@MainActor
enum JobsFixture {
    /// The host, and an environment that has had its `hello`.
    static func playing() async throws -> (FakeHost, AppEnvironment) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("jobs_pull"), on: host)
        let env = AppEnvironment.testing()
        env.info.update(
            try await host.hello(client: ClientInfo(name: "LOW.app", version: "0.1.0")))
        host.clearCalls()
        return (host, env)
    }

    /// Every `job.event` of the fixture, in order.
    static func jobEvents() throws -> [Job] {
        try Fixture.named("jobs_pull").events().compactMap { event in
            if case .job(let job) = event { return job }
            return nil
        }
    }

    /// A machine with 10.6 GB for models.
    static func machine(server: String? = "/opt/homebrew/bin/llama-server") -> Machine {
        Machine(
            os: "macos", osVersion: "macOS 27.0.1", arch: "aarch64", cpu: "Apple M5",
            cpuThreads: 10, ramTotalMb: 16_384, ramAvailableMb: 9000, appleSilicon: true,
            budgetMb: 10_854, serverBinary: server)
    }

    static func installed(_ id: String, fit: Fit = .fits, ctx: Int? = 65_536) -> InstalledModel {
        InstalledModel(
            id: id, model: "local/\(id)", path: "/models/\(id)-Q4_K_M.gguf",
            bytes: 1_900_000_000, fit: fit, ctx: ctx)
    }

    static func server(_ id: String, port: Int = 51_234) -> RunningServer {
        RunningServer(model: id, pid: 4242, port: port, ctx: 65_536, started: 1, owned: true)
    }

    /// An environment whose `hello` names a default model.
    static func env(defaultModel: String?) -> AppEnvironment {
        let paths = HostPaths(
            config: "/home/demo/.config/low", data: "/home/demo/.local/share/low",
            state: "/home/demo/.local/state/low", cache: "/home/demo/.cache/low")
        let hello = Hello(
            version: "0.1.0", hasConfig: true, defaultModel: defaultModel, totalRamMb: 16_384,
            paths: paths, theme: .lowDark)
        return AppEnvironment.testing(hello: hello)
    }

    /// A host that answers `models.overview` with `overview`.
    /// A local model to choose, in the state its server is in.
    static func choice(_ id: String, _ state: LocalState = .stopped) -> ModelChoice {
        ModelChoice(
            id: "local/\(id)", name: id, provider: "local", group: "Local models", source: .local,
            state: state, fit: .fits)
    }

    static func host(_ overview: ModelsOverview) -> FakeHost {
        let host = FakeHost()
        host.reply(RPC.ModelsOverview.self, with: overview)
        return host
    }
}

@MainActor
@Suite("Downloads and the sidebar foot from job events")
struct JobsModelTests {
    typealias Download = JobsModel.Download

    /// What a row shows, in one value.
    struct Row: Equatable, CustomStringConvertible {
        var state: Download.State
        var file: String
        var percent: String?
        var facts: String
        var actions: [Download.Action]

        init(
            _ state: Download.State, _ file: String, _ percent: String?, _ facts: String,
            _ actions: [Download.Action]
        ) {
            self.state = state
            self.file = file
            self.percent = percent
            self.facts = facts
            self.actions = actions
        }

        init(_ d: Download) {
            self.init(d.state, d.file, d.percent, d.facts, d.actions)
        }

        var description: String { "\(state) \(file) \(percent ?? "-") \(facts) \(actions)" }
    }

    @Test("each download state of 6.5 follows from the fixture's job events")
    func statesFromEvents() async throws {
        let (host, env) = try await JobsFixture.playing()
        let jobs = JobsModel(client: host, env: env)
        await jobs.refreshOverview()
        let events = try JobsFixture.jobEvents()
        #expect(events.count == 12)
        let finding = "Finding the file that fits this machine"
        let granite = "granite-4.2-3b-Q4_K_M.gguf"
        let granite8b = "granite-4.2-8b-Q4_K_M.gguf"
        let expected: [Row?] = [
            Row(.starting, "granite-4.2-3b", nil, finding, [.pause, .cancel]),
            Row(.downloading, granite, "0 %", "0 MB of 2.0 GB", [.pause, .cancel]),
            Row(
                .downloading, granite, "26 %",
                "537 MB of 2.0 GB · 18 MB/s · about 1.4 min left", [.pause, .cancel]),
            Row(
                .downloading, granite, "79 %", "1.6 of 2.0 GB · 18 MB/s · about 23 s left",
                [.pause, .cancel]),
            Row(
                .finished, granite, nil, "Finished · 2.0 GB · added as local/granite-4.2-3b",
                [.startSession]),
            Row(
                .starting, "ibm-granite/granite-4.2-8b-GGUF:Q4_K_M", nil, finding,
                [.pause, .cancel]),
            Row(
                .downloading, granite8b, "2 %",
                "105 MB of 4.9 GB · 18 MB/s · about 4.5 min left", [.pause, .cancel]),
            Row(.paused, granite8b, "2 %", "Paused at 105 MB of 4.9 GB", [.resume, .cancel]),
            // A key check and a model list are jobs, not downloads.
            nil,
            nil,
            Row(.starting, "qwen3.5-4b", nil, finding, [.pause, .cancel]),
            Row(
                .failed, "qwen3.5-4b", nil,
                "No model repo `ggml-org/Qwen3.5-4B-GGUF` with revision `main`.",
                [.retry, .remove]),
        ]
        for (job, want) in zip(events, expected) {
            jobs.apply(.job(job))
            let row = jobs.downloads.first { $0.id == job.id }
            #expect(row.map(Row.init) == want, "job \(job.id) \(job.state)")
        }
        // The bar: none while the size is unknown or once finished; grey while paused.
        let rows = Dictionary(uniqueKeysWithValues: jobs.downloads.map { ($0.id, $0) })
        #expect(rows[1]?.fraction == nil)
        #expect(rows[2]?.fraction == Double(104_857_600) / 4_900_000_000)
        #expect(rows[5]?.fraction == nil)
        #expect(rows[1]?.model == "local/granite-4.2-3b")
        #expect(jobs.downloads.map(\.id) == [5, 2, 1])
    }

    @Test("checking, a failure part way, a queued job and a pause before any byte")
    func otherStates() {
        let verifying = Job(
            id: 9, spec: .pull(spec: "gemma-4-e4b"), title: "Download gemma-4-e4b",
            state: .running, done: 4_600_000_000, total: 4_600_000_000,
            note: "gemma-4-E4B-it-Q4_K_M.gguf, 14.0 MB/s", started: 1, updated: 2)
        let checking = Download(verifying)
        #expect(
            Row(checking)
                == Row(.verifying, "gemma-4-E4B-it-Q4_K_M.gguf", "100 %", "Checking SHA-256", []))
        #expect(checking.fraction == 1)

        let broken = Job(
            id: 10, spec: .pull(spec: "qwen3.5-4b"), title: "Download qwen3.5-4b",
            state: .failed, done: 810_000_000, total: 3_000_000_000, message: "connection lost",
            started: 1, updated: 2)
        #expect(
            Row(Download(broken))
                == Row(
                    .failed, "qwen3.5-4b", "27 %",
                    "Connection lost. The part already downloaded is kept.", [.retry, .remove]))
        #expect(Download(broken).fraction == 0.27)
        // With `jobs.discard` served, a failed download can be removed.
        #expect(Download(broken, servesDiscard: false).actions == [.retry])
        #expect(JobsModel.servesDiscard)

        let queued = Job(
            id: 11, spec: .pull(spec: "bonsai-2-9b"), title: "Download bonsai-2-9b",
            state: .queued, started: 1, updated: 1)
        #expect(
            Row(Download(queued))
                == Row(.starting, "bonsai-2-9b", nil, "Starting", [.pause, .cancel]))
        #expect(Download(queued).fraction == nil)

        let early = Job(
            id: 12, spec: .pull(spec: "bonsai-2-9b"), title: "Download bonsai-2-9b",
            state: .cancelled, started: 1, updated: 1)
        #expect(
            Row(Download(early)) == Row(.paused, "bonsai-2-9b", nil, "Paused", [.resume, .cancel]))
        #expect(Download(early).fraction == nil)
    }

    @Test("a progress note names the file and its speed; other notes name nothing")
    func notes() {
        #expect(
            Download.file(in: "granite-4.2-3b-Q4_K_M.gguf, 18.4 MB/s")
                == "granite-4.2-3b-Q4_K_M.gguf")
        #expect(Download.file(in: "x-00001-of-00002.gguf (1/2)") == "x-00001-of-00002.gguf (1/2)")
        #expect(Download.file(in: "x.gguf · 2.0 GB · fits · 32K context") == "x.gguf")
        #expect(Download.file(in: "finding the file that fits this machine") == nil)
        #expect(Download.file(in: "warning: x.gguf is probably too big for this machine") == nil)
        #expect(Download.file(in: "checking the 1.2 GB downloaded earlier") == nil)
        #expect(Download.rate(in: "x.gguf, 18.4 MB/s") == 18_400_000)
        #expect(Download.rate(in: "x.gguf, 640 KB/s") == 640_000)
        #expect(Download.rate(in: "x.gguf") == nil)
    }

    @Test("downloads stopped in an earlier run are listed after a restart")
    func restart() async throws {
        let (host, env) = try await JobsFixture.playing()
        let jobs = JobsModel(client: host, env: env)
        try await jobs.load()
        #expect(host.calls.map(\.method) == ["jobs.list", "models.overview"])
        let rows = jobs.downloads
        #expect(rows.map(\.id) == [5, 2])
        #expect(rows.map(\.state) == [.failed, .paused])
        // The file is named only by the notes of a run; what was asked for stands in.
        #expect(rows.map(\.file) == ["qwen3.5-4b", "ibm-granite/granite-4.2-8b-GGUF:Q4_K_M"])
        #expect(rows.map(\.name) == ["qwen3.5-4b", "granite-4.2-8b"])
        #expect(rows[1].facts == "Paused at 105 MB of 4.9 GB")
        #expect(rows[1].actions == [.resume, .cancel])
        #expect(jobs.activeDownloads.isEmpty)
    }

    @Test("Resume, Pause, Retry and Cancel go through jobs.start and jobs.cancel")
    func buttons() async throws {
        let (host, env) = try await JobsFixture.playing()
        host.on(RPC.JobsDiscard.self) { _ in Empty() }
        let jobs = JobsModel(client: host, env: env)
        host.start { events in
            for event in events { jobs.apply(event) }
        }
        try await jobs.load()
        func row(_ id: JobID) -> Download? { jobs.downloads.first { $0.id == id } }
        host.clearCalls()

        // Resume: the same spec again; the host carries on from the part it kept.
        await jobs.perform(.resume, on: 2)
        await host.settle()
        #expect(host.calls.map(\.method) == ["jobs.start"])
        #expect(
            host.params(of: "jobs.start") == [
                [
                    "spec": [
                        "kind": "pull", "spec": "ibm-granite/granite-4.2-8b-GGUF", "file": "Q4_K_M",
                    ]
                ]
            ])
        #expect(row(2)?.state == .downloading)
        host.clearCalls()

        // Pause: jobs.cancel; its `cancelled` event comes before the reply.
        await jobs.perform(.pause, on: 2)
        await host.settle()
        #expect(host.calls.map(\.method) == ["jobs.cancel"])
        #expect(host.params(of: "jobs.cancel") == [["job": 2]])
        #expect(row(2)?.state == .paused)
        host.clearCalls()

        // Retry: the failed spec again.
        await jobs.perform(.retry, on: 5)
        await host.settle()
        #expect(
            host.params(of: "jobs.start") == [["spec": ["kind": "pull", "spec": "qwen3.5-4b"]]])
        #expect(row(5)?.state == .failed)
        host.clearCalls()

        // Cancel a paused download: nothing runs, so it is only forgotten with its part
        // (`jobs.discard`); the row goes.
        await jobs.perform(.cancel, on: 2)
        #expect(host.params(of: "jobs.discard") == [["job": 2]])
        #expect(!host.calls.contains { $0.method == "jobs.cancel" })
        #expect(row(2) == nil)
        host.clearCalls()

        // Remove on the failed download: `jobs.discard`, then the row goes.
        #expect(row(5)?.actions == [.retry, .remove])
        await jobs.perform(.remove, on: 5)
        #expect(host.params(of: "jobs.discard") == [["job": 5]])
        #expect(row(5) == nil)
        #expect(jobs.problem == nil)
    }

    @Test("Remove keeps the row and says why when the host refuses jobs.discard")
    func removeRefused() async throws {
        let failed = Job(
            id: 9, spec: .pull(spec: "qwen3.5-4b"), title: "Download qwen3.5-4b",
            state: .failed, done: 1, total: 10, message: "connection lost", started: 1,
            updated: 2)
        let host = FakeHost()
        host.reply(RPC.JobsList.self, with: JobList(jobs: [failed]))
        let jobs = JobsModel(client: host, env: .testing())
        try? await jobs.load()
        // Until the host serves it, `jobs.discard` answers `unsupported`.
        await jobs.perform(.remove, on: 9)
        #expect(host.params(of: "jobs.discard") == [["job": 9]])
        #expect(jobs.downloads.map(\.id) == [9])
        #expect(jobs.problem != nil)
    }

    @Test("Cancel stops a running download with jobs.cancel and takes its row away")
    func cancelRunning() async throws {
        let running = Job(
            id: 7, spec: .pull(spec: "gemma-4-e4b"), title: "Download gemma-4-e4b",
            state: .running, done: 1_200_000_000, total: 4_600_000_000,
            note: "gemma-4-E4B-it-Q4_K_M.gguf, 14.2 MB/s", started: 1, updated: 2)
        var stopped = running
        stopped.state = .cancelled
        stopped.note = nil
        stopped.message = "Cancelled. Starting it again resumes the download."
        let host = FakeHost()
        host.reply(RPC.JobsList.self, with: JobList(jobs: [running]))
        host.on(RPC.JobsCancel.self) { [stopped] _ in
            host.emit(.job(stopped))
            return Empty()
        }
        let jobs = JobsModel(client: host, env: .testing())
        host.start { events in
            for event in events { jobs.apply(event) }
        }
        try? await jobs.load()
        #expect(jobs.downloads.map(\.state) == [.downloading])
        #expect(jobs.downloads.first?.facts == "1.2 of 4.6 GB · 14 MB/s · about 4 min left")

        await jobs.perform(.cancel, on: 7)
        await host.settle()
        #expect(host.params(of: "jobs.cancel") == [["job": 7]])
        #expect(jobs.jobs[7]?.state == .cancelled)
        #expect(jobs.downloads.isEmpty)
    }

    @Test("a download resumed under a new id replaces its paused row, and cancelling it hides both")
    func resumedUnderNewID() async throws {
        let paused = Job(
            id: 3, spec: .pull(spec: "gemma-4-e4b"), title: "Download gemma-4-e4b",
            state: .cancelled, done: 1_200_000_000, total: 4_600_000_000, started: 1, updated: 2)
        var resumed = paused
        resumed.id = 8
        resumed.state = .running
        resumed.note = "gemma-4-E4B-it-Q4_K_M.gguf, 14.2 MB/s"
        var stopped = resumed
        stopped.state = .cancelled
        stopped.note = nil
        let host = FakeHost()
        host.reply(RPC.JobsList.self, with: JobList(jobs: [paused]))
        host.reply(RPC.JobsStart.self, with: JobStarted(job: resumed))
        host.on(RPC.JobsCancel.self) { [stopped] _ in
            host.emit(.job(stopped))
            return Empty()
        }
        let jobs = JobsModel(client: host, env: .testing())
        host.start { events in
            for event in events { jobs.apply(event) }
        }
        try? await jobs.load()
        #expect(jobs.downloads.map(\.id) == [3])

        // The host answers a resume with a new job; only it is listed.
        await jobs.perform(.resume, on: 3)
        #expect(jobs.downloads.map(\.id) == [8])
        #expect(jobs.downloads.map(\.state) == [.downloading])

        // Cancelled, it goes, and the older paused job of the same spec does not come back.
        await jobs.perform(.cancel, on: 8)
        await host.settle()
        #expect(host.params(of: "jobs.cancel") == [["job": 8]])
        #expect(jobs.downloads.isEmpty)
    }

    @Test("a cancel the host refuses keeps the row and says why")
    func cancelFails() async throws {
        let running = Job(
            id: 7, spec: .pull(spec: "gemma-4-e4b"), title: "Download gemma-4-e4b",
            state: .running, done: 1, total: 10, started: 1, updated: 2)
        let host = FakeHost()
        host.reply(RPC.JobsList.self, with: JobList(jobs: [running]))
        host.fail("jobs.cancel", .io, "the part file could not be closed")
        let jobs = JobsModel(client: host, env: .testing())
        try? await jobs.load()
        await jobs.perform(.cancel, on: 7)
        #expect(jobs.downloads.map(\.id) == [7])
        #expect(jobs.problem == "the part file could not be closed")
        jobs.dismissProblem()
        #expect(jobs.problem == nil)
    }

    @Test("Clear finished takes the finished rows away")
    func clearFinished() async throws {
        let (host, env) = try await JobsFixture.playing()
        let jobs = JobsModel(client: host, env: env)
        for job in try JobsFixture.jobEvents() { jobs.apply(.job(job)) }
        #expect(jobs.downloads.map(\.state) == [.failed, .paused, .finished])
        jobs.clearFinished()
        #expect(jobs.downloads.map(\.state) == [.failed, .paused])
    }

    @Test("the sidebar foot follows the fixture's jobs and servers")
    func footFollows() async throws {
        let (host, env) = try await JobsFixture.playing()
        let jobs = JobsModel(client: host, env: env)
        try await jobs.load()
        // First run: nothing installed or running, no default model, nothing under way.
        #expect(jobs.foot.local == nil)
        #expect(jobs.foot.downloads.isEmpty)

        let events = try JobsFixture.jobEvents()
        for job in events.prefix(3) { jobs.apply(.job(job)) }
        #expect(jobs.foot.downloads.map(\.name) == ["granite-4.2-3b"])
        #expect(jobs.foot.downloads.map(\.footLine) == ["26 % · 1.4 min"])
        jobs.apply(.job(events[3]))
        #expect(jobs.foot.downloads.map(\.footLine) == ["79 % · 23 s"])

        // Done: the row goes, and the overview, which was asked for, is asked for again.
        jobs.apply(.job(events[4]))
        #expect(jobs.foot.downloads.isEmpty)
        await jobs.settle()
        #expect(host.params(of: "models.overview").count == 2)
        // The model row follows the models to choose, which say the server runs.
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                JobsFixture.choice("granite-4.2-3b", .ready(port: 41231, ctx: 32768, owned: true))
            ]))
        await jobs.modelChoices.load()
        let local = try #require(jobs.foot.local)
        #expect(local.name == "granite-4.2-3b")
        #expect(local.line == "Ready")
        #expect(local.spoken == "Ready")
        #expect(local.tone == .muted)
        #expect(local.canStop)
    }

    @Test("the foot asks for the jobs alone, never the model overview")
    func footAsksNoOverview() async throws {
        let (host, env) = try await JobsFixture.playing()
        let jobs = JobsModel(client: host, env: env)
        await jobs.loadJobsIfNeeded()
        await jobs.loadJobsIfNeeded()
        #expect(host.calls.map(\.method) == ["jobs.list"])
        #expect(jobs.downloads.map(\.state) == [.failed, .paused])
    }

    @Test("the local model row: stopped, loading, failed, llama.cpp missing, several, cloud")
    func footStates() async {
        typealias Local = JobsModel.Foot.Local
        let ready = LocalState.ready(port: 51_234, ctx: 65_536, owned: true)
        /// The foot for the default model and the servers' states, from the models to
        /// choose; with `server`, the model manager has looked at this computer too.
        func foot(
            default model: String?, _ states: [String: LocalState] = [:],
            overview server: String?? = .none
        ) async -> Local? {
            let host = FakeHost()
            host.reply(
                RPC.ModelsList.self,
                with: ModelChoiceList(
                    models: ["bonsai-2.5-27b", "granite-4.2-3b"].map {
                        JobsFixture.choice($0, states[$0] ?? .stopped)
                    }))
            let jobs = JobsModel(client: host, env: JobsFixture.env(defaultModel: model))
            await jobs.modelChoices.load()
            if case .some(let server) = server {
                host.reply(
                    RPC.ModelsOverview.self,
                    with: ModelsOverview(machine: JobsFixture.machine(server: server)))
                await jobs.refreshOverview()
            }
            return jobs.foot.local
        }
        let stopped = await foot(default: "local/bonsai-2.5-27b")
        #expect(stopped == Local(name: "bonsai-2.5-27b", state: .stopped))
        #expect(stopped?.line == "Stopped · starts when a session needs it")
        #expect(stopped?.spoken == "Stopped, starts when a session needs it")
        #expect(stopped?.canStop == false)

        let loading = await foot(default: nil, ["granite-4.2-3b": .loading()])
        #expect(loading?.name == "granite-4.2-3b" && loading?.state == .loading)
        #expect(loading?.load == LoadProgress())
        #expect(loading?.line == "Loading")
        #expect(loading?.canStop == true)

        let failed = await foot(
            default: "local/bonsai-2.5-27b", ["bonsai-2.5-27b": .failed(message: "exit 1")])
        #expect(failed?.line == "Could not load")
        #expect(failed?.tone == .error)

        let missing = await foot(default: "local/bonsai-2.5-27b", overview: .some(nil))
        #expect(missing == Local(name: "bonsai-2.5-27b", state: .serverMissing))
        #expect(missing?.line == "llama.cpp not found")
        #expect(missing?.tone == .warning)

        let two = ["granite-4.2-3b": ready, "bonsai-2.5-27b": ready]
        let several = await foot(default: "local/bonsai-2.5-27b", two)
        #expect(several == Local(name: "bonsai-2.5-27b", state: .several(2)))
        #expect(several?.line == "2 models running")

        let one = await foot(default: "anthropic/claude-opus-5-5", ["granite-4.2-3b": ready])
        #expect(one == Local(name: "granite-4.2-3b", state: .ready))

        let cloud = await foot(default: "anthropic/claude-opus-5-5")
        #expect(cloud == nil)
    }

    @Test("the Ready line says what the running models take of the budget, and who waits")
    func footMemory() async {
        let ready = LocalState.ready(port: 51_234, ctx: 65_536, owned: true)
        func parts(_ used: Int) -> MemoryParts {
            MemoryParts(
                weightsMib: used - 1000, kvMib: 800, computeMib: 200, budgetMib: 10_854,
                ctx: 65_536, kv: "q8_0")
        }
        let host = FakeHost()
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [JobsFixture.choice("granite-4.2-3b", ready)]))
        let env = JobsFixture.env(defaultModel: "local/granite-4.2-3b")
        let queues = LocalQueues.of(env)
        let jobs = JobsModel(client: host, env: env)
        await jobs.modelChoices.load()
        // The overview is the model manager's; before it, the line has no figures.
        #expect(jobs.foot.local?.line == "Ready")
        var server = JobsFixture.server("granite-4.2-3b")
        server.memory = parts(8090)
        server.queued = ["s2"]
        host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(machine: JobsFixture.machine(), running: [server]))
        await jobs.refreshOverview()
        #expect(jobs.foot.local?.line == "Ready · 7.9 of 10.6 GB · 1 waiting")
        #expect(jobs.foot.local?.spoken == "Ready, 7.9 of 10.6 gigabytes, 1 waiting")
        // The host's queue events say who waits once they come.
        queues.apply(.app(.queue(model: "granite-4.2-3b", holder: "s1")))
        #expect(jobs.foot.local?.line == "Ready · 7.9 of 10.6 GB")

        // Two running: their sum.
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                JobsFixture.choice("granite-4.2-3b", ready),
                JobsFixture.choice("bonsai-2.5-27b", ready),
            ]))
        await jobs.modelChoices.load()
        var other = JobsFixture.server("bonsai-2.5-27b", port: 51_235)
        other.memory = parts(1228)
        host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(machine: JobsFixture.machine(), running: [server, other]))
        await jobs.refreshOverview()
        #expect(jobs.foot.local?.line == "2 models running · 9.1 of 10.6 GB")
    }

    @Test("two downloads at most in the foot, then how many more")
    func footMore() {
        let jobs = JobsModel(client: FakeHost(), env: .testing())
        for (id, spec) in [(1, "granite-4.2-3b"), (2, "bonsai-2-9b"), (3, "qwen3.5-4b")] {
            jobs.apply(
                .job(
                    Job(
                        id: JobID(id), spec: .pull(spec: spec), title: "Download \(spec)",
                        state: .running, done: 1, total: 4, started: 1, updated: 1)))
        }
        #expect(jobs.foot.downloads.map(\.name) == ["qwen3.5-4b", "bonsai-2-9b"])
        #expect(jobs.foot.more == 1)
        #expect(jobs.foot.moreLine == "1 more download")
        jobs.apply(
            .job(
                Job(
                    id: 4, spec: .pull(spec: "gemma-4-e4b"), title: "Download gemma-4-e4b",
                    state: .queued, started: 1, updated: 1)))
        #expect(jobs.foot.moreLine == "2 more downloads")
    }

    @Test("a download keeps its last 60 rates; the transfers row sums the downloads under way")
    func ratesAndTransfers() {
        let jobs = JobsModel(client: FakeHost(), env: .testing())
        #expect(jobs.foot.transfers == nil)
        for i in 1...70 {
            jobs.apply(
                .job(
                    Job(
                        id: 1, spec: .pull(spec: "granite-4.2-3b"), title: "Download",
                        state: .running, done: i, total: 100, started: 1, updated: i,
                        rate: i * 1_000_000)))
        }
        // The same event again adds no sample.
        jobs.apply(
            .job(
                Job(
                    id: 1, spec: .pull(spec: "granite-4.2-3b"), title: "Download",
                    state: .running, done: 70, total: 100, started: 1, updated: 70,
                    rate: 70_000_000)))
        let rates = jobs.downloads.first?.rates ?? []
        #expect(rates.count == JobsModel.rateSamples)
        #expect(rates.first == 11_000_000 && rates.last == 70_000_000)
        // The host's rate is the one the facts say.
        #expect(jobs.downloads.first?.facts.contains("70 MB/s") == true)
        jobs.apply(
            .job(
                Job(
                    id: 2, spec: .pull(spec: "bonsai-2-9b"), title: "Download", state: .running,
                    done: 30, total: 100, started: 2, updated: 2)))
        let transfers = jobs.foot.transfers
        #expect(transfers?.downloads.map(\.id) == [2, 1])
        #expect(transfers?.line == "2 downloads · 50 %")
        #expect(transfers?.spoken == "50 percent")
        // Paused, a download leaves the row.
        jobs.apply(
            .job(
                Job(
                    id: 2, spec: .pull(spec: "bonsai-2-9b"), title: "Download", state: .cancelled,
                    done: 30, total: 100, started: 2, updated: 3)))
        #expect(jobs.foot.transfers?.line == "1 download · 70 %")
        // A download whose size is not known yet: the count alone.
        let only = JobsModel(client: FakeHost(), env: .testing())
        only.apply(
            .job(
                Job(
                    id: 5, spec: .pull(spec: "x"), title: "Download", state: .running,
                    started: 1, updated: 1)))
        #expect(only.foot.transfers?.line == "1 download")
        #expect(only.foot.transfers?.fraction == nil)
    }

    @Test("a loading local model gives the foot's row its stage and time left")
    func footLoad() async {
        let host = FakeHost()
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                JobsFixture.choice(
                    "granite-4.2-3b", .loading(stage: .warm, progress: 0.85, etaMs: 400))
            ]))
        let jobs = JobsModel(client: host, env: .testing())
        await jobs.modelChoices.load()
        #expect(jobs.foot.local?.state == .loading)
        #expect(jobs.foot.local?.load == LoadProgress(stage: .warm, progress: 0.85, etaMs: 400))
    }
}
