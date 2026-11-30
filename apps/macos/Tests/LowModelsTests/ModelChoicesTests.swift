import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The models to choose (`models.list`): asked once at launch with no overview, kept
/// current by events, listed by group in the model picker and Settings, moving a session
/// to another model, and Run and Stop with the question first.
@MainActor
@Suite("The models to choose, the model picker, Run and Stop")
struct ModelChoicesTests {
    @Test("the picker's rows: recent models first, then the host's order; a filter ranks them")
    func pickerRows() {
        let rows = [
            ModelChoice(
                id: "local/granite-4.2-3b", name: "granite-4.2-3b", provider: "local",
                group: "Local models", source: .local, state: .ready(port: 1, ctx: 2, owned: true),
                fit: .fits, hint: "Local · 412 tok/s"),
            ModelChoice(
                id: "local/big", name: "big", provider: "local", group: "Local models",
                source: .local, state: .stopped, fit: .noFit),
            ModelChoice(
                id: "anthropic/claude-opus-5-5", name: "claude-opus-5-5", provider: "anthropic",
                group: "Anthropic", source: .apiKey, hint: "$5 / $25"),
            ModelChoice(
                id: "chatgpt/gpt-6.2", name: "GPT-6.2", provider: "chatgpt",
                group: "ChatGPT plan · ada@example.com", source: .chatgptPlan, hint: "Plan"),
            ModelChoice(
                id: "ollama/qwen3", name: "qwen3", provider: "ollama", group: "ollama",
                source: .server),
        ]
        let all = PickerRow.rows(
            rows, recents: ["chatgpt/gpt-6.2", "gone/model", "chatgpt/gpt-6.2"], filter: "")
        #expect(
            all.map(\.id) == [
                "chatgpt/gpt-6.2", "local/granite-4.2-3b", "local/big",
                "anthropic/claude-opus-5-5", "ollama/qwen3",
            ])
        #expect(all.map(\.isRecent) == [true, false, false, false, false])
        #expect(all.map(\.place) == [.server, .computer, .computer, .cloud, .server])
        #expect(all.map(\.chip) == [nil, "Ready", "Too big", nil, nil])
        #expect(all.map(\.hint) == ["Plan", "Local · 412 tok/s", nil, "$5 / $25", nil])
        let opus = PickerRow.rows(rows, recents: [], filter: " opus ")
        #expect(opus.map(\.id) == ["anthropic/claude-opus-5-5"])
        let local = PickerRow.rows(rows, recents: [], filter: "local")
        #expect(Set(local.map(\.id).prefix(2)) == ["local/granite-4.2-3b", "local/big"])
        #expect(PickerRow.rows(rows, recents: [], filter: "zzz").isEmpty)
    }

    @Test("a model seen loading is timed from then until it is ready")
    func loadingSince() async {
        let host = FakeHost()
        let start = Date(timeIntervalSince1970: 1_000)
        let choices = ModelChoices(client: host, env: .testing(now: start))
        host.reply(
            RPC.ModelsList.self,
            with: ModelChoiceList(models: [
                ModelChoice(
                    id: "local/granite-4.2-3b", name: "granite-4.2-3b", provider: "local",
                    group: "Local models", source: .local, state: .loading(stage: .read))
            ]))
        await choices.load()
        #expect(choices.loadingSince == ["granite-4.2-3b": start])
        choices.apply(
            .app(.server(model: "granite-4.2-3b", state: .ready(port: 1, ctx: 2, owned: true))))
        #expect(choices.loadingSince.isEmpty)
    }

    static let session: SessionID = "20261127-0915-k3f9aq"

    /// The rows of `tests/fixtures/bridge/models.jsonl`, with a ChatGPT plan's models.
    static func rows() throws -> [ModelChoice] {
        let fixture = try Fixture.named("models")
        var script = FixtureScript(fixture)
        let reply = try #require(script.next("models.list", params: [:])?.reply)
        let list = try #require(reply["result"]).decode(ModelChoiceList.self)
        let plan = "ChatGPT plan · ada@example.com"
        return list.models + [
            ModelChoice(
                id: "chatgpt/gpt-6.2-sol", name: "GPT-6.2 Sol", provider: "chatgpt", group: plan,
                source: .chatgptPlan),
            ModelChoice(
                id: "chatgpt/gpt-6.2-mini", name: "GPT-6.2 Mini", provider: "chatgpt",
                group: plan, source: .chatgptPlan),
        ]
    }

    /// The recorded conversation, with the models to choose served.
    func app(rows: [ModelChoice]? = nil) throws -> (FakeHost, AppModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("chat_basic"), on: host)
        host.reply(RPC.ModelsList.self, with: ModelChoiceList(models: try rows ?? Self.rows()))
        return (host, AppModel(client: host, env: .testing()))
    }

    @Test("launch asks for the list once and never for the overview; events ask again")
    func launch() async throws {
        let (host, app) = try app()
        await app.start()
        let methods = host.calls.map(\.method)
        #expect(methods.filter { $0 == "models.list" }.count == 1)
        #expect(!methods.contains("models.overview"))
        #expect(app.modelChoices.isLoaded)
        #expect(
            app.modelChoices.groups.map(\.title) == [
                "Local models", "OpenRouter", "work-proxy", "ChatGPT plan · ada@example.com",
            ])
        // Showing a session and its composer asks for nothing more.
        await app.select(Self.session)
        let composer = try #require(app.sessions.model(for: Self.session)?.composer)
        await composer.loadModels()
        #expect(host.calls.filter { $0.method == "models.list" }.count == 1)

        // A server's state shows at once; the list is asked for again.
        host.clearCalls()
        app.apply([.app(.server(model: "granite-4.2-3b", state: .loading(neededMib: 2949)))])
        #expect(app.modelChoices.state(ofLocal: "granite-4.2-3b") == .loading(neededMib: 2949))
        await app.modelChoices.settle()
        // The list as the host has it now, and again after `models_changed` and a job's end.
        app.apply([.app(.modelsChanged)])
        await app.modelChoices.settle()
        let job = Job(
            id: 9, spec: .listModels(provider: "chatgpt"), title: "List", state: .done,
            started: 1, updated: 2)
        app.apply([.job(job)])
        app.apply([.job(job)])
        await app.modelChoices.settle()
        #expect(host.calls.filter { $0.method == "models.list" }.count == 3)
        #expect(!host.calls.map(\.method).contains("models.overview"))
    }

    @Test("the picker lists every model under its group, the session's marked")
    func sections() throws {
        let rows = try Self.rows()
        let sections = ComposerModels.sections(
            rows: rows, current: "local/granite-4.2-3b", tokens: 18_000)
        #expect(
            sections.map(\.title) == [
                "Local models", "OpenRouter", "work-proxy", "ChatGPT plan · ada@example.com",
            ])
        let local = sections[0].items
        #expect(local.map(\.name) == ["granite-4.2-3b", "bonsai-2.5-27b"])
        #expect(local.map(\.state) == ["Stopped", "Could not load"])
        #expect(local.map(\.isCurrent) == [true, false])
        // Moving to another local model says what reading the conversation again costs, at
        // its speed when the list knows it; nothing for the current one or a cloud model.
        #expect(local[0].price == nil)
        #expect(local[1].price == "Re-reads 18K tokens")
        #expect(sections[1].items.map(\.price) == [nil])
        #expect(sections[3].items.map(\.name) == ["GPT-6.2 Sol", "GPT-6.2 Mini"])
        #expect(sections[3].items.allSatisfy { $0.state == nil && $0.price == nil })
        #expect(
            ComposerModels.price(tokens: 18_000, readTps: 120)
                == "Re-reads 18K tokens · about 2.5 min")
        #expect(ComposerModels.price(tokens: 0, readTps: 120) == nil)

        // A model the list does not have comes first, in its provider's group or its own.
        let plan = ComposerModels.sections(rows: rows, current: "chatgpt/gpt-6.0", tokens: 0)
        #expect(
            plan[3].items.first
                == ComposerModelItem(
                    model: "chatgpt/gpt-6.0", name: "gpt-6.0", isCurrent: true))
        let other = ComposerModels.sections(
            rows: rows, current: "anthropic/claude-opus-5-5", tokens: 0)
        #expect(other.first?.title == "anthropic")
        #expect(other.first?.items.map(\.isCurrent) == [true])
        #expect(
            ComposerModels.sections(rows: [], current: "local/m", tokens: 0).map(\.title)
                == ["Local models"])
    }

    @Test("choosing a model moves the session in place; Manage models opens the manager")
    func choose() async throws {
        let (host, app) = try app()
        await app.start()
        await app.select(Self.session)
        let model = try #require(app.sessions.model(for: Self.session))
        let composer = model.composer
        #expect(composer.place == .computer)
        #expect(composer.modelSections.first?.items.first?.isCurrent == true)
        host.on(RPC.SessionOp.self) { _ in Empty() }
        composer.chooseModel("openrouter/qwen/qwen3.6-35b-a3b")
        await waitFor { !host.params(of: "session.op").isEmpty }
        let op = try #require(host.params(of: "session.op").last)
        #expect(op["id"] == .string(Self.session.rawValue))
        #expect(op["op"]?["type"] == "set_model")
        #expect(
            op["op"]?["data"]?["model"]
                == ["provider": "openrouter", "model": "qwen/qwen3.6-35b-a3b"])
        // A plan's model would say "Using ChatGPT plan"; this one does not.
        #expect(!composer.usesChatGPTPlan)

        composer.manageModels()
        #expect(app.route == .models)
    }

    @Test("a new default says so, and offers to move the session on screen to it")
    func newDefault() async throws {
        let (host, app) = try app()
        await app.start()
        await app.select(Self.session)
        host.on(RPC.SessionOp.self) { _ in Empty() }
        app.defaultModelChanged(to: "local/granite-4.2-3b")
        #expect(app.toasts.last?.title == "granite-4.2-3b is the default for new sessions.")
        #expect(app.toasts.last?.action == nil)
        app.defaultModelChanged(to: "local/bonsai-2.5-27b")
        let toast = try #require(app.toasts.last)
        #expect(toast.action == .useModel(Self.session, "local/bonsai-2.5-27b"))
        #expect(toast.action?.label == "Use in this session")
        await app.perform(try #require(toast.action), from: toast.id)
        let op = try #require(host.params(of: "session.op").last)
        #expect(op["op"]?["type"] == "set_model")
        #expect(op["op"]?["data"]?["model"] == ["provider": "local", "model": "bonsai-2.5-27b"])
    }

    @Test("Stop asks first while a session uses the model; Run and Stop call the host")
    func runAndStop() async throws {
        let (host, app) = try app()
        host.on(RPC.ModelsRun.self) { _ in Empty() }
        host.on(RPC.ModelsStop.self) { _ in Empty() }
        await app.start()
        await app.select(Self.session)
        // The recorded session runs on granite-4.2-3b.
        await app.requestStopModel("granite-4.2-3b")
        #expect(app.confirmation == .stopModel("granite-4.2-3b", sessions: 1))
        #expect(app.confirmation?.title == "1 session uses this model.")
        #expect(app.confirmation?.actionLabel == "Stop")
        #expect(host.params(of: "models.stop").isEmpty)
        await app.confirm()
        #expect(host.params(of: "models.stop") == [["model": "granite-4.2-3b"]])
        #expect(
            Confirmation.stopModel("m", sessions: 2).message
                == "One that is answering stops; the others load it again on their next message.")

        // No session uses it: it stops at once.
        await app.requestStopModel("bonsai-2.5-27b")
        #expect(app.confirmation == nil)
        #expect(host.params(of: "models.stop").last == ["model": "bonsai-2.5-27b"])

        await app.runModel("bonsai-2.5-27b")
        #expect(host.params(of: "models.run") == [["model": "bonsai-2.5-27b"]])
        #expect(!host.calls.map(\.method).contains("models.overview"))
    }

    @Test("the inspector's Stop model, and Stopped for a local model with no server")
    func inspector() throws {
        let stopped = ModelFacts(
            status: Status(model: "local/granite-4.2-3b"), session: "s", cwd: "")
        #expect(stopped.state == "Stopped")
        let loading = ModelFacts(
            status: Status(
                model: "local/granite-4.2-3b", loading: LoadingInfo(model: "granite-4.2-3b")),
            session: "s", cwd: "")
        #expect(loading.state == "Loading")
        let ready = ModelFacts(
            status: Status(
                model: "local/granite-4.2-3b",
                server: ServerStatus(model: "granite-4.2-3b", port: 1, ctx: 2, ready: true)),
            session: "s", cwd: "")
        #expect(ready.state == "Ready")

        let inspector = InspectorModel(session: "s", client: FakeHost(), env: .testing())
        var stops: [String] = []
        inspector.onStopModel = { stops.append($0) }
        inspector.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 0, cells: [],
                status: Status(model: "local/granite-4.2-3b")))
        #expect(!inspector.canStopModel)
        inspector.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 0, cells: [],
                status: Status(
                    model: "local/granite-4.2-3b",
                    server: ServerStatus(model: "granite-4.2-3b", port: 1, ctx: 2, ready: true))))
        #expect(inspector.canStopModel)
        inspector.stopModel()
        #expect(stops == ["granite-4.2-3b"])
        inspector.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 0, cells: [],
                status: Status(model: "anthropic/claude-opus-5-5")))
        #expect(!inspector.canStopModel)
    }

    @Test("the status line says what a loading model needs of the memory")
    func loadingWords() {
        let status = Status(
            busy: true, phase: .reading, model: "local/granite-4.2-3b",
            loading: LoadingInfo(model: "granite-4.2-3b", neededMb: 2949, budgetMb: 4437))
        let activity = ChatActivity.of(status, pending: [])
        #expect(activity == .loading(model: "granite-4.2-3b", needsMib: 2949, budgetMib: 4437))
        let line = ChatStatusLine.of(activity, elapsed: 3)
        #expect(line.text == "Loading granite-4.2-3b")
        #expect(line.detail == " · needs 2.9 of 4.3 GB")
        let early = ChatActivity.of(
            Status(model: "local/granite-4.2-3b", loading: LoadingInfo(model: "granite-4.2-3b")),
            pending: [])
        #expect(ChatStatusLine.of(early, elapsed: 0).spoken == "Loading granite-4.2-3b")
    }

    @Test("Settings › Default model lists the same groups, the default marked")
    func defaultModel() async throws {
        let host = FakeHost()
        host.reply(RPC.ModelsList.self, with: ModelChoiceList(models: try Self.rows()))
        host.reply(
            RPC.SettingsGet.self,
            with: Settings(file: "", exists: true, config: ["default_model": "chatgpt/gpt-6.2-sol"])
        )
        let env = AppEnvironment.testing()
        let list = ModelChoices(client: host, env: env)
        await list.load()
        let settings = SettingsModel(client: host, env: env)
        #expect(settings.modelList === list)
        await settings.load()
        let sections = settings.defaultModelSections
        #expect(
            sections.map(\.title) == [
                "Local models", "OpenRouter", "work-proxy", "ChatGPT plan · ada@example.com",
            ])
        #expect(sections[3].items.map(\.isCurrent) == [true, false])
        #expect(sections.flatMap(\.items).allSatisfy { $0.price == nil })
    }

    private func waitFor(_ condition: () -> Bool) async {
        for _ in 0..<200 where !condition() {
            try? await Task.sleep(for: .milliseconds(5))
        }
    }
}
