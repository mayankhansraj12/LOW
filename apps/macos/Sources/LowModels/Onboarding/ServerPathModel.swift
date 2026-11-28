import Foundation
import LowClient
import LowProtocol
import Observation

extension OnboardingModel {
    /// Step 2, "A server I already run" (ui-spec 6.3): its address, "Detect" (a
    /// `list_models` job), the model to use and the context window it has.
    @MainActor @Observable public final class ServerPath {
        /// The preset chips. A preset fills the address.
        public enum Preset: String, Hashable, Sendable, CaseIterable, Identifiable {
            case ollama
            case lmStudio
            case llamaServer
            case custom

            public var id: String { rawValue }

            public var title: String {
                switch self {
                case .ollama: "Ollama"
                case .lmStudio: "LM Studio"
                case .llamaServer: "llama-server"
                case .custom: "Custom"
                }
            }

            /// Where it listens by default.
            public var hostPort: String? {
                switch self {
                case .ollama: "127.0.0.1:11434"
                case .lmStudio: "127.0.0.1:1234"
                case .llamaServer: "127.0.0.1:8080"
                case .custom: nil
                }
            }

            /// The address it fills in, as the mockup writes it.
            public var address: String? {
                hostPort.map { "http://\($0)/v1" }
            }

            /// The chip's words: "Ollama 127.0.0.1:11434", "Custom".
            public var label: String {
                hostPort.map { "\(title) \($0)" } ?? title
            }
        }

        /// What "Detect" found.
        public enum Detection: Hashable, Sendable {
            case idle
            case detecting
            /// It answers and lists models.
            case found
            /// It answers, but lists no models: the model's name is typed.
            case empty
            /// Nothing answers at the address.
            case failed
        }

        /// The context window the field starts with, as the mockup shows it.
        public static let defaultContextWindow = 32768
        /// What the context window field takes.
        public static let contextWindowRange = 1024...1_048_576

        public private(set) var preset: Preset = .ollama
        public private(set) var address = Preset.ollama.address ?? ""
        public private(set) var key = Secret()
        public private(set) var detection: Detection = .idle
        public private(set) var models: [ListedModel] = []
        /// The address that answered (with `/v1` when the server needed it).
        public private(set) var baseURL: String?
        public private(set) var model: String?
        /// The model's name, typed when the server lists none.
        public private(set) var typedModel = ""
        /// Used when the server does not report it.
        public var contextWindow = ServerPath.defaultContextWindow

        @ObservationIgnored private let ctx: OnboardingContext
        @ObservationIgnored private var generation = 0

        init(ctx: OnboardingContext) {
            self.ctx = ctx
        }

        // MARK: What it shows

        /// Ollama at its own address and without a key is the built-in `ollama` provider:
        /// nothing to add to config.toml.
        public var usesBuiltinOllama: Bool {
            preset == .ollama && address == Preset.ollama.address && key.isBlank
        }

        /// What the server is, for the result line: the preset, or the usual server at a
        /// port, or the address.
        public var kind: String {
            if preset != .custom { return preset.title }
            let hostPort = ServerPath.hostPort(of: address)
            let port = hostPort.split(separator: ":").last.map(String.init)
            return Preset.allCases.first { $0.hostPort?.hasSuffix(":\(port ?? "")") == true }?
                .title ?? hostPort
        }

        /// The provider id the server is saved under: `ollama` for the built-in provider,
        /// else a name from its port (`ServerForm::suggest_name` of `low_view::app`).
        public var providerName: String {
            if usesBuiltinOllama { return "ollama" }
            switch ServerPath.port(of: address) {
            case "11434": return "ollama-server"
            case "1234": return "lmstudio"
            case "8080": return "llama"
            default: return "server"
            }
        }

        /// The result beside "Detect"; while it runs, the button shows the spinner.
        public var detectionText: String? {
            switch detection {
            case .idle, .detecting: nil
            case .found: "\(kind) · \(OnboardingFormat.count(models.count, "model"))"
            case .empty: "It answers, but lists no models: type the model's name"
            case .failed: "Nothing answers at this address"
            }
        }

        /// The model Continue would use.
        public var chosenModel: String? {
            switch detection {
            case .found: return model
            case .empty:
                let name = typedModel.trimmingCharacters(in: .whitespacesAndNewlines)
                return name.isEmpty ? nil : name
            case .idle, .detecting, .failed: return nil
            }
        }

        /// The server was detected and a model chosen.
        public var canContinue: Bool { chosenModel != nil && baseURL != nil }

        public var canDetect: Bool {
            detection != .detecting && !ServerPath.trimmed(address).isEmpty
        }

        /// `provider/model`, what Continue writes as `default_model`.
        public var defaultModel: String? {
            chosenModel.map { "\(providerName)/\($0)" }
        }

        // MARK: What the user does

        public func choose(_ preset: Preset) {
            self.preset = preset
            if let address = preset.address { self.address = address }
            reset()
        }

        public func setAddress(_ text: String) {
            guard text != address else { return }
            address = text
            preset = Preset.allCases.first { $0.address == text } ?? .custom
            reset()
        }

        public func setKey(_ text: String) {
            key = Secret(text)
        }

        public func chooseModel(_ id: String) {
            guard models.contains(where: { $0.id == id }) else { return }
            model = id
        }

        public func setTypedModel(_ text: String) {
            typedModel = text
        }

        /// "Detect": ask the server what it has (`list_models`, by address, or `ollama`).
        public func detect() async {
            guard canDetect else { return }
            reset()
            detection = .detecting
            let target = usesBuiltinOllama ? "ollama" : ServerPath.trimmed(address)
            let current = generation
            do {
                try await ctx.jobs.start(.listModels(provider: target)) { [weak self] job in
                    self?.detected(job, generation: current)
                }
            } catch {
                if current == generation { detection = .failed }
            }
        }

        // MARK: Continue

        /// Save the server as a provider (unless it is the built-in Ollama), with its key
        /// and its context window, then make the model the default. Returns it.
        func commit() async throws -> String? {
            guard canContinue, let defaultModel, let model = chosenModel, let baseURL else {
                return nil
            }
            // What was on screen when Continue was pressed.
            let (name, typedKey, window) = (providerName, key.trimmed, contextWindow)
            if !usesBuiltinOllama {
                let table = "providers.\(name)"
                try await ctx.client.setSetting("\(table).type", .string("openai-compatible"))
                try await ctx.client.setSetting("\(table).base_url", .string(baseURL))
                if !typedKey.isEmpty {
                    try await ctx.client.setKey(provider: name, key: typedKey)
                    key = Secret()
                }
                // The model's window, as egui writes it (`set_model_window`). An older host
                // refuses the key with `bad_params`; the server may report its window anyway.
                do {
                    try await ctx.client.setModelWindow(
                        provider: name, model: model, tokens: window)
                } catch let error as LowError where error.kind == .badParams {
                    // Without the window: LOW asks the server, or uses its default.
                }
            }
            try await ctx.client.setSetting("default_model", .string(defaultModel))
            return defaultModel
        }

        func forgetKey() {
            key = Secret()
        }

        // MARK: Jobs

        private func reset() {
            generation += 1
            detection = .idle
            models = []
            baseURL = nil
            model = nil
        }

        private func detected(_ job: Job, generation current: Int) {
            guard current == generation else { return }
            switch job.state {
            case .queued, .running, .unknown:
                detection = .detecting
            case .done:
                guard case .listModels(let list) = job.result else {
                    detection = .failed
                    return
                }
                models = list.models
                baseURL = list.baseUrl ?? ServerPath.trimmed(address)
                model = OnboardingModel.pick(list)
                detection = list.models.isEmpty ? .empty : .found
            case .failed, .cancelled:
                detection = .failed
            }
        }

        // MARK: Addresses

        /// Without spaces and a trailing `/`.
        nonisolated static func trimmed(_ address: String) -> String {
            var a = address.trimmingCharacters(in: .whitespacesAndNewlines)
            while a.hasSuffix("/") { a.removeLast() }
            return a
        }

        /// "127.0.0.1:11434" of "http://127.0.0.1:11434/v1".
        nonisolated static func hostPort(of address: String) -> String {
            let a = trimmed(address)
            let rest = a.range(of: "://").map { String(a[$0.upperBound...]) } ?? a
            return rest.split(separator: "/").first.map(String.init) ?? rest
        }

        /// "11434" of "http://127.0.0.1:11434/v1".
        nonisolated static func port(of address: String) -> String? {
            let hostPort = hostPort(of: address)
            guard let colon = hostPort.lastIndex(of: ":") else { return nil }
            return String(hostPort[hostPort.index(after: colon)...])
        }
    }
}
