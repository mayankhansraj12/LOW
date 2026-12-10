import Foundation
import LowClient
import LowProtocol
import Observation

extension OnboardingModel {
    /// Step 2, "Cloud" (ui-spec 6.3): a provider, its key, a test of the key
    /// (`validate_key`), and the model to use from the list the test returns. ChatGPT
    /// signs in instead: "Continue with ChatGPT" starts a `sign_in` job, the browser opens
    /// its page, and the model list (`list_models`) follows once the account allows plan
    /// use.
    @MainActor @Observable public final class CloudPath {
        public enum Provider: String, Hashable, Sendable, CaseIterable, Identifiable {
            case chatgpt
            case anthropic
            case openai
            case openrouter
            case venice

            /// The provider id in config.toml and the keychain.
            public var id: String { rawValue }

            public var title: String {
                switch self {
                case .chatgpt: "ChatGPT"
                case .anthropic: "Anthropic"
                case .openai: "OpenAI"
                case .openrouter: "OpenRouter"
                case .venice: "Venice"
                }
            }

            /// The line beside it, as the onboarding mockup words it.
            public var detail: String {
                switch self {
                case .chatgpt: "Use your ChatGPT plan"
                case .anthropic: "Claude models"
                case .openai: "GPT models"
                case .openrouter: "Models from many vendors with one key"
                case .venice: "Private, open models with one key"
                }
            }

            /// It signs in instead of taking a key.
            public var signsIn: Bool { self == .chatgpt }

            /// Where to create a key (`CloudProvider::key_url` of `low_view::app`); none for
            /// a provider that signs in.
            public var keyPage: URL? {
                switch self {
                case .chatgpt: nil
                case .anthropic: URL(string: "https://console.anthropic.com/settings/keys")!
                case .openai: URL(string: "https://platform.openai.com/api-keys")!
                case .openrouter: URL(string: "https://openrouter.ai/settings/keys")!
                case .venice: URL(string: "https://venice.ai/settings/api")!
                }
            }
        }

        /// The "Test" button's result beside it.
        public enum Check: Hashable, Sendable {
            /// Nothing yet.
            case idle
            case testing
            /// The provider accepted the key.
            case works
            /// The provider's answer, or why the key could not be checked.
            case failed(String)
        }

        /// A sign-in (`sign_in` job), as the ChatGPT card shows it.
        public enum SignInStep: Hashable, Sendable {
            case idle
            /// Waiting for the browser: the job once `jobs.start` answered, and the page the
            /// browser was sent to once the host gave it.
            case waiting(JobID?, page: URL?)
            /// Why it failed, in the host's words (the plan's strings).
            case failed(String)
        }

        public private(set) var provider: Provider = .chatgpt
        public private(set) var key = Secret()
        public private(set) var check: Check = .idle
        /// The model list is read after a test that listed none (OpenRouter, Venice).
        public private(set) var listing = false
        public private(set) var models: [ListedModel] = []
        public private(set) var model: String?
        /// Why the model list could not be read.
        public private(set) var listError: String?
        /// Where each provider's key comes from already (`keys.status`).
        public private(set) var saved: [String: KeyStatus] = [:]
        /// "Use a different key" was pressed for a key found already.
        public private(set) var usesDifferentKey = false

        /// The ChatGPT sign-in under way, or how the last one ended.
        public private(set) var signIn: SignInStep = .idle
        /// Who is signed in to ChatGPT: from `keys.status`, or the sign-in that just ended.
        public private(set) var account: Account?
        /// The sign-in that just ended was the first to allow plan use.
        public private(set) var firstTime = false
        /// The first-time dialog is up ("You're using your ChatGPT plan"), once per account.
        public private(set) var welcome = false

        @ObservationIgnored private let ctx: OnboardingContext
        /// Sign-in jobs whose page was opened already: once per job.
        @ObservationIgnored private var opened: Set<JobID> = []
        @ObservationIgnored private var generation = 0
        @ObservationIgnored private var keysRead = false

        init(ctx: OnboardingContext) {
            self.ctx = ctx
        }

        // MARK: What it shows

        /// A key the host has already for this provider, unless the user wants another.
        public var savedKey: KeyStatus? {
            guard !provider.signsIn, !usesDifferentKey, let status = saved[provider.id] else {
                return nil
            }
            switch status.source {
            case .env, .keychain, .file: return status
            case .missing, .unknown: return nil
            }
        }

        /// Keys go to credentials.toml: a key the host has is kept there, or `LOW_KEYCHAIN`
        /// turns the keychain off for the host this app starts. Before any key is saved, a
        /// `[secrets] store = "file"` cannot be told from here, so the help names the
        /// keychain.
        public var fileStore: Bool {
            if saved.values.contains(where: { $0.source == .file }) { return true }
            let off = ["off", "0", "no", "false", "file"]
            return SettingsSystem.live.value("LOW_KEYCHAIN").map { off.contains($0.lowercased()) }
                ?? false
        }

        /// What replaces the key field when a key is found: "Using ANTHROPIC_API_KEY from
        /// your environment".
        public var savedKeyText: String? {
            guard let status = savedKey else { return nil }
            switch status.source {
            case .env:
                return "Using \(status.env ?? "the variable") from your environment"
            case .keychain:
                return "Using the key in the keychain"
            case .file, .missing, .unknown:
                return "Using the key saved earlier"
            }
        }

        /// The test result as the line beside "Test" says it.
        public var checkText: String? {
            switch check {
            case .idle: nil
            case .testing: "Testing"
            case .works:
                models.isEmpty
                    ? "Key works" : "Key works · \(OnboardingFormat.count(models.count, "model"))"
            case .failed(let message): message
            }
        }

        /// A test that passed, or (ChatGPT) an account that allows plan use.
        public var passed: Bool {
            provider.signsIn ? SignIn.isReady(account) : check == .works
        }

        /// "Test" applies: a key is typed or found, and no test is running.
        public var canTest: Bool {
            !provider.signsIn && check != .testing && (savedKey != nil || !key.isBlank)
        }

        /// The browser is open for a sign-in.
        public var isSigningIn: Bool {
            if case .waiting = signIn { return true }
            return false
        }

        /// "Continue with ChatGPT" applies: ChatGPT is chosen and no sign-in is under way.
        public var canSignIn: Bool { provider.signsIn && !isSigningIn }

        /// The line under the card: who is signed in, whether plan use is allowed, or that
        /// the sign-in expired.
        public var accountText: String? {
            guard provider.signsIn, let account, account.state != .none else { return nil }
            return SignIn.status(account)
        }

        /// The error of the last sign-in, in the host's words.
        public var signInError: String? {
            if case .failed(let message) = signIn { return message }
            return nil
        }

        /// The model picker is enabled after a test that passed.
        public var canChooseModel: Bool { passed && !models.isEmpty }

        /// "Continue is enabled once a key has passed its test" (6.3), with a model to use.
        public var canContinue: Bool { passed && model != nil }

        /// `provider/model`, what Continue writes as `default_model`.
        public var defaultModel: String? {
            guard let model else { return nil }
            return "\(provider.id)/\(model)"
        }

        // MARK: What the user does

        /// Read where keys come from, once.
        func load() async {
            guard !keysRead else { return }
            keysRead = true
            await readKeys()
        }

        public func choose(_ provider: Provider) {
            guard provider != self.provider else { return }
            cancelSignIn()
            self.provider = provider
            key = Secret()
            usesDifferentKey = false
            reset()
            listIfSignedIn()
        }

        public func setKey(_ text: String) {
            guard text != key.text else { return }
            key = Secret(text)
            reset()
        }

        /// "Use a different key": type one instead of the key found.
        public func useDifferentKey() {
            usesDifferentKey = true
            reset()
        }

        public func chooseModel(_ id: String) {
            guard canChooseModel, models.contains(where: { $0.id == id }) else { return }
            model = id
        }

        /// "Where do I get a key?": the provider's page.
        public func openKeyPage() {
            if let page = provider.keyPage { ctx.env.urls.open(page) }
        }

        // MARK: ChatGPT

        /// "Continue with ChatGPT": start a `sign_in` job. Its page opens in the browser
        /// once the host gives it; nothing secret travels either way. `consent` asks for
        /// plan use again; `fresh` registers LOW again ("Register again").
        public func startSignIn(consent: Bool = false, fresh: Bool = false) async {
            guard canSignIn else { return }
            reset()
            firstTime = false
            signIn = .waiting(nil, page: nil)
            let current = generation
            do {
                let id = try await ctx.jobs.start(
                    .signIn(provider: provider.id, consent: consent, fresh: fresh)
                ) { [weak self] job in
                    self?.signedIn(job, generation: current)
                }
                // Cancelled (or another provider chosen) before the host answered.
                if current != generation {
                    ctx.jobs.forget(id)
                    try? await ctx.jobs.cancel(id)
                }
            } catch {
                if current == generation { signIn = .failed(OnboardingContext.describe(error)) }
            }
        }

        /// "Cancel" while the browser is open: the host closes its listener.
        public func cancelSignIn() {
            guard case .waiting(let id, _) = signIn else { return }
            signIn = .idle
            generation += 1
            // Not answered yet: `startSignIn` cancels it when it is.
            guard let id else { return }
            ctx.jobs.forget(id)
            let jobs = ctx.jobs
            ctx.spawn { try? await jobs.cancel(id) }
        }

        /// "Got it" on the first-time dialog.
        public func dismissWelcome() {
            welcome = false
        }

        /// "Open the page again", in case the browser window was closed.
        public func reopenSignInPage() {
            if case .waiting(_, let page?) = signIn { ctx.env.urls.open(page) }
        }

        /// "Test": ask the provider whether the key works (`validate_key`). The typed key
        /// goes to the host in the job's spec; a key found already is the host's own.
        public func test() async {
            guard canTest else { return }
            reset()
            check = .testing
            let typed = savedKey == nil ? key.trimmed : nil
            let current = generation
            do {
                try await ctx.jobs.start(.validateKey(provider: provider.id, key: typed)) {
                    [weak self] job in
                    self?.checked(job, generation: current)
                }
            } catch {
                if current == generation { check = .failed(OnboardingContext.describe(error)) }
            }
        }

        // MARK: Continue

        /// Store the typed key (`keys.set`), then make the model the default. Returns it.
        func commit() async throws -> String? {
            guard canContinue, let defaultModel else { return nil }
            let provider = provider.id
            if !self.provider.signsIn, savedKey == nil, !key.isBlank {
                try await ctx.client.setKey(provider: provider, key: key.trimmed)
                // Stored: the key is not kept here any longer.
                key = Secret()
                usesDifferentKey = false
                saved[provider] = KeyStatus(provider: provider, source: .keychain)
                await readKeys()
            }
            try await ctx.client.setSetting("default_model", .string(defaultModel))
            return defaultModel
        }

        /// Drop the typed key.
        func forgetKey() {
            key = Secret()
        }

        // MARK: Jobs

        /// A new key, provider or test: earlier answers no longer apply.
        private func reset() {
            generation += 1
            check = .idle
            listing = false
            models = []
            model = nil
            listError = nil
        }

        private func readKeys() async {
            if let keys = try? await ctx.client.keyStatus() {
                for status in keys { saved[status.provider] = status }
                if let found = saved[SignIn.provider]?.account { account = found }
            }
            listIfSignedIn()
        }

        /// ChatGPT is chosen and its account allows plan use: read its models, once.
        private func listIfSignedIn() {
            guard provider.signsIn, SignIn.isReady(account), models.isEmpty, !listing,
                !isSigningIn
            else { return }
            list(generation: generation)
        }

        private func signedIn(_ job: Job, generation current: Int) {
            guard current == generation else { return }
            switch job.state {
            case .queued, .running, .unknown:
                let page = SignIn.page(job.openUrl)
                if let page, !opened.contains(job.id) {
                    opened.insert(job.id)
                    ctx.env.urls.open(page)
                }
                if case .waiting(_, let known) = signIn {
                    signIn = .waiting(job.id, page: page ?? known)
                }
            case .done:
                signIn = .idle
                guard case .signIn(let result) = job.result else {
                    signIn = .failed(job.message ?? job.title)
                    return
                }
                account = result.account
                firstTime = result.firstTime
                welcome = SignIn.welcomeOnce(result, defaults: ctx.env.defaults)
                if !SignIn.isReady(result.account) {
                    signIn = .failed(SignIn.planUseOff(result.account))
                }
                ctx.spawn { [weak self] in await self?.readKeys() }
            case .failed:
                signIn = .failed(job.message ?? job.title)
            case .cancelled:
                signIn = .idle
            }
        }

        private func checked(_ job: Job, generation current: Int) {
            guard current == generation else { return }
            switch job.state {
            case .queued, .running:
                check = .testing
            case .done:
                guard case .validateKey(let result) = job.result else {
                    check = .failed(job.message ?? job.title)
                    return
                }
                switch result.check {
                case .works:
                    check = .works
                    if result.models.isEmpty {
                        // OpenRouter and Venice check a key without listing models: ask for
                        // the list.
                        list(generation: current)
                    } else {
                        models = result.models.map { ListedModel(id: $0) }
                        model = models.first?.id
                    }
                case .rejected, .unknown:
                    check = .failed(job.message ?? job.title)
                }
            case .failed:
                check = .failed(job.message ?? job.title)
            case .cancelled:
                check = .idle
            case .unknown:
                break
            }
        }

        private func list(generation current: Int) {
            listing = true
            let provider = provider.id
            ctx.spawn { [weak self] in
                guard let self else { return }
                do {
                    try await ctx.jobs.start(.listModels(provider: provider)) { [weak self] job in
                        self?.listed(job, generation: current)
                    }
                } catch {
                    guard current == generation else { return }
                    listing = false
                    listError = OnboardingContext.describe(error)
                }
            }
        }

        private func listed(_ job: Job, generation current: Int) {
            guard current == generation else { return }
            switch job.state {
            case .queued, .running, .unknown:
                return
            case .done:
                listing = false
                guard case .listModels(let list) = job.result else {
                    listError = job.message ?? job.title
                    return
                }
                models = list.models
                model = OnboardingModel.pick(list)
            case .failed, .cancelled:
                listing = false
                listError = job.message ?? job.title
            }
        }
    }

    /// The model a list suggests (`default`), else its first.
    nonisolated static func pick(_ list: ModelList) -> String? {
        if let i = list.default, list.models.indices.contains(i) { return list.models[i].id }
        return list.models.first?.id
    }
}
