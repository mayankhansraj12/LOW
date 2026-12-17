import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// Every step of onboarding, and every state of step 2's paths, renders in each palette
/// (ui-spec 12.4, M6). With `LOW_ONBOARDING_OUT` set to a folder, the screens are also
/// written there as PNG, drawn by AppKit so that fields show, for review against the
/// mockup.
@MainActor
@Suite("Onboarding views render")
struct OnboardingViewTests {
    /// A screen of onboarding, and how to reach it.
    struct Screen: Sendable, CustomStringConvertible {
        let name: String
        var width: CGFloat = 1200
        var height: CGFloat = 800
        let reach: @MainActor @Sendable (Driver) async throws -> Void

        var description: String { name }
    }

    nonisolated static let screens: [Screen] = [
        Screen(name: "welcome") { _ in },
        Screen(name: "local-looking") { d in d.model.getStarted() },
        Screen(name: "local-ready") { d in await d.local() },
        Screen(name: "local-downloading") { d in
            await d.local()
            await d.download(.running, done: 2_100_000_000, at: 152)
        },
        Screen(name: "local-paused") { d in
            await d.local()
            await d.download(.running, done: 1_000_000_000, at: 60)
            await d.model.local.perform(.pause)
            await d.download(.cancelled, done: 1_200_000_000, at: 70)
        },
        Screen(name: "local-failed") { d in
            await d.local()
            await d.download(.failed, done: 900_000_000, message: "Connection lost")
        },
        Screen(name: "local-verifying") { d in
            await d.local()
            await d.download(.running, done: 3_400_000_000, at: 200)
        },
        Screen(name: "local-missing") { d in await d.local(missing: true) },
        Screen(name: "local-other") { d in
            await d.local()
            d.model.local.setOther("ibm-granite/granite-4.2-8b-GGUF")
        },
        Screen(name: "local-narrow", width: 700) { d in await d.local() },
        Screen(name: "cloud-idle") { d in
            await d.local()
            d.model.choose(.cloud)
            await d.drain()
        },
        Screen(name: "chatgpt-waiting") { d in await d.chatgpt(.running) },
        Screen(name: "chatgpt-signed-in") { d in await d.chatgpt(.done) },
        Screen(name: "chatgpt-failed") { d in await d.chatgpt(.failed) },
        Screen(name: "cloud-works") { d in
            await d.cloud(check: .works, models: ["claude-opus-5-5", "claude-sonnet-5"])
        },
        Screen(name: "cloud-rejected") { d in await d.cloud(check: .rejected) },
        Screen(name: "cloud-testing") { d in
            await d.local()
            d.model.choose(.cloud)
            d.model.cloud.choose(.anthropic)
            d.model.cloud.setKey("sk-ant-1234")
            await d.model.cloud.test()
        },
        Screen(name: "cloud-environment") { d in
            await d.local()
            d.host.reply(
                RPC.KeysStatus.self,
                with: KeyList(keys: [
                    KeyStatus(provider: "anthropic", source: .env, env: "ANTHROPIC_API_KEY")
                ]))
            d.model.choose(.cloud)
            d.model.cloud.choose(.anthropic)
            await d.drain()
        },
        Screen(name: "server-found") { d in await d.server(models: ["qwen3:8b", "granite4:8b"]) },
        Screen(name: "server-empty") { d in await d.server(models: []) },
        Screen(name: "server-failed") { d in await d.server(models: nil) },
        Screen(name: "project") { d in try await d.project() },
        Screen(name: "project-chosen") { d in
            try await d.project()
            await d.model.project.chooseFolder()
            d.model.project.toggle("p-api-server")
        },
    ]

    /// One screen of each step, for the palettes and densities.
    nonisolated static let steps = [
        "welcome", "local-downloading", "cloud-works", "server-found", "project-chosen",
    ]

    @Test("each screen renders", arguments: screens)
    func renders(_ screen: Screen) async throws {
        let driver = try Driver()
        try await screen.reach(driver)
        try render(driver.model, screen, look: Look(), named: "low-dark")
    }

    @Test(
        "one screen of each step renders in every palette and lays out in both densities",
        arguments: screens.filter { steps.contains($0.name) })
    func palettes(_ screen: Screen) async throws {
        let driver = try Driver()
        try await screen.reach(driver)
        for name in Palette.builtinNames {
            try render(driver.model, screen, look: try #require(Look(theme: name)), named: name)
        }
        for density in Density.allCases {
            let host = NSHostingView(
                rootView: OnboardingView(model: driver.model).look(Look(density: density)))
            host.frame = NSRect(x: 0, y: 0, width: screen.width, height: screen.height)
            host.layoutSubtreeIfNeeded()
            #expect(host.fittingSize.width > 0, "\(screen.name) \(density)")
        }
    }

    /// Bug 6: the empty Model picker says what to do, in `text_muted`, never "".
    @Test("the picker has a placeholder")
    func thePickerHasAPlaceholder() async throws {
        let driver = try Driver()
        await driver.local()
        driver.model.choose(.cloud)
        driver.model.cloud.choose(.anthropic)
        await driver.drain()
        #expect(!driver.model.cloud.canChooseModel)
        #expect(CloudPathView.placeholder(driver.model.cloud) == "Sign in to list models")
        let shown = LowPicker.shown(
            label: "", placeholder: CloudPathView.placeholder(driver.model.cloud))
        #expect(shown.text == "Sign in to list models" && shown.isPlaceholder)
        await driver.cloud(check: .works, models: ["claude-opus-5-5", "claude-sonnet-5"])
        #expect(driver.model.cloud.canChooseModel)
        #expect(OnboardingFormat.pickerPlaceholder(canChoose: true) == "Choose a model")
        #expect(
            OnboardingFormat.tooBigRow(5)
                == "5 larger models need more memory than this computer has")
        #expect(ModelRow.wraps(520) && !ModelRow.wraps(800))
    }

    @Test("Other's Choose a file… is enabled, and waits while the file it picked is added")
    func chooseFileEnabled() async throws {
        let driver = try Driver()
        await driver.local()
        let local = driver.model.local
        local.select(OnboardingModel.LocalPath.otherID)
        #expect(LocalPathView.canChooseFile(local))
        #expect(LocalPathView.chooseFile == "Choose a file…")
        try render(
            driver.model, Screen(name: "local-other-file") { _ in }, look: Look(),
            named: "low-dark")
        // The host takes its time: the button waits meanwhile.
        driver.host.on(RPC.ModelsAddFile.self) { _ in
            try await Task.sleep(for: .milliseconds(50))
            return ModelAdded(id: "granite-4.2-3b")
        }
        let adding = Task { await local.addFile("/m/granite.gguf") }
        while !local.adding { await Task.yield() }
        #expect(!LocalPathView.canChooseFile(local))
        await adding.value
        #expect(LocalPathView.canChooseFile(local))
    }

    /// `ImageRenderer` draws the screen to an image that is not blank.
    private func render(
        _ model: OnboardingModel, _ screen: Screen, look: Look, named theme: String
    ) throws {
        let renderer = ImageRenderer(
            content: OnboardingView(model: model)
                .look(look)
                .frame(width: screen.width, height: screen.height))
        renderer.scale = 1
        let image = try #require(renderer.cgImage, "\(screen.name) in \(theme)")
        #expect(image.width == Int(screen.width))
        let rep = NSBitmapImageRep(cgImage: image)
        #expect(distinctColors(rep) > 4, "\(screen.name) in \(theme) is nearly blank")
    }

    @Test("snapshots for review")
    func snapshots() async throws {
        guard let out = ProcessInfo.processInfo.environment["LOW_ONBOARDING_OUT"], !out.isEmpty
        else { return }
        let folder = URL(fileURLWithPath: out, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for screen in OnboardingViewTests.screens {
            for theme in ["low-dark", "low-light"] {
                let driver = try Driver()
                try await screen.reach(driver)
                let look = try #require(Look(theme: theme))
                let view = OnboardingView(model: driver.model).look(look)
                let data = try #require(png(view, width: screen.width, height: screen.height))
                try data.write(to: folder.appendingPathComponent("\(screen.name)-\(theme).png"))
            }
        }
    }

    private func png(_ view: some View, width: CGFloat, height: CGFloat) -> Data? {
        let host = NSHostingView(rootView: view)
        let frame = NSRect(x: 0, y: 0, width: width, height: height)
        let window = TestWindow(
            contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        host.frame = frame
        host.layoutSubtreeIfNeeded()
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
        host.cacheDisplay(in: host.bounds, to: rep)
        return rep.representation(using: .png, properties: [:])
    }

    private func distinctColors(_ rep: NSBitmapImageRep) -> Int {
        var seen = Set<[Int]>()
        for x in stride(from: 0, to: rep.pixelsWide, by: 9) {
            for y in stride(from: 0, to: rep.pixelsHigh, by: 9) {
                var samples = [Int](repeating: 0, count: max(4, rep.samplesPerPixel))
                rep.getPixel(&samples, atX: x, y: y)
                seen.insert(Array(samples.prefix(3)))
            }
        }
        return seen.count
    }
}

/// Drives an onboarding model on a `FakeHost` with the onboarding fixture to a screen.
@MainActor
final class Driver {
    let host = FakeHost()
    let model: OnboardingModel
    let jobs = JobIDs()

    init() throws {
        FixturePlayer.install(try Fixture.named("jobs_pull"), on: host)
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent(
                "low-onboarding-views-\(getpid())/notes-site", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let env = AppEnvironment.testing(
            folder: folder, now: Date(timeIntervalSince1970: 1_795_780_800))
        model = OnboardingModel(client: host, env: env)
        let model = model
        host.start { events in
            for event in events { model.apply(event) }
        }
        host.on(RPC.JobsStart.self) { [jobs] params in
            JobStarted(job: Driver.job(jobs.next(), params.spec, .queued))
        }
        host.on(RPC.JobsCancel.self) { _ in Empty() }
        host.on(RPC.SettingsSet.self) { _ in Empty() }
        host.on(RPC.KeysSet.self) { _ in Empty() }
    }

    func drain() async {
        for _ in 0..<4 {
            await host.settle()
            await model.settle()
        }
    }

    nonisolated static func job(
        _ id: Int, _ spec: JobSpec, _ state: JobState, done: Int = 0, total: Int = 0,
        note: String? = nil, message: String? = nil, result: JobResult? = nil, at: Int = 0
    ) -> Job {
        Job(
            id: JobID(id), spec: spec, title: "job \(id)", state: state, done: done,
            total: total, note: note, message: message, result: result, started: 0, updated: at)
    }

    /// Step 2 on this computer, the overview read.
    func local(missing: Bool = false) async {
        if missing {
            host.reply(
                RPC.ModelsOverview.self,
                with: ModelsOverview(
                    machine: Machine(
                        os: "macos", osVersion: "macOS 27.0", arch: "aarch64", cpu: "Apple M2",
                        cpuThreads: 8, ramTotalMb: 8192, ramAvailableMb: 1200, appleSilicon: true,
                        budgetMb: 3174)))
        }
        model.getStarted()
        await drain()
    }

    /// The suggested model downloading, in a state.
    func download(_ state: JobState, done: Int, message: String? = nil, at: Int = 0) async {
        if model.local.download == nil {
            await model.local.download(model.local.selection ?? "bonsai-2-9b")
            host.emit(
                .job(
                    Driver.job(
                        jobs.current, .pull(spec: model.local.selection ?? ""), .running,
                        total: 3_400_000_000, note: "Ternary-Bonsai-2-9B-Q2_0.gguf", at: 2)))
            await drain()
        }
        host.emit(
            .job(
                Driver.job(
                    jobs.current, .pull(spec: model.local.selection ?? ""), state, done: done,
                    total: 3_400_000_000, note: "Ternary-Bonsai-2-9B-Q2_0.gguf", message: message,
                    at: at)))
        await drain()
    }

    /// Step 2 with ChatGPT chosen and a sign-in waiting for the browser, finished with the
    /// plan's models, or failed.
    func chatgpt(_ state: JobState) async {
        await local()
        model.choose(.cloud)
        await drain()
        await model.cloud.startSignIn()
        let spec = JobSpec.signIn(provider: "chatgpt")
        var waiting = Driver.job(
            jobs.current, spec, .running,
            note: "Waiting for you to finish signing in in your browser")
        waiting.openUrl = "http://127.0.0.1:49152/auth/start?a=Zk3vQ0pXr1cT9w"
        host.emit(.job(waiting))
        await drain()
        switch state {
        case .done:
            let account = Account(
                state: .signedIn, label: "ada@example.com", email: "ada@example.com",
                planUsage: true)
            host.emit(
                .job(
                    Driver.job(
                        jobs.current, spec, .done, message: "Signed in as ada@example.com",
                        result: .signIn(
                            SignInResult(provider: "chatgpt", account: account, firstTime: true)
                        ))))
            await drain()
            let list = ModelList(
                provider: "chatgpt",
                models: [
                    ListedModel(id: "gpt-6.2-sol", name: "GPT-6.2 Sol"),
                    ListedModel(id: "gpt-6.1-sol", name: "GPT-6.1 Sol"),
                ], default: 0)
            host.emit(
                .job(
                    Driver.job(
                        jobs.current, .listModels(provider: "chatgpt"), .done,
                        result: .listModels(list))))
        case .failed:
            host.emit(
                .job(
                    Driver.job(
                        jobs.current, spec, .failed,
                        message: "Sign-in timed out. Try again. If the browser showed an error "
                            + "from OpenAI, choose Register again.")))
        default:
            break
        }
        await drain()
    }

    /// Step 2 with a cloud key tested.
    func cloud(check: KeyCheck, models: [String] = []) async {
        await local()
        model.choose(.cloud)
        model.cloud.choose(.anthropic)
        model.cloud.setKey("sk-ant-1234")
        await model.cloud.test()
        let message = check == .works ? "The key works." : "401: the key was rejected"
        host.emit(
            .job(
                Driver.job(
                    jobs.current, .validateKey(provider: "anthropic"), .done, message: message,
                    result: .validateKey(
                        KeyCheckResult(provider: "anthropic", check: check, models: models)))))
        await drain()
    }

    /// Step 2 with a server detected: its models, none, or nothing answering (`nil`).
    func server(models: [String]?) async {
        await local()
        model.choose(.server)
        await model.server.detect()
        let spec = JobSpec.listModels(provider: "ollama")
        if let models {
            let list = ModelList(
                provider: "ollama", baseUrl: "http://127.0.0.1:11434/v1",
                models: models.map { ListedModel(id: $0, detail: "5.2 GB") })
            host.emit(.job(Driver.job(jobs.current, spec, .done, result: .listModels(list))))
        } else {
            host.emit(.job(Driver.job(jobs.current, spec, .failed, message: "no model list")))
        }
        await drain()
    }

    /// Step 3, with folders found from the terminal.
    func project() async throws {
        host.reply(
            RPC.ProjectsList.self,
            with: ProjectList(projects: [
                Project(
                    id: "p-api-server", path: "/work/api-server", name: "api-server",
                    lastOpened: 1_795_780_800 - 2 * 86_400),
                Project(
                    id: "p-dotfiles", path: "/work/dotfiles", name: "dotfiles",
                    lastOpened: 1_795_780_800 - 21 * 86_400),
            ]))
        await cloud(check: .works, models: ["claude-opus-5-5"])
        await model.continueToProject()
        try #require(model.step == .project)
    }
}

/// Job ids handed out by the fake host.
final class JobIDs: @unchecked Sendable {
    private let lock = NSLock()
    private var last = 0

    func next() -> Int {
        lock.withLock {
            last += 1
            return last
        }
    }

    var current: Int { lock.withLock { last } }
}
