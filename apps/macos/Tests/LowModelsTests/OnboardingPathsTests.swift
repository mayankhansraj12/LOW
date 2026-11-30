import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Each path of step 2 to the end, with its effects through the host (ui-spec 12.4, M6):
/// a pull job started, a key stored and tested, a server detected and a model chosen.
@MainActor
@Suite("Onboarding: each path of step 2")
struct OnboardingPathsTests {
    // MARK: On this computer

    @Test("this computer: the machine, the models by fit, and the suggested one selected")
    func localOverview() async throws {
        let h = try OnboardingHarness()
        h.model.getStarted()
        #expect(h.model.step == .model)
        #expect(h.model.source == .local)
        await h.drain()
        let local = h.model.local
        #expect(local.phase == .ready)
        #expect(
            local.machineSummary
                == "This computer: 8 GB memory, Apple M2, about 4.3 GB usable for models")
        #expect(local.server == .found(path: "/opt/homebrew/bin/llama-server"))
        // The whole catalog, smallest first; the models that do not fit come last and
        // cannot be chosen.
        #expect(local.rows.count == 16)
        #expect(
            local.rows.filter(\.isSelectable).map(\.id) == [
                "internvl3-2b", "granite-4.2-3b", "bonsai-2-9b", "qwen3-vl-4b", "qwen3.5-4b",
            ])
        #expect(
            local.rows.dropFirst(5).map(\.id) == [
                "granite-4.2-8b", "gemma-4-e4b", "qwen3-vl-8b", "ministral-3-8b", "bonsai-2.5-27b",
                "gemma-4-12b", "gpt-oss-20b", "gemma-4-26b-a4b", "qwen3.8-27b", "qwen3.6-35b-a3b",
                "gpt-oss-120b",
            ])
        #expect(local.rows.dropFirst(5).allSatisfy { !$0.isSelectable && $0.fit == .noFit })
        let tooBig = try #require(local.rows.first { $0.id == "granite-4.2-8b" })
        #expect(tooBig.detail == "Needs 4.7 GB; this computer has 4.3 GB for models.")
        #expect(
            local.rows.last?.detail == "Needs 60.5 GB; this computer has 4.3 GB for models.")
        let first = try #require(local.rows.first { $0.id == "granite-4.2-3b" })
        #expect(first.name == "IBM Granite 4.2 3B")
        #expect(first.detail == "dense 3B, thinking on request · Apache-2.0")
        #expect(first.size == "1.5 GB")
        // `default_pick`: the largest that leaves 40 % of the 4.3 GB free, of the models
        // that do not need to read images (qwen3-vl-4b, 2.5 GB, would be larger).
        #expect(local.suggestedID == "bonsai-2-9b")
        #expect(local.rows.filter(\.isSuggested).map(\.id) == ["bonsai-2-9b"])
        #expect(local.selection == "bonsai-2-9b")
        #expect(h.model.canContinue)
        local.select("granite-4.2-8b")
        #expect(local.selection == "bonsai-2-9b", "a model that does not fit cannot be chosen")
    }

    @Test("this computer: Continue starts the pull and goes on; the model becomes the default")
    func localPull() async throws {
        let h = try OnboardingHarness()
        h.model.getStarted()
        await h.drain()
        // The fixture chose the smallest model.
        h.model.local.select("granite-4.2-3b")
        await h.model.continueToProject()
        #expect(h.model.step == .project, "you can continue while it downloads")
        #expect(h.jobSpecs == [["kind": "pull", "spec": "granite-4.2-3b"]])
        await h.drain()
        let download = try #require(h.model.local.download)
        #expect(download.phase == .finished(bytes: 2_034_219_520, model: "local/granite-4.2-3b"))
        #expect(download.file == "granite-4.2-3b-Q4_K_M.gguf")
        #expect(download.facts == "Finished · 2.0 GB · added as local/granite-4.2-3b")
        #expect(h.settings["default_model"] == "local/granite-4.2-3b")
        #expect(h.model.savedModel == "local/granite-4.2-3b")
        #expect(h.model.hasModel)
        // The downloaded row is ready now: Continue would not download it again.
        #expect(h.model.local.choice == .model("local/granite-4.2-3b"))
    }

    @Test("this computer: Start while the download runs opens the session once it is done")
    func localStartWhileDownloading() async throws {
        let folder = try temporaryFolder("api-server")
        let h = try OnboardingHarness(folder: folder)
        let jobs = ScriptedJobs(on: h.host, first: 7)
        h.host.on(RPC.SettingsSet.self) { _ in Empty() }
        h.host.on(RPC.ProjectsList.self) { _ in ProjectList(projects: []) }
        h.answerStart(model: "local/qwen3.5-4b")
        h.model.getStarted()
        await h.drain()
        h.model.local.select("qwen3.5-4b")
        await h.model.continueToProject()
        #expect(jobs.specs == [.pull(spec: "qwen3.5-4b")])
        let spec = JobSpec.pull(spec: "qwen3.5-4b")
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    7, spec, .running, done: 800_000_000, total: 3_000_000_000,
                    note: "Qwen3.5-4B-Q4_K_M.gguf", at: 10)))
        await h.drain()

        await h.model.project.chooseFolder()
        #expect(h.model.canStart)
        await h.model.finish()
        #expect(h.model.outcome == .finished)
        #expect(h.model.pendingProject?.path == folder.path)
        #expect(h.model.session == nil, "no model yet")
        #expect(h.model.banner == .downloading(name: "qwen3.5-4b", percent: 27))
        #expect(
            h.model.banner?.text
                == "qwen3.5-4b is downloading (27 %). Your first message is sent when it is ready.")
        #expect(h.model.banner?.isAppBanner == false)
        #expect(h.handoffs.count == 1)

        let pulled = PulledModel(
            model: "local/qwen3.5-4b", path: "/m/Qwen3.5-4B-Q4_K_M.gguf", bytes: 3_000_000_000,
            fetched: 3_000_000_000, source: "https://huggingface.co/x")
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    7, spec, .done, done: 3_000_000_000, total: 3_000_000_000,
                    result: .pull(pulled), at: 200)))
        await h.drain()
        #expect(h.settings["default_model"] == "local/qwen3.5-4b")
        #expect(h.settings["permissions.default_mode"] == "ask")
        #expect(h.model.banner == nil)
        let opened = try #require(h.model.session)
        #expect(opened.model == "local/qwen3.5-4b")
        #expect(h.model.pendingProject == nil)
        #expect(
            h.host.params(of: "session.open")
                == [["new": ["project": .string(opened.project.rawValue), "model": nil]]])
        #expect(h.handoffs.last == .session(opened))
    }

    @Test("this computer: llama.cpp not found offers the install command, Locate and Check again")
    func localServerMissing() async throws {
        let h = try OnboardingHarness(fixture: nil)
        var machine = ModelsOverview(
            machine: Machine(
                os: "macos", osVersion: "macOS 27.0", arch: "aarch64", cpu: "Apple M5",
                cpuThreads: 10, ramTotalMb: 16384, ramAvailableMb: 12000, appleSilicon: true,
                budgetMb: 10854))
        let overview = Box(machine)
        h.host.on(RPC.ModelsOverview.self) { _ in overview.value }
        h.host.on(RPC.SettingsSet.self) { _ in Empty() }
        h.model.getStarted()
        await h.drain()
        let local = h.model.local
        #expect(local.server == .missing)
        #expect(
            local.machineSummary
                == "This computer: 16 GB memory, Apple M5, about 10.6 GB usable for models")
        #expect(local.nothingFits?.hasPrefix("No suggested model fits in 10.6 GB.") == true)

        local.copyInstallCommand()
        #expect((h.env.clipboard as? MemoryClipboard)?.contents == "brew install llama.cpp")
        #expect(local.installCommandCopied)

        machine.machine.serverBinary = "/usr/local/bin/llama-server"
        overview.value = machine
        await local.locate("/usr/local/bin/llama-server")
        #expect(h.settings["local.server_binary"] == "/usr/local/bin/llama-server")
        #expect(local.server == .found(path: "/usr/local/bin/llama-server"))
        #expect(h.host.params(of: "models.overview").count == 2, "looked again")
    }

    @Test("this computer: a model already installed is chosen and made the default at once")
    func localInstalled() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let installed = InstalledModel(
            id: "granite-4.2-3b", model: "local/granite-4.2-3b",
            path: "/m/granite-4.2-3b-Q4_K_M.gguf", bytes: 2_034_219_520, fit: .fits, ctx: 32768)
        h.host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(
                machine: Machine(
                    os: "macos", osVersion: "macOS 27.0", arch: "aarch64", cpu: "Apple M2",
                    cpuThreads: 8, ramTotalMb: 8192, ramAvailableMb: 3120, appleSilicon: true,
                    budgetMb: 4437, serverBinary: "/opt/homebrew/bin/llama-server"),
                installed: [installed]))
        h.host.on(RPC.SettingsSet.self) { _ in Empty() }
        h.model.getStarted()
        await h.drain()
        let row = try #require(h.model.local.rows.first)
        #expect(row.context == "32K context")
        #expect(row.detail == "granite-4.2-3b-Q4_K_M.gguf")
        #expect(row.isSuggested)
        #expect(h.model.local.choice == .model("local/granite-4.2-3b"))
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        #expect(h.jobSpecs.isEmpty, "nothing to download")
        #expect(h.settings["default_model"] == "local/granite-4.2-3b")
    }

    @Test("this computer: Choose a file… adds the .gguf at once and makes it the choice")
    func localFile() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let machine = Machine(
            os: "macos", osVersion: "macOS 27.0", arch: "aarch64", cpu: "Apple M2",
            cpuThreads: 8, ramTotalMb: 8192, ramAvailableMb: 3120, appleSilicon: true,
            budgetMb: 4437, serverBinary: "/opt/homebrew/bin/llama-server")
        h.host.reply(RPC.ModelsOverview.self, with: ModelsOverview(machine: machine))
        let added = InstalledModel(
            id: "my-model-q4_k_m", model: "local/my-model-q4_k_m",
            path: "/Users/demo/models/My-Model-Q4_K_M.gguf", bytes: 2_034_219_520, fit: .fits,
            ctx: 32768)
        let host = h.host
        h.host.on(RPC.ModelsAddFile.self) { _ in
            // The host lists the file from now on.
            host.reply(
                RPC.ModelsOverview.self, with: ModelsOverview(machine: machine, installed: [added]))
            return ModelAdded(id: "my-model-q4_k_m")
        }
        h.host.on(RPC.SettingsSet.self) { _ in Empty() }
        h.model.getStarted()
        await h.drain()
        let local = h.model.local
        local.select(OnboardingModel.LocalPath.otherID)
        await local.addFile("/Users/demo/models/My-Model-Q4_K_M.gguf")
        #expect(
            h.host.params(of: "models.add_file") == [
                ["path": "/Users/demo/models/My-Model-Q4_K_M.gguf"]
            ])
        #expect(h.host.params(of: "models.overview").count == 2, "looked again")
        #expect(!local.adding && local.error == nil)
        #expect(local.selection == "my-model-q4_k_m")
        #expect(local.choice == .model("local/my-model-q4_k_m"))
        #expect(local.rows.first?.context == "32K context")
        await h.model.continueToProject()
        #expect(h.settings["default_model"] == "local/my-model-q4_k_m")

        // A file the host refuses: its words, and the choice stays.
        h.host.fail("models.add_file", .badParams, "/tmp/x.txt is not a .gguf file")
        await local.addFile("/tmp/x.txt")
        #expect(local.error?.contains("/tmp/x.txt is not a .gguf file") == true)
        #expect(local.selection == "my-model-q4_k_m")
        #expect(h.host.params(of: "models.overview").count == 2)
    }

    @Test("this computer: Other pulls a Hugging Face repository")
    func localOther() async throws {
        let h = try OnboardingHarness()
        h.model.getStarted()
        await h.drain()
        h.model.local.select(OnboardingModel.LocalPath.otherID)
        #expect(!h.model.canContinue, "nothing typed yet")
        h.model.local.setOther("  ibm-granite/granite-4.2-8b-GGUF:Q4_K_M ")
        #expect(h.model.canContinue)
        #expect(
            h.model.local.choice == .pull(spec: "ibm-granite/granite-4.2-8b-GGUF:Q4_K_M", row: nil))
    }

    // MARK: Cloud API key

    @Test("cloud key: the key is tested, stored with keys.set, and the model made the default")
    func cloud() async throws {
        let h = try OnboardingHarness()
        h.host.on(RPC.KeysSet.self) { _ in Empty() }
        h.model.getStarted()
        h.model.choose(.cloud)
        await h.drain()
        let cloud = h.model.cloud
        #expect(cloud.provider == .chatgpt, "the first provider")
        cloud.choose(.anthropic)
        #expect(!cloud.canTest, "no key yet")
        cloud.setKey("test-key-not-real")
        #expect(cloud.canTest)
        #expect(!h.model.canContinue, "not tested")

        await cloud.test()
        await h.drain()
        #expect(cloud.check == .works)
        #expect(cloud.checkText == "Key works · 2 models")
        #expect(cloud.models.map(\.id) == ["claude-opus-5-5", "claude-sonnet-5"])
        #expect(cloud.model == "claude-opus-5-5")
        #expect(cloud.canChooseModel)
        #expect(h.model.canContinue)
        // The key went to the host once, in the job's spec.
        #expect(
            h.jobSpecs == [
                ["kind": "validate_key", "provider": "anthropic", "key": "test-key-not-real"]
            ])

        cloud.chooseModel("claude-sonnet-5")
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        #expect(
            h.host.params(of: "keys.set") == [
                ["provider": "anthropic", "key": "test-key-not-real"]
            ])
        #expect(h.settings["default_model"] == "anthropic/claude-sonnet-5")
        #expect(h.model.savedModel == "anthropic/claude-sonnet-5")
        // Stored: the key is no longer kept, and it never prints.
        #expect(cloud.key.isBlank)
        let secret = OnboardingModel.Secret("sk-ant-secret")
        #expect("\(secret)" == "Secret(***)")
        #expect(String(reflecting: secret) == "Secret(***)")
        #expect(Mirror(reflecting: secret).children.isEmpty)
        #expect(!"\(cloud.key)".contains("test-key"))
    }

    @Test("cloud key: a rejected key shows the provider's answer and Continue stays off")
    func cloudRejected() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.fail(RPC.KeysStatus.name, .unsupported, "not yet")
        h.model.getStarted()
        h.model.choose(.cloud)
        h.model.cloud.choose(.openai)
        h.model.cloud.setKey("sk-wrong")
        await h.model.cloud.test()
        #expect(h.model.cloud.check == .testing)
        #expect(h.model.cloud.checkText == "Testing")
        let spec = try #require(jobs.specs.first)
        #expect(spec == .validateKey(provider: "openai", key: "sk-wrong"))
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    1, spec, .done, message: "401: the key was rejected",
                    result: .validateKey(KeyCheckResult(provider: "openai", check: .rejected)))))
        await h.drain()
        #expect(h.model.cloud.check == .failed("401: the key was rejected"))
        #expect(!h.model.canContinue)
        // A new key starts over.
        h.model.cloud.setKey("sk-right")
        #expect(h.model.cloud.check == .idle)
    }

    @Test("cloud key: a test that lists no models asks for the list (OpenRouter)")
    func cloudList() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.model.getStarted()
        h.model.choose(.cloud)
        h.model.cloud.choose(.openrouter)
        h.model.cloud.setKey("sk-or-1")
        await h.model.cloud.test()
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    1, .validateKey(provider: "openrouter"), .done, message: "The key works.",
                    result: .validateKey(KeyCheckResult(provider: "openrouter", check: .works)))))
        await h.drain()
        #expect(h.model.cloud.check == .works)
        #expect(h.model.cloud.listing)
        #expect(!h.model.canContinue, "no model yet")
        #expect(jobs.specs.last == .listModels(provider: "openrouter"))
        let list = ModelList(
            provider: "openrouter",
            models: [ListedModel(id: "a/one"), ListedModel(id: "b/two", detail: "$1 in")],
            default: 1)
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    2, .listModels(provider: "openrouter"), .done, result: .listModels(list))))
        await h.drain()
        #expect(!h.model.cloud.listing)
        #expect(h.model.cloud.checkText == "Key works · 2 models")
        #expect(h.model.cloud.model == "b/two")
        #expect(h.model.cloud.defaultModel == "openrouter/b/two")
        #expect(h.model.canContinue)
    }

    @Test("cloud key: a key in the environment is tested and used without storing one")
    func cloudEnvironment() async throws {
        let h = try OnboardingHarness(fixture: "settings")
        let jobs = ScriptedJobs(on: h.host)
        h.model.getStarted()
        h.model.choose(.cloud)
        h.model.cloud.choose(.openai)
        await h.drain()
        #expect(h.model.cloud.savedKeyText == "Using OPENAI_API_KEY from your environment")
        #expect(h.model.cloud.canTest, "the key found is enough")
        await h.model.cloud.test()
        #expect(jobs.specs == [.validateKey(provider: "openai")], "no key is sent")
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    1, .validateKey(provider: "openai"), .done,
                    result: .validateKey(
                        KeyCheckResult(provider: "openai", check: .works, models: ["gpt-6"])))))
        await h.drain()
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        #expect(h.host.params(of: "keys.set").isEmpty)
        #expect(h.settings["default_model"] == "openai/gpt-6")
        // "Use a different key" brings the field back.
        h.model.go(to: .model)
        h.model.cloud.useDifferentKey()
        #expect(h.model.cloud.savedKeyText == nil)
        #expect(!h.model.cloud.canTest)
    }

    // MARK: A server I already run

    @Test("server: Ollama is detected, a model chosen, and it becomes the default")
    func serverOllama() async throws {
        let folder = try temporaryFolder("parsekit")
        let h = try OnboardingHarness(folder: folder)
        h.model.getStarted()
        h.model.choose(.server)
        let server = h.model.server
        #expect(server.preset == .ollama)
        #expect(server.address == "http://127.0.0.1:11434/v1")
        #expect(server.usesBuiltinOllama)
        #expect(!h.model.canContinue, "not detected")
        await server.detect()
        await h.drain()
        #expect(h.jobSpecs == [["kind": "list_models", "provider": "ollama"]])
        #expect(server.detection == .found)
        #expect(server.detectionText == "Ollama · 2 models")
        #expect(server.models.map(\.id) == ["qwen3.5:4b", "granite4.2:3b"])
        #expect(server.model == "qwen3.5:4b")
        #expect(server.baseURL == "http://127.0.0.1:11434/v1")
        #expect(h.model.canContinue)
        server.chooseModel("granite4.2:3b")
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        // The built-in provider: nothing but the default model is written.
        #expect(h.settings == ["default_model": "ollama/granite4.2:3b"])

        // To the end: Start opens the first session with that model.
        h.answerStart(model: "ollama/granite4.2:3b")
        await h.model.project.chooseFolder()
        await h.model.finish()
        let opened = try #require(h.model.session)
        #expect(opened.model == "ollama/granite4.2:3b")
        #expect(h.handoffs.last == .session(opened))
        #expect(h.model.banner == nil)
    }

    @Test("server: another server is added as a provider with its key")
    func serverLMStudio() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.on(RPC.SettingsSet.self) { _ in Empty() }
        h.host.on(RPC.KeysSet.self) { _ in Empty() }
        h.host.on(RPC.ProjectsList.self) { _ in ProjectList(projects: []) }
        h.model.getStarted()
        h.model.choose(.server)
        let server = h.model.server
        server.choose(.lmStudio)
        #expect(server.address == "http://127.0.0.1:1234/v1")
        server.setKey("tok-1")
        await server.detect()
        #expect(jobs.specs == [.listModels(provider: "http://127.0.0.1:1234/v1")])
        let list = ModelList(
            provider: "http://127.0.0.1:1234/v1", baseUrl: "http://127.0.0.1:1234/v1",
            models: [ListedModel(id: "qwen3-8b")])
        h.host.emit(
            .job(ScriptedJobs.job(1, jobs.specs[0], .done, result: .listModels(list))))
        await h.drain()
        #expect(server.detectionText == "LM Studio · 1 model")
        server.contextWindow = 65536
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        #expect(h.settings["providers.lmstudio.type"] == "openai-compatible")
        #expect(h.settings["providers.lmstudio.base_url"] == "http://127.0.0.1:1234/v1")
        #expect(h.settings["providers.lmstudio.models"] == nil, "never as a table")
        #expect(
            h.host.params(of: "settings.set").filter {
                $0["key"] == "providers.lmstudio.models.context_window"
            } == [
                [
                    "key": "providers.lmstudio.models.context_window", "value": 65536,
                    "model": "qwen3-8b",
                ]
            ])
        #expect(h.settings["default_model"] == "lmstudio/qwen3-8b")
        #expect(h.host.params(of: "keys.set") == [["provider": "lmstudio", "key": "tok-1"]])
        #expect(server.key.isBlank, "stored, then dropped")
    }

    @Test("server: an older host that refuses the window still finishes the path")
    func serverWindowRefused() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.host.on(RPC.SettingsSet.self) { set in
            if set.key.hasSuffix(".models.context_window") {
                throw RPCError(.badParams, "`model` is only for local.models.ctx")
            }
            return Empty()
        }
        h.host.on(RPC.ProjectsList.self) { _ in ProjectList(projects: []) }
        h.model.getStarted()
        h.model.choose(.server)
        let server = h.model.server
        server.setAddress("http://10.0.0.5:9000/v1")
        await server.detect()
        let list = ModelList(
            provider: "http://10.0.0.5:9000/v1", baseUrl: "http://10.0.0.5:9000/v1",
            models: [ListedModel(id: "qwen")])
        h.host.emit(.job(ScriptedJobs.job(1, jobs.specs[0], .done, result: .listModels(list))))
        await h.drain()
        server.contextWindow = 32768
        await h.model.continueToProject()
        #expect(h.model.step == .project)
        #expect(
            h.host.params(of: "settings.set").contains {
                $0["key"] == "providers.server.models.context_window" && $0["model"] == "qwen"
                    && $0["value"] == 32768
            })
        #expect(h.settings["default_model"] == "server/qwen")
    }

    @Test("server: nothing answers, or it lists no models and the name is typed")
    func serverProblems() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let jobs = ScriptedJobs(on: h.host)
        h.model.getStarted()
        h.model.choose(.server)
        let server = h.model.server
        server.setAddress("http://10.0.0.5:9000")
        #expect(server.preset == .custom)
        await server.detect()
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    1, jobs.specs[0], .failed, message: "no model list at http://10.0.0.5:9000")))
        await h.drain()
        #expect(server.detection == .failed)
        #expect(server.detectionText == "Nothing answers at this address")
        #expect(!h.model.canContinue)

        await server.detect()
        let empty = ModelList(
            provider: "http://10.0.0.5:9000", baseUrl: "http://10.0.0.5:9000/v1", models: [])
        h.host.emit(.job(ScriptedJobs.job(2, jobs.specs[1], .done, result: .listModels(empty))))
        await h.drain()
        #expect(server.detection == .empty)
        #expect(
            server.detectionText == "It answers, but lists no models: type the model's name")
        #expect(!h.model.canContinue, "no name yet")
        server.setTypedModel("my-model")
        #expect(h.model.canContinue)
        #expect(server.defaultModel == "server/my-model")
        // A new address forgets what was detected.
        server.setAddress("http://10.0.0.5:9001")
        #expect(server.detection == .idle)
        #expect(!h.model.canContinue)
    }
}

/// A value a host handler reads, changed by the test.
final class Box<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: Value

    init(_ value: Value) {
        stored = value
    }

    var value: Value {
        get { lock.withLock { stored } }
        set { lock.withLock { stored = newValue } }
    }
}
