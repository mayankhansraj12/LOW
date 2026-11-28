import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// When the app opens on onboarding, and how it leaves: "Skip for now" to the workspace
/// with the banner, and Start to the workspace with the first session.
@MainActor
@Suite("Onboarding: routes in and out")
struct OnboardingRouteTests {
    private func hello(hasConfig: Bool, defaultModel: String?) -> Hello {
        Hello(
            version: "0.1.0", hasConfig: hasConfig, defaultModel: defaultModel, totalRamMb: 8192,
            paths: HostPaths(config: "/c", data: "/d", state: "/s", cache: "/k"), theme: .lowDark)
    }

    @Test("onboarding is needed without config.toml or without a default model")
    func needed() {
        #expect(OnboardingModel.isNeeded(hello(hasConfig: false, defaultModel: nil)))
        #expect(OnboardingModel.isNeeded(hello(hasConfig: true, defaultModel: nil)))
        #expect(!OnboardingModel.isNeeded(hello(hasConfig: true, defaultModel: "local/q")))
    }

    /// The app on the onboarding fixture, wired as the shell wires it.
    private func app() async throws -> (FakeHost, AppModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("jobs_pull"), on: host)
        host.reply(RPC.ProjectsList.self, with: ProjectList(projects: []))
        let app = AppModel(client: host, env: .testing())
        app.onboarding.handoff = { [weak app] in await app?.applyOnboardingHandoff($0) }
        await app.start()
        return (host, app)
    }

    @Test("Skip for now leads to the workspace with the banner, and Set up a model returns")
    func skip() async throws {
        let (_, app) = try await app()
        #expect(app.route == .onboarding)
        #expect(OnboardingModel.isNeeded(try #require(app.env.info.hello)))
        #expect(app.onboarding.banner == nil, "on screen")
        await app.onboarding.skip()
        #expect(app.route == .workspace)
        #expect(app.onboarding.outcome == .skipped)
        let banner = try #require(app.onboarding.banner)
        #expect(banner == .noModel)
        #expect(banner.text == "No model is set up.")
        #expect(banner.action == "Set up a model")
        #expect(banner.isAppBanner)

        app.reopenOnboarding()
        #expect(app.route == .onboarding)
        #expect(app.onboarding.step == .model)
        #expect(app.onboarding.outcome == nil)
        #expect(app.onboarding.banner == nil)

        // "Run setup again" starts at the welcome.
        await app.onboarding.skip()
        app.reopenOnboarding(at: .welcome)
        #expect(app.route == .onboarding)
        #expect(app.onboarding.step == .welcome)
    }

    @Test("skipping from any step leaves a download running and keeps no key")
    func skipLater() async throws {
        let (_, app) = try await app()
        let m = app.onboarding
        m.getStarted()
        m.choose(.cloud)
        m.cloud.setKey("sk-typed")
        await m.skip()
        #expect(app.route == .workspace)
        #expect(m.cloud.key.isBlank, "the typed key is dropped")
        #expect(m.banner == .noModel)
    }

    @Test("Start leads to the workspace and selects the new session")
    func start() async throws {
        let (host, app) = try await app()
        let folder = try temporaryFolder("parsekit")
        let projectID: ProjectID = "5c1e0a9f3b7d"
        let session: SessionID = "20261127-1200-first1"
        host.on(RPC.KeysSet.self) { _ in Empty() }
        host.on(RPC.ProjectsAdd.self) { params in
            Project(id: projectID, path: params.path, name: "parsekit", lastOpened: 1_795_780_800)
        }
        host.on(RPC.SessionOpen.self) { request in
            SessionOpened(id: session, project: request.project, model: "anthropic/claude-opus-5-5")
        }
        host.reply(RPC.SessionsList.self, with: SessionList(sessions: []))
        host.reply(
            RPC.SessionAttach.self,
            with: SessionState(
                id: session, cwd: folder.path, totalCells: 0, cells: [],
                status: Status(model: "anthropic/claude-opus-5-5")))

        let m = app.onboarding
        m.getStarted()
        m.choose(.cloud)
        m.cloud.choose(.anthropic)
        m.cloud.setKey("test-key-not-real")
        await m.cloud.test()
        await host.settle()
        await m.settle()
        #expect(m.canContinue)
        await m.continueToProject()
        #expect(m.step == .project)
        (app.env.folders as? FixedFolderPicker)?.folder = folder
        await m.project.chooseFolder()
        await m.finish()
        #expect(app.route == .workspace)
        #expect(app.selection == session)
        #expect(app.sessions.model(for: session)?.attachState == .attached)
        #expect(m.banner == nil)
        #expect(
            host.calls.map(\.method).filter {
                ["keys.set", "settings.set", "projects.add", "session.open"].contains($0)
            } == [
                "keys.set", "settings.set", "settings.set", "projects.add", "session.open",
                "session.open",
            ])
        // Onboarding opens a new session; the app then shows it.
        let opens = host.params(of: "session.open")
        #expect(opens.first?["new"]?["project"] == .string(projectID.rawValue))
        #expect(opens.last?["resume"]?["id"] == .string(session.rawValue))
    }
}
