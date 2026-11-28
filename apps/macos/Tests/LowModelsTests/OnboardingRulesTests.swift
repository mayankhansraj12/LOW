import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// When "Continue" and "Start" are enabled (ui-spec 6.3), how the steps move, and what the
/// project step adds.
@MainActor
@Suite("Onboarding: steps, Continue and Start")
struct OnboardingRulesTests {
    @Test("the steps: Get started, Back, Esc, and done steps of the stepper")
    func steps() async throws {
        let h = try OnboardingHarness()
        let m = h.model
        #expect(m.step == .welcome)
        #expect(m.primaryTitle == "Get started")
        #expect(m.isPrimaryEnabled)
        #expect(
            OnboardingModel.Step.allCases.map { m.state(of: $0) } == [.current, .later, .later])
        m.back()
        #expect(m.step == .welcome, "nothing before the welcome")
        await m.primary()
        #expect(m.step == .model)
        #expect(m.primaryTitle == "Continue")
        #expect(OnboardingModel.Step.allCases.map { m.state(of: $0) } == [.done, .current, .later])
        m.go(to: .project)
        #expect(m.step == .model, "a later step cannot be clicked")
        m.go(to: .welcome)
        #expect(m.step == .welcome, "a done step can")
        m.getStarted()
        m.back()
        #expect(m.step == .welcome)
        #expect(OnboardingModel.Step.allCases.map(\.title) == ["Welcome", "Model", "Project"])
    }

    @Test("Continue, this computer: enabled once a model that fits is chosen")
    func continueLocal() async throws {
        let h = try OnboardingHarness()
        h.model.getStarted()
        #expect(!h.model.canContinue, "still looking at this computer")
        await h.drain()
        #expect(h.model.canContinue, "the suggested model is chosen")
        h.model.local.select(OnboardingModel.LocalPath.otherID)
        #expect(!h.model.canContinue, "Other needs a repository")
        h.model.local.setOther("owner/repo")
        #expect(h.model.canContinue)
        h.model.local.setOther("   ")
        #expect(!h.model.canContinue)
        h.model.local.select("qwen3.5-4b")
        #expect(h.model.canContinue, "a tight fit can be chosen")
    }

    @Test("Continue, this computer: a fit not known yet can still be chosen")
    func continueUnknownFit() async throws {
        let h = try OnboardingHarness(fixture: nil)
        h.host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(
                machine: Machine(
                    os: "macos", osVersion: "", arch: "aarch64", cpu: "Apple M2", cpuThreads: 8,
                    ramTotalMb: 8192, ramAvailableMb: 4000, appleSilicon: true, budgetMb: 4437),
                catalog: [
                    CatalogEntry(
                        id: "gemma-4-e4b", name: "Gemma 4 E4B", about: "4B-class",
                        license: "Apache-2.0", repo: "ggml-org/gemma-4-E4B-it-GGUF",
                        smallestGb: 2.6, fit: .unknown)
                ]))
        h.model.getStarted()
        await h.drain()
        let row = try #require(h.model.local.rows.first)
        #expect(row.isSelectable)
        #expect(h.model.local.selection == "gemma-4-e4b", "suggested by the quick guess")
        #expect(h.model.canContinue)
    }

    @Test("Continue, this computer: one download at a time")
    func continueOneDownload() async throws {
        let h = try OnboardingHarness()
        let jobs = ScriptedJobs(on: h.host)
        h.model.getStarted()
        await h.drain()
        await h.model.local.download("granite-4.2-3b")
        #expect(jobs.specs == [.pull(spec: "granite-4.2-3b")])
        #expect(h.model.local.selection == "granite-4.2-3b")
        #expect(h.model.canContinue, "Continue goes on with the download")
        h.model.local.select("bonsai-2-9b")
        #expect(!h.model.canContinue, "another model would wait behind it")
        let row = try #require(h.model.local.rows.first { $0.id == "bonsai-2-9b" })
        #expect(!h.model.local.canDownload(row))
        await h.model.local.download("bonsai-2-9b")
        #expect(jobs.specs.count == 1)
    }

    @Test("Continue, cloud key: enabled only once a key has passed its test")
    func continueCloud() async throws {
        let h = try OnboardingHarness(fixture: nil)
        _ = ScriptedJobs(on: h.host)
        h.model.getStarted()
        h.model.choose(.cloud)
        let cloud = h.model.cloud
        cloud.choose(.anthropic)
        let spec = JobSpec.validateKey(provider: "anthropic")
        func finish(_ id: Int, _ check: KeyCheck, models: [String] = ["claude-opus-5-5"]) async {
            h.host.emit(
                .job(
                    ScriptedJobs.job(
                        id, spec, .done, message: "words",
                        result: .validateKey(
                            KeyCheckResult(provider: "anthropic", check: check, models: models)))))
            await h.drain()
        }
        cloud.setKey("k")
        #expect(!h.model.canContinue, "typed, not tested")
        await cloud.test()
        #expect(!h.model.canContinue, "testing")
        await finish(1, .unknown)
        #expect(cloud.check == .failed("words"))
        #expect(!h.model.canContinue, "could not be checked: not passed")
        await cloud.test()
        await finish(2, .works)
        #expect(h.model.canContinue)
        cloud.setKey("k2")
        #expect(!h.model.canContinue, "a new key needs a new test")
        await cloud.test()
        await finish(3, .works)
        #expect(h.model.canContinue)
        cloud.choose(.openai)
        #expect(!h.model.canContinue, "another provider starts over")
        #expect(cloud.key.isBlank)
    }

    @Test("Continue, server: enabled once it was detected and a model chosen")
    func continueServer() async throws {
        let h = try OnboardingHarness()
        h.model.getStarted()
        h.model.choose(.server)
        #expect(!h.model.canContinue)
        await h.model.server.detect()
        await h.drain()
        #expect(h.model.canContinue)
        h.model.server.choose(.llamaServer)
        #expect(!h.model.canContinue, "another server")
    }

    @Test("Continue is off while it saves, and a failure keeps the step")
    func continueSaving() async throws {
        let h = try OnboardingHarness(fixture: nil)
        let gate = Gate()
        h.host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(
                machine: Machine(
                    os: "macos", osVersion: "", arch: "aarch64", cpu: "Apple M2", cpuThreads: 8,
                    ramTotalMb: 8192, ramAvailableMb: 4000, appleSilicon: true, budgetMb: 4437),
                installed: [
                    InstalledModel(
                        id: "q", model: "local/q", path: "/m/q.gguf", bytes: 1_000_000_000,
                        fit: .fits)
                ]))
        h.host.on(RPC.SettingsSet.self) { _ in
            await gate.wait()
            throw RPCError(.io, "config.toml could not be written")
        }
        h.model.getStarted()
        await h.drain()
        #expect(h.model.canContinue)
        let saving = Task { await h.model.continueToProject() }
        while !h.model.isSaving { await Task.yield() }
        #expect(!h.model.canContinue)
        #expect(!h.model.isPrimaryEnabled)
        h.model.back()
        #expect(h.model.step == .model, "Back waits for the save")
        await gate.open()
        await saving.value
        #expect(h.model.step == .model)
        #expect(h.model.error == "config.toml could not be written")
        #expect(h.model.canContinue, "can try again")
    }

    @Test("Start: enabled once a folder is chosen or ticked")
    func start() async throws {
        let folder = try temporaryFolder("notes-site")
        let h = try OnboardingHarness(fixture: nil, folder: folder)
        let found = [
            Project.named("api-server", daysAgo: 2), Project.named("dotfiles", daysAgo: 21),
        ]
        h.host.reply(RPC.ProjectsList.self, with: ProjectList(projects: found))
        h.host.reply(RPC.SettingsSet.self, with: Empty())
        try await reachProject(h)
        let p = h.model.project
        #expect(p.found.map(\.name) == ["api-server", "dotfiles"])
        #expect(p.lastUsed(found[0]) == "last used 2 days ago")
        #expect(p.lastUsed(found[1]) == "last used 3 weeks ago")
        #expect(h.model.primaryTitle == "Start")
        #expect(!h.model.canStart, "nothing chosen or ticked")
        p.toggle(found[0].id)
        #expect(h.model.canStart)
        p.toggle(found[0].id)
        #expect(!h.model.canStart)
        await p.chooseFolder()
        #expect(p.folder == folder)
        #expect(h.model.canStart)
        #expect(p.mode == .ask)
        #expect(
            OnboardingModel.ProjectStep.modes.map(\.title) == [
                "Ask first", "Accept edits", "Plan only",
            ])
        #expect(OnboardingModel.ProjectStep.modes.first?.tag == "Recommended")
    }

    @Test("Start writes the mode, adds the projects, opens a session in the first one")
    func finish() async throws {
        let folder = try temporaryFolder("notes-site")
        let h = try OnboardingHarness(fixture: nil, folder: folder)
        let found = [
            Project.named("api-server", daysAgo: 2), Project.named("dotfiles", daysAgo: 21),
        ]
        h.host.reply(RPC.ProjectsList.self, with: ProjectList(projects: found))
        h.host.reply(RPC.SettingsSet.self, with: Empty())
        h.answerStart(model: "local/q")
        try await reachProject(h)
        let p = h.model.project
        p.toggle(found[1].id)
        // A drop that is not a folder is refused.
        #expect(!p.drop([URL(fileURLWithPath: "/no/such/folder")]))
        #expect(p.drop([folder]))
        p.choose(.acceptEdits)
        await h.model.finish()
        #expect(h.settings["permissions.default_mode"] == "accept-edits")
        #expect(
            h.host.params(of: "projects.add").map { $0["path"]?.stringValue }
                == [folder.path, "/work/dotfiles"])
        #expect(h.model.outcome == .finished)
        let opened = try #require(h.model.session)
        #expect(opened.project == "notes-site")
        guard case .workspace(let projects) = h.handoffs.first else {
            Issue.record("expected the workspace first, got \(h.handoffs)")
            return
        }
        #expect(projects.map(\.name) == ["notes-site", "dotfiles"])
        #expect(h.handoffs.last == .session(opened))
        #expect(h.model.banner == nil, "a model is set up")
        #expect(!h.model.canStart, "done")
    }

    @Test("a session that does not open is reported to the app")
    func finishOpenFails() async throws {
        let folder = try temporaryFolder("site")
        let h = try OnboardingHarness(fixture: nil, folder: folder)
        h.host.reply(RPC.ProjectsList.self, with: ProjectList(projects: []))
        h.host.reply(RPC.SettingsSet.self, with: Empty())
        h.answerStart(model: "local/q")
        h.host.fail(RPC.SessionOpen.name, .openFailed, "the local server failed to load")
        try await reachProject(h)
        await h.model.project.chooseFolder()
        await h.model.finish()
        #expect(h.handoffs.last == .problem("the local server failed to load"))
        #expect(h.model.outcome == .finished)
    }

    /// Step 3 by the quickest path: an installed model, Continue.
    private func reachProject(_ h: OnboardingHarness) async throws {
        h.host.reply(
            RPC.ModelsOverview.self,
            with: ModelsOverview(
                machine: Machine(
                    os: "macos", osVersion: "", arch: "aarch64", cpu: "Apple M2", cpuThreads: 8,
                    ramTotalMb: 8192, ramAvailableMb: 4000, appleSilicon: true, budgetMb: 4437),
                installed: [
                    InstalledModel(
                        id: "q", model: "local/q", path: "/m/q.gguf", bytes: 1_000_000_000,
                        fit: .fits)
                ]))
        h.model.getStarted()
        await h.drain()
        await h.model.continueToProject()
        try #require(h.model.step == .project)
    }
}

/// Holds a host handler until the test opens it.
actor Gate {
    private var isOpen = false
    private var waiting: [CheckedContinuation<Void, Never>] = []

    func wait() async {
        if isOpen { return }
        await withCheckedContinuation { waiting.append($0) }
    }

    func open() {
        isOpen = true
        for w in waiting { w.resume() }
        waiting = []
    }
}
