import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// The problems of ui-spec 6.11 as the Mac app shows them: the session banners and error
/// blocks from `Status.problem` (the `problems` fixture), the config banner from `hello`
/// and `config_problem`, and what their buttons do.
@MainActor
@Suite("Session and config problems")
struct ProblemsTests {
    let api: ProjectID = "api"

    /// Every `Status.problem` the `problems` fixture sends, in order (`nil`: cleared).
    private func fixtureProblems() throws -> [SessionProblem?] {
        try Fixture.named("problems").lines
            .filter { $0.method == "session.update" }
            .compactMap { line -> SessionUpdate? in
                try line.message["params"]?.decode(SessionUpdate.self)
            }
            .compactMap(\.status)
            .map(\.problem)
    }

    @Test("each problem of the fixture has the words and buttons of 6.11")
    func words() throws {
        let problems = try fixtureProblems()
        #expect(problems.count >= 9)
        let banners = problems.map { $0?.banner }
        let blocks = problems.map { $0?.block }

        // A model that could not be loaded: a banner, and a block with the log.
        #expect(banners[0]?.text == "bonsai-2.5-27b could not be loaded.")
        #expect(banners[0]?.level == .error)
        #expect(banners[0]?.buttons.map(\.label) == ["Try again", "Open the model manager"])
        #expect(banners[0]?.buttons.first?.action == .runModel("bonsai-2.5-27b"))
        #expect(
            blocks[0]?.buttons.map(\.label)
                == ["Try again", "Open the model manager", "Use another model"])
        #expect(blocks[0]?.log.count == 2)

        // Not enough memory: a block only, with the fit bar and a row per remedy.
        #expect(banners[1] == nil)
        let memory = try #require(blocks[1])
        #expect(
            memory.text
                == "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available.")
        #expect(memory.memory == ProblemBlock.Memory(neededMib: 11469, availableMib: 10854))
        #expect(
            memory.rows.map(\.text) == [
                "Use a 32K context (needs 8.9 GB)", "Use a q8_0 KV cache (needs 9.6 GB)",
                "Pick a smaller file", "Close other applications, then try again",
            ])
        #expect(
            memory.rows.map { $0.button?.label } == [
                "Use 32K", "Use q8_0", "Open the catalog", "Try again",
            ])
        #expect(
            memory.rows.compactMap { $0.button?.action }.prefix(2) == [
                .changeLocalModel("bonsai-2.5-27b", .ctx, .number(32768)),
                .changeLocalModel("bonsai-2.5-27b", .kv, .string("q8_0")),
            ])

        // The model stopped: a block.
        #expect(banners[2] == nil)
        #expect(
            blocks[2]?.text
                == "The model stopped (exit code 137). The system may have run out of memory. "
                + "It will re-read 18K tokens, about 2.5 min, when it starts again.")
        #expect(blocks[2]?.buttons.map(\.label) == ["Restart the model", "Open the model manager"])

        // The banners only.
        let rest = banners[3...7].map { banner in banner.map { [$0.text] + $0.buttons.map(\.label) }
        }
        #expect(
            rest == [
                ["No connection to api.anthropic.com.", "Try again", "Use a local model"],
                ["Anthropic rejected the key (401).", "Open Providers"],
                ["llama.cpp was not found. Local models need it.", "How to install", "Locate…"],
                ["The context is full. Compact it to continue.", "Compact…"],
                [
                    "The folder ~/code/api-server was not found.", "Locate…",
                    "Remove the project",
                ],
            ])
        #expect(banners[7]?.buttons.first?.action == .locateProject)
        #expect(banners[3]?.level == .warning)
        #expect(banners[4]?.level == .error)
        #expect(blocks[3...7].allSatisfy { $0 == nil })
        #expect(problems[7]?.disablesComposer == true)
        // A status without a problem clears it.
        #expect(problems[8] == nil)
        // A kind from a newer host shows nothing.
        #expect(SessionProblem.unknown(kind: "gpu_lost").banner == nil)
        #expect(SessionProblem.unknown(kind: "gpu_lost").block == nil)
    }

    @Test("the words without the optional facts")
    func shorterWords() {
        #expect(
            ProblemWords.modelStopped(exitCode: nil, rereadTokens: 0, rereadSecs: nil)
                == "The model stopped.")
        #expect(
            ProblemWords.modelStopped(exitCode: 1, rereadTokens: 6120, rereadSecs: nil)
                == "The model stopped (exit code 1). It will re-read 6.1K tokens, when it starts again."
        )
        #expect(ProblemWords.keyRejected("openai", status: nil) == "OpenAI rejected the key.")
        #expect(ProblemWords.localID("local/bonsai") == "bonsai")
        #expect(ProblemWords.localID("bonsai") == "bonsai")
        #expect(
            ProblemWords.elsewhere(ErrorData(pid: 4242, app: "terminal"))
                == "It is in use by low in a terminal (process 4242).")
        #expect(
            ProblemWords.elsewhere(ErrorData(pid: 7, app: "app"))
                == "It is in use by the LOW app (process 7).")
        #expect(
            ProblemWords.elsewhere(ErrorData(pid: 7, app: "headless"))
                == "It is in use by low in a terminal (process 7).")
        #expect(
            ProblemWords.elsewhere(ErrorData(pid: 7))
                == "It is in use by another LOW process (process 7).")
        #expect(ProblemWords.elsewhere(ErrorData(app: "terminal")) == nil)
        #expect(
            ProblemWords.config(
                ConfigProblem(
                    file: "~/.config/low/config.toml", line: 14, message: "expected a string"))
                == "config.toml has an error on line 14: expected a string.")
        #expect(
            ProblemWords.config(
                ConfigProblem(
                    file: "~/.config/low/config.toml", message: "expected `=` after a key"))
                == "config.toml has an error: expected `=` after a key.")
    }

    // MARK: In the app

    private func app(_ host: ScriptedHost) async -> AppModel {
        let app = AppModel(
            client: host.fake,
            env: .testing(now: Date(timeIntervalSince1970: TimeInterval(shellNow))))
        await app.start()
        return app
    }

    private func oneSession(hello: Hello = .shellTest()) -> ScriptedHost {
        ScriptedHost(
            projects: [project(api, "api-server")], sessions: [api: [session("s1", "One")]],
            hello: hello)
    }

    /// The session `s1`, open, with `problem` in its status.
    private func status(_ app: AppModel, _ problem: SessionProblem?, seq: Int = 1) {
        app.apply([
            .session(
                SessionUpdate(
                    id: "s1", seq: seq,
                    status: Status(model: "local/bonsai-2.5-27b", problem: problem)))
        ])
    }

    @Test("a session's banner and block follow its status; the folder's disables the composer")
    func sessionBanner() async throws {
        let app = await app(oneSession())
        await app.select("s1")
        let model = try #require(app.sessions.model(for: "s1"))
        #expect(app.sessionBanner(for: "s1") == nil)

        status(app, .loadFailed(model: "bonsai-2.5-27b", logTail: ["out of memory"]))
        guard case .problem(let banner)? = app.sessionBanner(for: "s1") else {
            Issue.record("no banner")
            return
        }
        #expect(banner.text == "bonsai-2.5-27b could not be loaded.")
        #expect(model.problemBlock?.log == ["out of memory"])
        #expect(app.problemBlock(for: "s1") == model.problemBlock)

        status(app, .folderMissing(path: "/home/demo/code/api-server"), seq: 2)
        #expect(model.problemBlock == nil)
        #expect(
            model.composer.situation.disabled
                == "The folder /home/demo/code/api-server was not found.")

        status(app, nil, seq: 3)
        #expect(app.sessionBanner(for: "s1") == nil)
        #expect(model.composer.situation.disabled == nil)
    }

    @Test("a project the host says is missing shows the folder banner")
    func missingProject() async throws {
        var missing = project(api, "api-server")
        missing.missing = true
        let host = ScriptedHost(projects: [missing], sessions: [api: [session("s1", "One")]])
        let app = await app(host)
        #expect(app.sidebar.missing == [api])
        #expect(app.sessionBanner(for: "s1") == .folderMissing(path: "/home/demo/code/api-server"))
    }

    @Test("the buttons: run, the manager, the picker, continue, compact, install, remove")
    func buttons() async throws {
        let host = oneSession()
        host.fake.on(RPC.ModelsRun.self) { _ in Empty() }
        host.fake.on(RPC.SessionSend.self) { _ in SendResult(action: .sent) }
        let app = await app(host)
        await app.select("s1")
        let model = try #require(app.sessions.model(for: "s1"))

        await app.perform(.runModel("bonsai-2.5-27b"), for: "s1")
        #expect(host.fake.params(of: "models.run").first?["model"] == "bonsai-2.5-27b")

        await app.perform(.openCatalog, for: "s1")
        #expect(app.route == .models && app.models.tab == .catalog)
        app.back()
        await app.perform(.openModels, for: "s1")
        #expect(app.route == .models && app.models.tab == .installed)
        app.back()

        await app.perform(.continueTurn, for: "s1")
        #expect(host.fake.params(of: "session.send").first?["text"] == "continue")

        await app.perform(.compact, for: "s1")
        #expect(model.inspector.tab == .context)

        await app.perform(.howToInstall, for: "s1")
        #expect((app.env.clipboard as? MemoryClipboard)?.contents == "brew install llama.cpp")

        await app.perform(.removeProject, for: "s1")
        #expect(app.confirmation == .removeProject(api, name: "api-server"))
    }

    @Test("Locate… moves the project to the folder chosen; Use 32K changes the model, then runs it")
    func repairs() async throws {
        var missing = project(api, "api-server")
        missing.missing = true
        let host = ScriptedHost(projects: [missing], sessions: [api: [session("s1", "One")]])
        var moved = missing
        moved.path = "/tmp"
        moved.missing = false
        host.fake.on(RPC.ProjectsUpdate.self) { [moved] _ in moved }
        host.fake.on(RPC.SettingsSet.self) { _ in Empty() }
        host.fake.on(RPC.ModelsRun.self) { _ in Empty() }
        let app = await app(host)
        await app.select("s1")
        #expect(app.sessionBanner(for: "s1") == .folderMissing(path: "/home/demo/code/api-server"))

        // Cancelled: nothing changes.
        await app.perform(.locateProject, for: "s1")
        #expect(host.fake.params(of: "projects.update").isEmpty)
        (app.env.folders as? FixedFolderPicker)?.folder = URL(fileURLWithPath: "/tmp")
        await app.perform(.locateProject, for: "s1")
        let update = try #require(host.fake.params(of: "projects.update").first)
        #expect(update["id"] == .string(api.rawValue))
        #expect(update["path"] == "/tmp")

        await app.perform(.changeLocalModel("bonsai", .ctx, .number(32768)), for: "s1")
        let set = try #require(host.fake.params(of: "settings.set").first)
        #expect(set["key"] == "local.models.ctx")
        #expect(set["model"] == "bonsai")
        #expect(set["value"] == .number(32768))
        #expect(host.fake.params(of: "models.run").first?["model"] == "bonsai")

        // A setting the host could not write: a toast, and the model is not started.
        host.fake.fail("settings.set", .badParams, "no such model")
        await app.perform(.changeLocalModel("gone", .kv, .string("q8_0")), for: "s1")
        #expect(host.fake.params(of: "models.run").count == 1)
        #expect(app.toasts.last?.title.hasPrefix("Could not change gone") == true)
    }

    @Test("a session open elsewhere names the program and its process")
    func elsewhere() async throws {
        let host = oneSession()
        host.fake.fail(
            "session.attach", .locked, "open in another process",
            data: ErrorData(pid: 4242, app: "terminal"))
        host.fake.fail(
            "session.open", .locked, "open in another process",
            data: ErrorData(pid: 4242, app: "terminal"))
        let app = await app(host)
        await app.select("s1")
        #expect(
            app.chatArea
                == .problem("s1", .elsewhere("It is in use by low in a terminal (process 4242)."))
        )
    }

    @Test("config.toml that does not read: the error app banner, Open config.toml and Reload")
    func configBanner() async throws {
        var hello = Hello.shellTest()
        hello.configProblem = ConfigProblem(
            file: "~/.config/low/config.toml", line: 14, message: "expected a string")
        let host = oneSession(hello: hello)
        let app = await app(host)
        #expect(app.appBanner == .configProblem(try #require(hello.configProblem)))

        await app.perform(.openConfig, for: nil)
        let opened = (app.env.urls as? RecordingURLOpener)?.opened.last
        #expect(opened?.path == ("~/.config/low/config.toml" as NSString).expandingTildeInPath)

        // Reload (`config.reload`) while the file still does not parse says its new problem.
        let still = ConfigProblem(file: "~/.config/low/config.toml", line: 3, message: "bad")
        host.fake.reply(RPC.ConfigReload.self, with: ConfigReloaded(configProblem: still))
        await app.perform(.reloadConfig, for: nil)
        #expect(app.appBanner == .configProblem(still))
        host.fake.reply(RPC.ConfigReload.self, with: ConfigReloaded())
        await app.perform(.reloadConfig, for: nil)
        #expect(app.appBanner == nil)
        #expect(host.fake.params(of: "config.reload").count == 2)

        // The host's event says so too, both ways.
        let again = ConfigProblem(file: "~/.config/low/config.toml", message: "expected `=`")
        app.apply([.app(.configProblem(again))])
        #expect(app.appBanner == .configProblem(again))
        app.apply([.app(.configProblem(nil))])
        #expect(app.appBanner == nil)
    }

    @Test("the problems fixture: hello's problem, then the events; the missing project")
    func fixture() async throws {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("problems"), on: host)
        let app = AppModel(client: host, env: .testing())
        await app.start()
        await host.settle()
        #expect(
            app.configProblem
                == ConfigProblem(
                    file: "~/.config/low/config.toml", message: "expected `=` after a key"))
        #expect(app.sidebar.missing == ["7d40b2e91c35"])
    }

    @Test("low-memory mode is told once, by a neutral toast")
    func lowMemoryToast() async throws {
        var hello = Hello.shellTest()
        hello.lowMemory = true
        let defaults = MemoryDefaults()
        for run in 0..<2 {
            var env = AppEnvironment.testing()
            env.defaults = defaults
            let app = AppModel(client: oneSession(hello: hello).fake, env: env)
            await app.start()
            let told = app.toasts.filter { $0.title == AppModel.lowMemoryNote }
            #expect(told.count == (run == 0 ? 1 : 0))
            #expect(told.first.map { $0.kind == .info } ?? true)
        }
    }
}
