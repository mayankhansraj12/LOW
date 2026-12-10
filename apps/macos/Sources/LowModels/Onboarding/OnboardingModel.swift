import Foundation
import LowClient
import LowProtocol
import Observation

/// First run (ui-spec 6.3): welcome; where the model runs (this computer, a cloud key, a
/// server the user runs); a project and how much LOW asks. A state machine over three
/// steps whose effects go through the client: a pull job started, a key stored and tested,
/// a server detected; then the permission mode, the projects and the first session.
/// Mirrors the onboarding reducer of `low_view::app`. (Package M6.)
///
/// The app around it routes here when `isNeeded(_:)` says so after `hello`, and leaves
/// when `handoff` says: `onboarding.handoff = { await app.applyOnboardingHandoff($0) }`.
@MainActor @Observable public final class OnboardingModel: AppPart {
    public enum Step: Int, Hashable, Sendable, CaseIterable, Comparable {
        case welcome
        case model
        case project

        public static func < (a: Step, b: Step) -> Bool { a.rawValue < b.rawValue }

        /// The stepper's label.
        public var title: String {
            switch self {
            case .welcome: "Welcome"
            case .model: "Model"
            case .project: "Project"
            }
        }

        /// 1, 2 or 3.
        public var number: Int { rawValue + 1 }
    }

    /// How the stepper draws a step.
    public enum StepState: Hashable, Sendable {
        /// Before the current one: a check, and it can be clicked to go back.
        case done
        case current
        case later
    }

    /// Where the model runs: the three cards of step 2.
    public enum Source: String, Hashable, Sendable, CaseIterable, Identifiable {
        case local
        case cloud
        case server

        public var id: String { rawValue }

        public var title: String {
            switch self {
            case .local: "On this computer"
            case .cloud: "Cloud"
            case .server: "A server I already run"
            }
        }

        public var detail: String {
            switch self {
            case .local: "Private, free, slower"
            case .cloud: "ChatGPT plan, or an API key: Claude, OpenAI, OpenRouter, Venice"
            case .server: "Ollama, LM Studio, llama-server"
            }
        }
    }

    /// How onboarding ended.
    public enum Outcome: Hashable, Sendable {
        /// "Skip for now".
        case skipped
        /// "Start".
        case finished
    }

    /// What onboarding asks of the app around it, in order.
    public enum Handoff: Hashable, Sendable {
        /// Show the workspace. `projects`: the projects Start added, the first one first;
        /// none after "Skip for now".
        case workspace(projects: [Project])
        /// Show the first session, new in the first project; it opens once its model is
        /// ready, so after a download it comes later.
        case session(SessionOpened)
        /// Something failed after onboarding left the screen: a toast.
        case problem(String)
    }

    /// The banner the workspace shows after onboarding (6.3, "Finishing").
    public enum Banner: Hashable, Sendable {
        /// After "Skip for now", until a model is set up: a neutral app banner with "Set up
        /// a model"; the composer is disabled.
        case noModel
        /// After Start while the chosen model downloads: a neutral session banner; the
        /// composer accepts text.
        case downloading(name: String, percent: Int)

        public var text: String {
            switch self {
            case .noModel:
                "No model is set up."
            case .downloading(let name, let percent):
                "\(name) is downloading (\(percent) %). Your first message is sent when it "
                    + "is ready."
            }
        }

        /// Its button.
        public var action: String? {
            switch self {
            case .noModel: "Set up a model"
            case .downloading: nil
            }
        }

        /// An app banner (under the title bar) rather than a session banner.
        public var isAppBanner: Bool { self == .noModel }
    }

    public private(set) var step: Step = .welcome
    public private(set) var source: Source = .local
    public let local: LocalPath
    public let cloud: CloudPath
    public let server: ServerPath
    public let project: ProjectStep
    /// Continue or Start is writing.
    public private(set) var isSaving = false
    /// Why Continue or Start failed, in the host's words.
    public private(set) var error: String?
    /// `nil` while onboarding is on screen.
    public private(set) var outcome: Outcome?
    /// The default model onboarding wrote.
    public private(set) var savedModel: String?
    /// Start was pressed while the model downloads: its first session opens here later.
    public private(set) var pendingProject: Project?
    /// The first session, once it opened.
    public private(set) var session: SessionOpened?

    /// Set once by the app around it.
    @ObservationIgnored public var handoff: (@MainActor (Handoff) async -> Void)?
    @ObservationIgnored private let ctx: OnboardingContext

    public init(client: any LowClient, env: AppEnvironment) {
        let ctx = OnboardingContext(client: client, env: env)
        self.ctx = ctx
        local = LocalPath(ctx: ctx)
        cloud = CloudPath(ctx: ctx)
        server = ServerPath(ctx: ctx)
        project = ProjectStep(ctx: ctx)
        local.onCommittedModel = { [weak self] model in self?.downloaded(model) }
    }

    public func apply(_ event: HostEvent) {
        if case .job(let job) = event { ctx.jobs.apply(job) }
    }

    /// Wait for the work onboarding started on its own (a model list after a key check,
    /// the default model after a download).
    public func settle() async {
        await ctx.settle()
    }

    // MARK: Routing

    /// Onboarding opens after `hello` when there is no config.toml or no default model.
    /// (`low_view::app::AppModel::new` opens it without a default model.)
    public nonisolated static func isNeeded(_ hello: Hello) -> Bool {
        !hello.hasConfig || hello.defaultModel == nil
    }

    /// A default model is configured: the host said so, or onboarding wrote one.
    public var hasModel: Bool {
        savedModel != nil || ctx.env.info.hello?.defaultModel != nil
    }

    /// What the workspace shows once onboarding has left the screen.
    public var banner: Banner? {
        guard let outcome, !hasModel else { return nil }
        if outcome == .finished, let d = local.download, d.committed, d.phase.isActive {
            return .downloading(name: d.name, percent: d.percent)
        }
        return .noModel
    }

    // MARK: Steps

    public func state(of step: Step) -> StepState {
        step < self.step ? .done : step == self.step ? .current : .later
    }

    /// The main button of the step: "Get started", "Continue" or "Start".
    public var primaryTitle: String {
        switch step {
        case .welcome: "Get started"
        case .model: "Continue"
        case .project: "Start"
        }
    }

    /// The main button can be pressed.
    public var isPrimaryEnabled: Bool {
        switch step {
        case .welcome: outcome == nil
        case .model: canContinue
        case .project: canStart
        }
    }

    /// "Continue" (step 2): the chosen path has what it needs. Local: a model is chosen;
    /// cloud: a key passed its test; server: it was detected and a model chosen.
    public var canContinue: Bool {
        guard step == .model, !isSaving, outcome == nil else { return false }
        switch source {
        case .local: return local.canContinue
        case .cloud: return cloud.canContinue
        case .server: return server.canContinue
        }
    }

    /// "Start" (step 3): a folder is chosen or ticked.
    public var canStart: Bool {
        step == .project && !isSaving && outcome == nil && project.canStart
    }

    /// Enter: the main button.
    public func primary() async {
        switch step {
        case .welcome: getStarted()
        case .model: await continueToProject()
        case .project: await finish()
        }
    }

    /// "Get started".
    public func getStarted() {
        guard step == .welcome, outcome == nil else { return }
        step = .model
        prepare()
    }

    /// A card of step 2.
    public func choose(_ source: Source) {
        guard step == .model, !isSaving, source != self.source else { return }
        self.source = source
        error = nil
        prepare()
    }

    /// "Back", or Esc.
    public func back() {
        guard !isSaving, outcome == nil, let previous = Step(rawValue: step.rawValue - 1) else {
            return
        }
        step = previous
        error = nil
    }

    /// A done step of the stepper.
    public func go(to step: Step) {
        guard step < self.step, !isSaving, outcome == nil else { return }
        self.step = step
        error = nil
    }

    /// "Continue": save the choice of step 2 and go on to the project. Cloud stores the
    /// key, then the default model; a server is added as a provider; a local model is the
    /// default at once, or once the download Continue started finishes.
    public func continueToProject() async {
        guard canContinue else { return }
        isSaving = true
        error = nil
        do {
            let model: String?
            switch source {
            case .local:
                model = try await local.commit()
            case .cloud:
                local.uncommit()
                model = try await cloud.commit()
            case .server:
                local.uncommit()
                model = try await server.commit()
            }
            if let model { savedModel = model }
        } catch {
            isSaving = false
            self.error = OnboardingContext.describe(error)
            return
        }
        isSaving = false
        if source != .cloud { cloud.forgetKey() }
        if source != .server { server.forgetKey() }
        step = .project
        await project.load()
    }

    /// "Start": write the permission mode, add the projects, leave for the workspace and
    /// open the first session in the first project (once its model is ready).
    public func finish() async {
        guard canStart else { return }
        isSaving = true
        error = nil
        let projects: [Project]
        do {
            try await ctx.client.setSetting(
                "permissions.default_mode", .string(project.mode.rawValue))
            projects = try await project.add()
        } catch {
            isSaving = false
            self.error = OnboardingContext.describe(error)
            return
        }
        isSaving = false
        guard let first = projects.first else { return }
        outcome = .finished
        forgetKeys()
        let openNow = hasModel
        if !openNow { pendingProject = first }
        await handoff?(.workspace(projects: projects))
        if openNow { await open(in: first) }
    }

    /// "Skip for now": the workspace, with the banner "No model is set up.".
    public func skip() async {
        guard outcome == nil, !isSaving else { return }
        outcome = .skipped
        forgetKeys()
        await handoff?(.workspace(projects: []))
    }

    /// Onboarding again: "Set up a model" (the banner after skipping) opens the model step;
    /// "Run setup again" (Settings › Advanced, 4.2) the welcome.
    public func reopen(at step: Step = .model) {
        guard !isSaving else { return }
        outcome = nil
        pendingProject = nil
        error = nil
        self.step = step
        if step != .welcome { prepare() }
    }

    // MARK: Work

    /// Load what the chosen path shows: this computer, or where keys come from.
    private func prepare() {
        switch source {
        case .local: ctx.spawn { [local] in await local.load() }
        case .cloud: ctx.spawn { [cloud] in await cloud.load() }
        case .server: break
        }
    }

    private func forgetKeys() {
        cloud.forgetKey()
        server.forgetKey()
    }

    /// A download Continue started finished: make its model the default, then open the
    /// first session if Start is waiting for it.
    private func downloaded(_ model: String) {
        ctx.spawn { [weak self] in
            guard let self else { return }
            do {
                try await ctx.client.setSetting("default_model", .string(model))
            } catch {
                let text = OnboardingContext.describe(error)
                if outcome == nil {
                    self.error = text
                } else {
                    await handoff?(.problem(text))
                }
                return
            }
            savedModel = model
            if outcome == .finished, let waiting = pendingProject {
                pendingProject = nil
                await open(in: waiting)
            }
        }
    }

    private func open(in project: Project) async {
        do {
            let opened = try await ctx.client.openSession(.new(project: project.id))
            session = opened
            await handoff?(.session(opened))
        } catch {
            await handoff?(.problem(OnboardingContext.describe(error)))
        }
    }
}
