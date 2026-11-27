import Foundation
import LowClient
import LowProtocol
import Observation

extension OnboardingModel {
    /// Step 2, "Cloud API key" (ui-spec 6.3): a provider, its key, a test of the key
    /// (`validate_key`), and the model to use from the list the test returns.
    @MainActor @Observable public final class CloudPath {
        public enum Provider: String, Hashable, Sendable, CaseIterable, Identifiable {
            case anthropic
            case openai
            case openrouter

            /// The provider id in config.toml and the keychain.
            public var id: String { rawValue }

            public var title: String {
                switch self {
                case .anthropic: "Anthropic"
                case .openai: "OpenAI"
                case .openrouter: "OpenRouter"
                }
            }

            /// The line beside it, as the onboarding mockup words it.
            public var detail: String {
                switch self {
                case .anthropic: "Claude models"
                case .openai: "GPT models"
                case .openrouter: "Models from many vendors with one key"
                }
            }

            /// Where to create a key (`CloudProvider::key_url` of `low_view::app`).
            public var keyPage: URL {
                switch self {
                case .anthropic: URL(string: "https://console.anthropic.com/settings/keys")!
                case .openai: URL(string: "https://platform.openai.com/api-keys")!
                case .openrouter: URL(string: "https://openrouter.ai/settings/keys")!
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

        public private(set) var provider: Provider = .anthropic
        public private(set) var key = Secret()
        public private(set) var check: Check = .idle
        /// The model list is read after a test that listed none (OpenRouter).
        public private(set) var listing = false
        public private(set) var models: [ListedModel] = []
        public private(set) var model: String?
        /// Why the model list could not be read.
        public private(set) var listError: String?
        /// Where each provider's key comes from already (`keys.status`).
        public private(set) var saved: [String: KeyStatus] = [:]
        /// "Use a different key" was pressed for a key found already.
        public private(set) var usesDifferentKey = false

        @ObservationIgnored private let ctx: OnboardingContext
        @ObservationIgnored private var generation = 0
        @ObservationIgnored private var keysRead = false

        init(ctx: OnboardingContext) {
            self.ctx = ctx
        }

        // MARK: What it shows

        /// A key the host has already for this provider, unless the user wants another.
        public var savedKey: KeyStatus? {
            guard !usesDifferentKey, let status = saved[provider.id] else { return nil }
            switch status.source {
            case .env, .keychain, .file: return status
            case .missing, .unknown: return nil
            }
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

        /// A test that passed.
        public var passed: Bool { check == .works }

        /// "Test" applies: a key is typed or found, and no test is running.
        public var canTest: Bool {
            check != .testing && (savedKey != nil || !key.isBlank)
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
            self.provider = provider
            key = Secret()
            usesDifferentKey = false
            reset()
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
            ctx.env.urls.open(provider.keyPage)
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
            if savedKey == nil, !key.isBlank {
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
            guard let keys = try? await ctx.client.keyStatus() else { return }
            for status in keys { saved[status.provider] = status }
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
                        // OpenRouter checks a key without listing models: ask for the list.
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
