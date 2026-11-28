import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

@MainActor
@Suite("The model manager from the model overview")
struct ModelsModelTests {
    @Test("the fixture's overviews yield Installed, Catalog, Downloads and Running")
    func fourLists() async throws {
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
        #expect(models.catalogRows.map(\.id) == ["granite-4.2-3b", "bonsai-2-9b", "qwen3.5-4b"])
        #expect(models.catalogRows.map(\.entry.fit) == [.fits, .fits, .tight])
        #expect(models.catalogRows.map(\.action) == [.download, .download, .download])
        #expect(models.catalogRows.map(\.size) == ["1.5 GB", "2.0 GB", "3.0 GB"])
        #expect(models.hiddenCount == 10)
        #expect(models.downloads.map(\.state) == [.failed, .paused])
        #expect(ModelsModel.Tab.allCases.map(models.count) == [nil, nil, 2, nil])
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
        #expect(cards[0].actions == [.stop, .benchmark, .details])
        #expect(cards[0].isDefault == false)
        // The running server's memory parts (ui-spec 11.4, D8) give the memory-fit bar.
        #expect(
            cards[0].memory
                == ModelsModel.MemoryParts(
                    weightsMib: 1940, kvCacheMib: 576, computeMib: 433, budgetMib: 4437))
        #expect(models.runningCards.map(\.id) == ["granite-4.2-3b"])
        #expect(models.runningCards[0].actions == [.stop, .benchmark])
        #expect(models.catalogRows.first?.action == .installed)
        #expect(models.downloads.map(\.state) == [.failed, .paused, .finished])
        #expect(ModelsModel.Tab.allCases.map(models.count) == [1, nil, 2, 1])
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
        // Run, Benchmark, Make default and Remove… are offered.
        #expect(card.actions == [.run, .benchmark, .makeDefault, .remove])
        #expect(Set(Card.Action.allCases) == ModelsModel.served)

        await models.perform(.makeDefault, on: card)
        #expect(
            host.params(of: "settings.set") == [
                ["key": "default_model", "value": "local/granite-4.2-3b"]
            ])
        let after = try #require(models.installedCards.first)
        #expect(after.isDefault)
        #expect(after.actions == [.run, .benchmark, .remove])
        // The sidebar foot follows the new default.
        #expect(models.jobs.foot.local == .init(name: "granite-4.2-3b", state: .stopped))
    }

    @Test("Details opens Running; the view is remembered for the next start")
    func tabs() async throws {
        let env = JobsFixture.env(defaultModel: nil)
        let overview = ModelsOverview(
            machine: JobsFixture.machine(), installed: [JobsFixture.installed("granite-4.2-3b")],
            running: [JobsFixture.server("granite-4.2-3b")])
        let models = ModelsModel(client: JobsFixture.host(overview), env: env)
        await models.jobs.refreshOverview()
        #expect(models.tab == .installed)
        let card = try #require(models.installedCards.first)
        #expect(card.actions == [.stop, .benchmark, .details])
        await models.perform(.details, on: card)
        #expect(models.tab == .running)
        #expect(ModelsModel(client: FakeHost(), env: env).tab == .running)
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
        #expect(running.actions == [.stop, .benchmark])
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
        #expect(stopped.actions == [.run, .benchmark, .makeDefault, .remove])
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
        #expect(failed.actions == [.tryAgain, .details])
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
        done.message = "Reads 412.5 tokens a second, writes 38.2"
        done.result = .bench(BenchResult(model: "granite-4.2-3b", readTPS: 412.5, genTPS: 38.2))
        models.apply(.job(done))
        let after = try #require(models.runningCards.first)
        #expect(after.benchmarking == false)
        #expect(
            after.measured == [
                .init(label: "Reads", value: "413 tok/s"),
                .init(label: "Writes", value: "38 tok/s"),
            ])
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
        #expect(rows.count == 13)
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
}
