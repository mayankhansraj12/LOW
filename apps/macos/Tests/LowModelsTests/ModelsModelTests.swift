import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("The model manager from the model overview")
struct ModelsModelTests {
    @Test("the fixture's overviews yield the Library, Discover and Activity")
    func threeViews() async throws {
        let (host, env) = try await JobsFixture.playing()
        let models = ModelsModel(client: host, env: env)
        host.start { events in
            for event in events { models.apply(event) }
        }
        try await models.load()

        // First run: nothing installed or running; a catalog sized to an 8 GB Mac; the two
        // downloads the host kept.
        #expect(
            models.machine?.line
                == "8 GB memory · Apple M2 · 4.3 GB usable for models")
        #expect(models.machine?.serverPath == "/opt/homebrew/bin/llama-server")
        #expect(models.installedCards.isEmpty)
        #expect(models.runningCards.isEmpty)
        #expect(
            models.catalogRows.map(\.id) == [
                "internvl3-2b", "granite-4.2-3b", "bonsai-2-9b", "qwen3-vl-4b", "qwen3.5-4b",
            ])
        #expect(models.catalogRows.map(\.entry.fit) == [.fits, .fits, .fits, .fits, .tight])
        #expect(models.catalogRows.allSatisfy { $0.action == .download })
        #expect(
            models.catalogRows.map(\.size) == ["1.1 GB", "1.5 GB", "2.0 GB", "2.5 GB", "3.0 GB"])
        #expect(models.hiddenCount == 11)
        #expect(models.downloads.map(\.state) == [.failed, .paused])
        #expect(ModelsModel.Tab.allCases.map(models.count) == [nil, nil, 2])
        #expect(models.modelsFolder == "/Users/demo/.local/share/low/models")

        // "Download" on the catalog's first model: jobs.start with its id.
        host.clearCalls()
        await models.download("granite-4.2-3b")
        #expect(
            host.params(of: "jobs.start") == [["spec": ["kind": "pull", "spec": "granite-4.2-3b"]]])
        await host.settle()
        await models.jobs.settle()

        // Downloaded, and the overview asked for again: installed, and its server runs.
        let cards = models.installedCards
        #expect(cards.map(\.id) == ["granite-4.2-3b"])
        #expect(cards[0].state == .running)
        #expect(cards[0].file == "granite-4.2-3b-Q4_K_M.gguf")
        #expect(cards[0].facts == "2.0 GB on disk · port 41231 · 32K context")
        #expect(cards[0].actions == [.stop])
        #expect(cards[0].menu == [.benchmark, .makeDefault, .details])
        #expect(cards[0].isDefault == false)
        // The running server's memory parts (ui-spec 11.4, D8) give the memory-fit bar.
        #expect(
            cards[0].memory
                == ModelsModel.MemoryParts(
                    weightsMib: 1940, kvCacheMib: 576, computeMib: 433, budgetMib: 4437))
        #expect(models.runningCards.map(\.id) == ["granite-4.2-3b"])
        #expect(models.runningCards[0].actions == [.stop])
        #expect(models.libraryCards.map(\.id) == ["granite-4.2-3b"])
        #expect(models.catalogRows.first { $0.id == "granite-4.2-3b" }?.action == .installed)
        #expect(models.downloads.map(\.state) == [.failed, .paused, .finished])
        #expect(ModelsModel.Tab.allCases.map(models.count) == [1, nil, 2])
        // The machine line's rail: the running server's parts on the budget.
        #expect(models.memoryRail?.line == "2.9 of 4.3 GB")
        #expect(models.memoryRail?.parts.map(\.model) == ["granite-4.2-3b"])
        // Activity: the two kept from before (newer jobs), then the finished download.
        let states = models.activity.compactMap { item -> JobsModel.Download.State? in
            if case .download(let d) = item { return d.state }
            return nil
        }
        #expect(states == [.failed, .paused, .finished])
    }

    @Test("a stopped model offers Make default, which sets default_model")
    func makeDefault() async throws {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(),
            installed: [JobsFixture.installed("granite-4.2-3b")], running: [])
        let host = JobsFixture.host(overview)
        host.on(RPC.SettingsSet.self) { _ in Empty() }
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        let card = try #require(models.installedCards.first)
        #expect(card.state == .stopped)
        #expect(card.fit == .fits)
        #expect(card.facts == "1.9 GB on disk · 64K context")
        // Run, then Benchmark, Make default, Details and Remove… in its menu.
        #expect(card.actions == [.run])
        #expect(card.menu == [.benchmark, .makeDefault, .details, .remove])
        #expect(Set(Card.Action.allCases) == ModelsModel.served)

        await models.perform(.makeDefault, on: card)
        #expect(
            host.params(of: "settings.set") == [
                ["key": "default_model", "value": "local/granite-4.2-3b"]
            ])
        let after = try #require(models.installedCards.first)
        #expect(after.isDefault)
        #expect(after.actions == [.run])
        #expect(after.menu == [.benchmark, .details, .remove])
        // The sidebar foot follows the new default.
        #expect(models.jobs.foot.local == .init(name: "granite-4.2-3b", state: .stopped))
    }

    @Test("Details opens the detail panel; the view is remembered for the next start")
    func tabs() async throws {
        let env = JobsFixture.env(defaultModel: nil)
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")],
            running: [JobsFixture.server("granite-4.2-3b")])
        let models = ModelsModel(client: JobsFixture.host(overview), env: env)
        await models.jobs.refreshOverview()
        #expect(models.tab == .library)
        let card = try #require(models.installedCards.first)
        #expect(card.actions == [.stop])
        await models.perform(.details, on: card)
        #expect(models.tab == .library)
        #expect(models.detail == "granite-4.2-3b")
        #expect(models.detailCard?.id == "granite-4.2-3b")
        models.closeDetail()
        #expect(models.detail == nil && models.plan == nil)
        #expect(ModelsModel(client: FakeHost(), env: env).tab == .library)
        #expect(models.runningCards.first?.facts == "1.9 GB on disk · port 51234 · 64K context")
    }

    @Test("the Running card offers Stop and calls it; a stopped one runs; a load stops")
    func runAndStop() async throws {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")],
            running: [JobsFixture.server("granite-4.2-3b")])
        let host = JobsFixture.host(overview)
        host.on(RPC.ModelsStop.self) { _ in Empty() }
        host.on(RPC.ModelsRun.self) { _ in Empty() }
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        let running = try #require(models.runningCards.first)
        #expect(running.actions == [.stop])
        #expect(Card.Action.stop.label == "Stop")
        await models.perform(.stop, on: running)
        #expect(host.params(of: "models.stop") == [["model": "granite-4.2-3b"]])
        // Stopped, the overview it had is asked for again.
        #expect(host.params(of: "models.overview").count == 2)

        host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(
                machine: JobsFixture.machine(),
                installed: [JobsFixture.installed("granite-4.2-3b")]))
        await models.jobs.refreshOverview()
        let stopped = try #require(models.installedCards.first)
        #expect(stopped.actions == [.run])
        await models.perform(.run, on: stopped)
        #expect(host.params(of: "models.run") == [["model": "granite-4.2-3b"]])

        // While it loads: the Loading chip, and Cancel stops the load.
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [JobsFixture.choice("granite-4.2-3b", .loading())]))
        await models.jobs.modelChoices.load()
        let loading = try #require(models.installedCards.first)
        #expect(loading.state == .loading)
        #expect(loading.actions == [.cancel])
        #expect(loading.load == LoadProgress())
        await models.perform(.cancel, on: loading)
        #expect(host.params(of: "models.stop").count == 2)

        // A start that failed: "Could not load", Try again and Details.
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                JobsFixture.choice("granite-4.2-3b", .failed(message: "out of memory"))
            ]))
        await models.jobs.modelChoices.load()
        let failed = try #require(models.installedCards.first)
        #expect(failed.state == .failed("out of memory"))
        #expect(failed.actions == [.tryAgain])
        #expect(failed.menu == [.details, .remove])
        await models.perform(.tryAgain, on: failed)
        #expect(host.params(of: "models.run").count == 2)

        // In the app, Stop goes through the app, which asks first when sessions use it.
        var asked: [String] = []
        models.onStop = { asked.append($0) }
        await models.perform(.stop, on: running)
        #expect(asked == ["granite-4.2-3b"])
        #expect(host.params(of: "models.stop").count == 2)
    }

    @Test("Add a .gguf file adds it; Add from Hugging Face looks the repository up")
    func addAndLookUp() async throws {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")])
        let host = JobsFixture.host(overview)
        host.on(RPC.ModelsAddFile.self) { _ in ModelAdded(id: "qwen3-4b-q4_k_m") }
        let files = RepoFiles(
            repo: "ibm-granite/granite-4.2-8b-GGUF",
            files: [
                RepoFile(label: "granite-4.2-8b-Q4_K_M.gguf", size: 4_920_000_000, fit: .fits),
                RepoFile(
                    label: "granite-4.2-8b-F16-00001-of-00002.gguf (2 parts)",
                    size: 16_300_000_000, fit: .noFit),
            ], recommended: 0, targetCtx: 65536)
        host.on(RPC.ModelsFiles.self) { _ in files }
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()

        await models.addFile("/Users/demo/Downloads/Qwen3-4B-Q4_K_M.gguf")
        #expect(
            host.params(of: "models.add_file") == [
                ["path": "/Users/demo/Downloads/Qwen3-4B-Q4_K_M.gguf"]
            ])
        #expect(models.problem == nil)
        host.fail("models.add_file", .badParams, "notes.txt is not a readable GGUF file")
        await models.addFile("notes.txt")
        #expect(models.problem == "notes.txt is not a readable GGUF file")

        await models.lookUp(" ibm-granite/granite-4.2-8b-GGUF ")
        #expect(host.params(of: "models.files") == [["spec": "ibm-granite/granite-4.2-8b-GGUF"]])
        #expect(models.lookup == .files(spec: "ibm-granite/granite-4.2-8b-GGUF", files))
        #expect(files.files[1].file == "granite-4.2-8b-F16-00001-of-00002.gguf")
        host.fail("models.files", .io, "someone/not-a-repo was not found on Hugging Face")
        await models.lookUp("someone/not-a-repo")
        #expect(
            models.lookup
                == .failed(
                    spec: "someone/not-a-repo",
                    message: "someone/not-a-repo was not found on Hugging Face"))
    }

    @Test("Remove… deletes the model and its file; a refusal says why; the app asks first")
    func remove() async throws {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")])
        let host = JobsFixture.host(overview)
        host.on(RPC.ModelsDelete.self) { _ in Empty() }
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        let card = try #require(models.installedCards.first)
        #expect(Card.Action.remove.label == "Remove…")
        await models.perform(.remove, on: card)
        #expect(
            host.params(of: "models.delete") == [["id": "granite-4.2-3b", "delete_file": true]])
        #expect(models.problem == nil)

        // In use: the host refuses, and the page says why.
        host.fail(
            "models.delete", .badParams,
            "granite-4.2-3b is in use by 1 session; close it or switch its model first")
        await models.remove("granite-4.2-3b")
        #expect(
            models.problem
                == "granite-4.2-3b is in use by 1 session; close it or switch its model first")

        // In the app, Remove… asks: "Remove granite-4.2-3b? The 1.9 GB file is deleted from
        // this computer."
        var asked: [String] = []
        models.onRemove = { asked.append($0.id) }
        await models.perform(.remove, on: card)
        #expect(asked == ["granite-4.2-3b"])
        let question = Confirmation.removeModel("granite-4.2-3b", bytes: 1_900_000_000)
        #expect(question.title == "Remove granite-4.2-3b?")
        #expect(question.message == "The 1.9 GB file is deleted from this computer.")
        #expect(question.actionLabel == "Remove")
    }

    @Test("Running reads each running model's log; a host without server.log leaves it out")
    func logs() async throws {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")],
            running: [JobsFixture.server("granite-4.2-3b")])
        let host = JobsFixture.host(overview)
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        await models.loadLogs()
        #expect(models.logs.isEmpty)
        host.reply(RPC.ServerLog.self, with: ServerLog(lines: ["main: server is listening"]))
        await models.loadLogs()
        #expect(host.params(of: "server.log").last == ["model": "granite-4.2-3b", "lines": 50])
        #expect(models.logs["granite-4.2-3b"] == ["main: server is listening"])
        #expect(
            ModelsModel.newestLog(
                of: "granite-4.2-3b",
                in: [
                    "server-granite-4.2-3b-1700000000.log", "server-granite-4.2-3b-1800000000.log",
                    "server-granite-4.2-3b-x.log", "server-other-1900000000.log", "host.log",
                ]) == "server-granite-4.2-3b-1800000000.log")
        #expect(ModelsModel.newestLog(of: "a b", in: ["server-a_b-5.log"]) == "server-a_b-5.log")
    }

    typealias Card = ModelsModel.Card

    @Test("Benchmark starts a bench job, shows the spinner meanwhile, then the speeds")
    func benchmark() async throws {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")],
            running: [JobsFixture.server("granite-4.2-3b")])
        let host = JobsFixture.host(overview)
        let started = Job(
            id: 7, spec: .bench(model: "granite-4.2-3b"), title: "Benchmark granite-4.2-3b",
            state: .running, started: 1, updated: 1)
        host.on(RPC.JobsStart.self) { _ in JobStarted(job: started) }
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        let card = try #require(models.runningCards.first)
        await models.perform(.benchmark, on: card)
        #expect(
            host.params(of: "jobs.start") == [
                ["spec": ["kind": "bench", "model": "granite-4.2-3b"]]
            ])
        #expect(models.isBenchmarking("granite-4.2-3b"))
        #expect(models.runningCards.first?.benchmarking == true)
        // Pressed again while it runs: nothing more is asked.
        await models.benchmark("granite-4.2-3b")
        #expect(host.params(of: "jobs.start").count == 1)

        var done = started
        done.state = .done
        done.message = "Input 412.5 tokens a second, output 38.2"
        done.result = .bench(BenchResult(model: "granite-4.2-3b", readTPS: 412.5, genTPS: 38.2))
        models.apply(.job(done))
        let after = try #require(models.runningCards.first)
        #expect(after.benchmarking == false)
        #expect(
            after.measured == ["reads 413 tok/s · writes 38 tok/s"])
        #expect(models.speeds("granite-4.2-3b").reads == 412.5)
        #expect(models.problem == nil)

        // A Benchmark that fails says why.
        var failed = started
        failed.id = 8
        failed.state = .failed
        failed.message = "the server answered 500"
        models.apply(.job(failed))
        #expect(models.problem == "the server answered 500")
        #expect(models.speeds("granite-4.2-3b").reads == nil)
    }

    @Test("a running server the config does not list still has a card")
    func strayServer() async {
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), running: [JobsFixture.server("qwen3.8-27b")])
        let models = ModelsModel(
            client: JobsFixture.host(overview), env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        #expect(models.installedCards.isEmpty)
        let card = models.runningCards.first
        #expect(card?.id == "qwen3.8-27b")
        #expect(card?.model == "local/qwen3.8-27b")
        #expect(card?.file == nil)
        #expect(card?.facts == "port 51234 · 64K context")
    }

    @Test("Show lists the models that are too big, their Download disabled")
    func tooBig() async throws {
        let (host, env) = try await JobsFixture.playing()
        let models = ModelsModel(client: host, env: env)
        try await models.load()
        models.showTooBig = true
        #expect(models.hiddenCount == 0)
        let rows = models.catalogRows
        #expect(rows.count == 16)
        #expect(
            rows.filter { $0.action == .tooBig }.map(\.id).prefix(2) == [
                "granite-4.2-8b", "gemma-4-e4b",
            ])
        #expect(rows.last?.size == "63.4 GB")
    }

    @Test("the machine line ends with llama.cpp's version when the host sends it")
    func machineLine() {
        var machine = JobsFixture.machine()
        #expect(
            ModelsModel.MachineSummary(machine).line
                == "16 GB memory · Apple M5 · 10.6 GB usable for models")
        machine.serverVersion = "b6123"
        #expect(
            ModelsModel.MachineSummary(machine).line
                == "16 GB memory · Apple M5 · 10.6 GB usable for models · llama.cpp b6123")
    }

    @Test("in low-memory mode a stopped model whose plan leaves under 1 GB warns on its card")
    func leavesLittle() async throws {
        // 9000 MB available; a plan of 8386 MiB leaves 614 MB.
        let plan = MemoryParts(
            weightsMib: 6000, kvMib: 2000, computeMib: 386, budgetMib: 10_854, ctx: 32_768,
            kv: "q8_0")
        var big = JobsFixture.installed("big")
        big.plan = plan
        var small = JobsFixture.installed("small")
        small.plan = MemoryParts(
            weightsMib: 1000, kvMib: 200, computeMib: 100, budgetMib: 10_854, ctx: 32_768,
            kv: "q8_0")
        var huge = JobsFixture.installed("huge")
        huge.plan = MemoryParts(
            weightsMib: 9000, kvMib: 2000, computeMib: 100, budgetMib: 10_854, ctx: 32_768,
            kv: "q8_0")
        let overview = ModelsOverview(
            machine: JobsFixture.machine(),
            installed: [big, small, huge, JobsFixture.installed("none")])
        func warnings(lowMemory: Bool, running: [RunningServer] = []) async -> [String?] {
            var o = overview
            o.running = running
            let host = JobsFixture.host(o)
            var hello = JobsFixture.env(defaultModel: nil).info.hello
            hello?.lowMemory = lowMemory
            let models = ModelsModel(client: host, env: .testing(hello: hello))
            await models.jobs.refreshOverview()
            return models.installedCards.map(\.warning)
        }
        let slow = "for everything else. LOW and other applications may become slow."
        #expect(
            await warnings(lowMemory: true) == [
                "This model leaves 614 MB \(slow)", nil, "This model leaves 0 MB \(slow)", nil,
            ])
        // Not outside low-memory mode, and not on a running model.
        #expect(await warnings(lowMemory: false) == [nil, nil, nil, nil])
        let server = RunningServer(model: "big", pid: 1, port: 41231, started: 0, owned: true)
        #expect(await warnings(lowMemory: true, running: [server]).first == .some(nil))
        // A GPU of its own: the model does not take the system's memory.
        var discrete = JobsFixture.machine()
        discrete.gpus = [
            Gpu(name: "RTX", backend: "cuda", totalMb: 24_000, freeMb: 20_000, unified: false)
        ]
        #expect(ModelsModel.leavesLittle(plan, on: discrete) == nil)
        discrete.gpus[0].unified = true
        #expect(ModelsModel.leavesLittle(plan, on: discrete) == 614)
    }

    @Test("Check again and Locate… ask the host to look at this computer again")
    func checkAgain() async throws {
        let overview = ModelsOverview(machine: JobsFixture.machine(server: nil))
        let host = JobsFixture.host(overview)
        host.on(RPC.SettingsSet.self) { _ in Empty() }
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        #expect(models.machine?.serverMissing == true)
        #expect(models.machine?.line == "16 GB memory · Apple M5 · 10.6 GB usable for models")
        await models.checkAgain()
        #expect(!models.checking)
        #expect(host.params(of: "models.overview").count == 2)
        await models.locateServer(at: "/opt/llama.cpp/bin/llama-server")
        #expect(
            host.params(of: "settings.set") == [
                ["key": "local.server_binary", "value": "/opt/llama.cpp/bin/llama-server"]
            ])
        #expect(host.params(of: "models.overview").count == 3)
    }

    @Test("a failed call becomes the page's problem until dismissed")
    func problems() async {
        let host = FakeHost()
        host.fail("jobs.start", .badParams, "nothing in o/m matches `Q9`")
        let models = ModelsModel(client: host, env: .testing())
        await models.download("o/m:Q9")
        #expect(models.problem == "nothing in o/m matches `Q9`")
        models.dismissProblem()
        #expect(models.problem == nil)
        await models.loadIfNeeded()
        #expect(models.problem == "FakeHost has no reply for `jobs.list`")
        #expect(!models.isLooking)
    }

    @Test("the manager shares the app's jobs when given them")
    func sharing() {
        let host = FakeHost()
        let env = AppEnvironment.testing()
        let jobs = JobsModel(client: host, env: env)
        let shared = ModelsModel(client: host, env: env, jobs: jobs)
        #expect(shared.jobs === jobs)
        let job = Job(
            id: 1, spec: .pull(spec: "granite-4.2-3b"), title: "Download granite-4.2-3b",
            state: .running, started: 1, updated: 1)
        // The app gives a shared JobsModel its events itself; the manager does not again.
        shared.apply(.job(job))
        #expect(jobs.jobs.isEmpty)
        let own = ModelsModel(client: host, env: env)
        own.apply(.job(job))
        #expect(own.jobs.jobs[1] == job)
    }

    @Test("catalog ids, repos, quantisations and links name their catalog model")
    func catalogNames() async throws {
        let (host, env) = try await JobsFixture.playing()
        let jobs = JobsModel(client: host, env: env)
        await jobs.refreshOverview()
        let catalog = try #require(jobs.overview?.catalog)
        func entry(_ spec: String) -> String? {
            JobsModel.Download.entry(for: .pull(spec: spec), in: catalog)?.id
        }
        #expect(entry("granite-4.2-8b") == "granite-4.2-8b")
        #expect(entry("ibm-granite/granite-4.2-8b-GGUF") == "granite-4.2-8b")
        #expect(entry("ibm-granite/granite-4.2-8b-GGUF:Q4_K_M") == "granite-4.2-8b")
        #expect(entry("bonsai-2.5-27b:Q2_0") == "bonsai-2.5-27b")
        #expect(
            entry("https://huggingface.co/ibm-granite/granite-4.2-3b-GGUF/blob/main/x.gguf")
                == "granite-4.2-3b")
        #expect(entry("someone/else") == nil)
    }

    @Test("the detail panel asks for a plan 150 ms after the context or KV cache last moved")
    func detailPlan() async throws {
        var installed = JobsFixture.installed("granite-4.2-3b")
        installed.plan = MemoryParts(
            weightsMib: 1843, kvMib: 1024, computeMib: 307, budgetMib: 10_854, ctx: 65_536,
            kv: "q8_0")
        let host = JobsFixture.host(
            ModelsOverview(machine: JobsFixture.machine(), installed: [installed]))
        host.on(RPC.ModelsPlan.self) { params in
            let ctx = params.ctx ?? 0
            return MemoryParts(
                weightsMib: 1843, kvMib: ctx / 16, computeMib: 307, budgetMib: 10_854,
                ctx: ctx, kv: params.kv ?? "f16")
        }
        let ticker = ManualTicker()
        var env = JobsFixture.env(defaultModel: nil)
        env.ticker = ticker
        let models = ModelsModel(client: host, env: env)
        await models.jobs.refreshOverview()
        models.openDetail("granite-4.2-3b")
        // At first the plan the overview had.
        #expect(models.plan?.ctx == 65_536 && models.plan?.kv == "q8_0")
        #expect(models.plan?.parts == installed.plan)
        #expect(models.plan?.fit == .fits)

        // Three moves in a row: one plan, for the last.
        models.planContext(16_384)
        models.planContext(131_072)
        models.planKV("f16")
        for _ in 0..<50 where ticker.sleeping == 0 { await Task.yield() }
        #expect(host.params(of: "models.plan").isEmpty)
        ticker.advance(by: .milliseconds(149))
        await Task.yield()
        #expect(host.params(of: "models.plan").isEmpty)
        ticker.advance(by: .milliseconds(1))
        await models.settlePlan()
        #expect(
            host.params(of: "models.plan") == [
                ["model": "granite-4.2-3b", "ctx": 131_072, "kv": "f16"]
            ])
        #expect(models.plan?.parts?.kvMib == 8192)
        #expect(models.plan?.parts?.usedMib == 10_342)
        // 10,342 of 10,854 MiB is above 95 %: tight.
        #expect(models.plan?.fit == .tight)

        // A refusal says why.
        host.fail("models.plan", .badParams, "no plan for that context")
        models.planContext(4096)
        for _ in 0..<50 where ticker.sleeping == 0 { await Task.yield() }
        ticker.advance(by: .milliseconds(150))
        await models.settlePlan()
        #expect(models.plan?.failure == "no plan for that context")
        #expect(models.plan?.isAsking == false)
    }

    @Test("a running model's panel lists who has it and who waits")
    func detailSessions() async throws {
        var server = JobsFixture.server("granite-4.2-3b")
        server.sessions = [SessionID("s1"), SessionID("s2")]
        server.holder = SessionID("s2")
        server.queued = [SessionID("s3")]
        let models = ModelsModel(
            client: JobsFixture.host(
                ModelsOverview(
                    machine: JobsFixture.machine(),
                    installed: [JobsFixture.installed("granite-4.2-3b")], running: [server])),
            env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        let list = models.sessions(of: "granite-4.2-3b")
        #expect(list.map(\.id) == [SessionID("s2"), SessionID("s1"), SessionID("s3")])
        #expect(list.map(\.state.words) == ["Has the model", "Uses the model", "Waiting"])
        #expect(models.sessions(of: "other").isEmpty)
    }

    @Test("the Library lists the cloud providers of the models to choose")
    func cloud() async throws {
        let host = JobsFixture.host(ModelsOverview(machine: JobsFixture.machine()))
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                JobsFixture.choice("granite-4.2-3b"),
                ModelChoice(
                    id: "anthropic/claude-opus-5-5", name: "claude-opus-5-5",
                    provider: "anthropic", group: "Anthropic", source: .apiKey),
                ModelChoice(
                    id: "anthropic/claude-haiku-5", name: "claude-haiku-5", provider: "anthropic",
                    group: "Anthropic", source: .apiKey),
                ModelChoice(
                    id: "chatgpt/gpt-6.2", name: "GPT-6.2", provider: "chatgpt",
                    group: "ChatGPT plan · ada@example.com", source: .chatgptPlan),
            ]))
        let models = ModelsModel(
            client: host, env: JobsFixture.env(defaultModel: "anthropic/claude-opus-5-5"))
        await models.jobs.modelChoices.load()
        #expect(models.cloudRows.map(\.title) == ["Anthropic", "ChatGPT plan · ada@example.com"])
        #expect(models.cloudRows.map(\.line) == ["2 models · default claude-opus-5-5", "1 model"])
    }

    @Test("Discover's chips and search keep their rows; an address offers a look-up")
    func discover() async throws {
        let entries = [
            CatalogEntry(
                id: "granite-4.2-3b", name: "IBM Granite 4.2 3B", about: "dense 3B",
                license: "Apache-2.0", repo: "ibm-granite/granite-4.2-3b-GGUF", smallestGb: 1.5,
                fit: .fits, tags: ["small"], ctx: 65_536),
            CatalogEntry(
                id: "qwen3.6-35b-a3b", name: "Qwen3.6 35B A3B", about: "MoE coder",
                license: "Apache-2.0", repo: "Qwen/Qwen3.6-35B-A3B-GGUF", smallestGb: 9,
                fit: .tight, tags: ["coding"]),
            CatalogEntry(
                id: "bonsai-2-9b", name: "Bonsai 2 9B", about: "ternary", license: "Apache-2.0",
                repo: "prism-ml/Bonsai-2-9B-GGUF", smallestGb: 2, fit: .fits,
                tags: ["small", "coding"]),
        ]
        let models = ModelsModel(
            client: JobsFixture.host(
                ModelsOverview(machine: JobsFixture.machine(), catalog: entries)),
            env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        func ids() -> [String] { models.discoverRows.map(\.id) }
        #expect(ids() == ["granite-4.2-3b", "qwen3.6-35b-a3b", "bonsai-2-9b"])
        #expect(models.discoverRows.first?.verdict == "Fits · 64K context")
        models.toggle(.coding)
        #expect(ids() == ["qwen3.6-35b-a3b", "bonsai-2-9b"])
        models.toggle(.fits)
        #expect(ids() == ["bonsai-2-9b"])
        models.toggle(.vision)
        #expect(ids().isEmpty)
        models.filters = []
        models.query = "granite"
        #expect(ids() == ["granite-4.2-3b"])
        #expect(models.queryAddress == nil)
        for (address, spec) in [
            ("ibm-granite/granite-4.2-8b-GGUF", "ibm-granite/granite-4.2-8b-GGUF"),
            ("hf.co/Qwen/Qwen3-8B-GGUF", "Qwen/Qwen3-8B-GGUF"),
            (
                "https://huggingface.co/ibm-granite/granite-4.2-8b-GGUF",
                "ibm-granite/granite-4.2-8b-GGUF"
            ),
        ] {
            models.query = address
            #expect(models.queryAddress == spec)
            // An address filters nothing.
            #expect(ids().count == 3)
        }
        for words in ["granite 8b", "a/b/c", "/x"] {
            models.query = words
            #expect(models.queryAddress == nil, "\(words)")
        }
    }

    @Test("Activity lists loads first, then downloads and Benchmarks, newest first")
    func activity() async throws {
        let host = JobsFixture.host(
            ModelsOverview(
                machine: JobsFixture.machine(),
                installed: [JobsFixture.installed("granite-4.2-3b"), JobsFixture.installed("big")]))
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                JobsFixture.choice(
                    "granite-4.2-3b", .loading(stage: .weights, progress: 0.4, etaMs: 9000)),
                JobsFixture.choice("big", .failed(message: "out of memory")),
            ]))
        let models = ModelsModel(client: host, env: JobsFixture.env(defaultModel: nil))
        await models.jobs.refreshOverview()
        await models.jobs.modelChoices.load()
        models.apply(
            .job(
                Job(
                    id: 3, spec: .bench(model: "granite-4.2-3b"), title: "Benchmark", state: .done,
                    result: .bench(
                        BenchResult(model: "granite-4.2-3b", readTPS: 412.5, genTPS: 38.2)),
                    started: 30, updated: 31)))
        models.apply(
            .job(
                Job(
                    id: 2, spec: .pull(spec: "bonsai-2-9b"), title: "Download", state: .running,
                    done: 1, total: 4, started: 20, updated: 21, rate: 14_000_000)))
        models.apply(
            .job(
                Job(
                    id: 4, spec: .bench(model: "big"), title: "Benchmark", state: .running,
                    started: 10, updated: 10)))
        #expect(
            models.activity.map(\.id) == [
                "load:granite-4.2-3b", "load:big", "bench:3", "download:2", "bench:4",
            ])
        #expect(models.loads.map(\.progress.stage) == [.weights, nil])
        #expect(models.loads.map(\.failure) == [nil, "out of memory"])
        #expect(
            models.benchmarks.map(\.words) == [
                ModelsWords.measuring, "Input 413 tok/s · Output 38 tok/s",
            ])
        // Activity counts what is under way: the load, the download and the Benchmark.
        #expect(models.count(.activity) == 3)
        // The loading card carries its stage for the load sequence.
        #expect(
            models.installedCards.first?.load
                == LoadProgress(stage: .weights, progress: 0.4, etaMs: 9000))
    }
}
