import Foundation
import LowProtocol

// What a session's problem (`Status.problem`) and an unreadable config.toml
// (`Hello.configProblem`, `AppEvent.configProblem`) show, in the words and with the buttons
// of ui-spec 6.11. Some problems have a session banner, some an error block at the end of
// the transcript, one both. The views draw them; `AppModel` carries out the buttons.

/// A button of a problem's banner or block.
public enum ProblemAction: Hashable, Sendable {
    /// "Try again" after a load failed or a model did not fit, "Restart the model": start
    /// the local model (`models.run`, its id in config.toml).
    case runModel(String)
    /// "Open the model manager".
    case openModels
    /// "Open the catalog": the row "Pick a smaller file".
    case openCatalog
    /// "Use another model", "Use a local model": the composer's model picker.
    case chooseModel
    /// "Try again" after no connection: the turn goes on (it sends "continue").
    case continueTurn
    /// "Open Providers": Settings on Providers.
    case openProviders
    /// "How to install": the install command goes to the clipboard.
    case howToInstall
    /// "Locate…": choose the llama-server program.
    case locateServer
    /// "Locate…" of a missing folder: choose where the session's project is now
    /// (`projects.update` with its path).
    case locateProject
    /// "Use 32K", "Use q8_0": change one local model's own setting (its id in config.toml),
    /// then start it again.
    case changeLocalModel(String, LocalModelSetting, JSONValue)
    /// "Compact…": the Context tab asks first.
    case compact
    /// "Remove the project".
    case removeProject
    /// "Open config.toml".
    case openConfig
    /// "Reload": read config.toml again.
    case reloadConfig

    public var label: String {
        switch self {
        case .locateProject: "Locate…"
        case .changeLocalModel(_, .ctx, .number(let ctx)): "Use \(ModelsFormat.context(Int(ctx)))"
        case .changeLocalModel(_, _, .string(let value)): "Use \(value)"
        case .changeLocalModel: "Use it"
        case .runModel: "Try again"
        case .openModels: "Open the model manager"
        case .openCatalog: "Open the catalog"
        case .chooseModel: "Use another model"
        case .continueTurn: "Try again"
        case .openProviders: "Open Providers"
        case .howToInstall: "How to install"
        case .locateServer: "Locate…"
        case .compact: "Compact…"
        case .removeProject: "Remove the project"
        case .openConfig: "Open config.toml"
        case .reloadConfig: "Reload"
        }
    }
}

/// How serious a problem is: its banner's kind (5.15).
public enum ProblemLevel: Hashable, Sendable {
    case warning
    case error
}

/// A labelled button: most actions have one label, a few another in another place
/// ("Restart the model", "Use a local model").
public struct ProblemButton: Hashable, Sendable {
    public var label: String
    public var action: ProblemAction

    public init(_ action: ProblemAction, label: String? = nil) {
        self.action = action
        self.label = label ?? action.label
    }
}

/// A banner across the chat area (5.15): its words, its kind and at most two buttons.
public struct ProblemBanner: Hashable, Sendable {
    public var text: String
    public var level: ProblemLevel
    public var buttons: [ProblemButton]

    public init(_ text: String, level: ProblemLevel, buttons: [ProblemButton] = []) {
        self.text = text
        self.level = level
        self.buttons = Array(buttons.prefix(2))
    }
}

/// An error block at the end of the transcript (6.11): what happened, the thin fit bar when
/// memory is short, one row per remedy, the log's last lines in a disclosure, and buttons.
public struct ProblemBlock: Hashable, Sendable {
    /// A remedy (6.11, "Not enough memory"): its words, and the small button that applies
    /// it when the app can.
    public struct Row: Hashable, Sendable {
        public var text: String
        public var button: ProblemButton?

        public init(_ text: String, button: ProblemButton? = nil) {
            self.text = text
            self.button = button
        }
    }

    /// What a model needs and what is available, in MiB, for the thin fit bar.
    public struct Memory: Hashable, Sendable {
        public var neededMib: Int
        public var availableMib: Int

        public init(neededMib: Int, availableMib: Int) {
            self.neededMib = neededMib
            self.availableMib = availableMib
        }
    }

    public var text: String
    public var memory: Memory?
    public var rows: [Row]
    /// The server log's last lines, oldest first; empty: no disclosure.
    public var log: [String]
    public var buttons: [ProblemButton]

    public init(
        _ text: String, rows: [Row] = [], log: [String] = [], buttons: [ProblemButton] = []
    ) {
        self.text = text
        self.rows = rows
        self.log = log
        self.buttons = buttons
    }

    /// The disclosure's label.
    public static let logLabel = "Server log"
}

/// The words of 6.11 for each problem.
public enum ProblemWords {
    /// "bonsai-2.5-27b could not be loaded."
    public static func couldNotLoad(_ model: String) -> String {
        "\(model) could not be loaded."
    }

    /// "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available."
    public static func noMemory(_ model: String, neededMb: Int, availableMb: Int) -> String {
        "Not enough memory for \(model). It needs \(StatusFormat.memory(mib: neededMb)); "
            + "\(StatusFormat.memory(mib: availableMb)) is available."
    }

    /// "The model stopped (exit code 137). The system may have run out of memory. It will
    /// re-read 18K tokens, about 2.5 min, when it starts again." Without an exit code the
    /// bracket goes; the sentence about memory is for 137, the code of a process the system
    /// killed.
    public static func modelStopped(exitCode: Int?, rereadTokens: Int, rereadSecs: Int?)
        -> String
    {
        var text = "The model stopped"
        if let exitCode { text += " (exit code \(exitCode))" }
        text += "."
        if exitCode == 137 { text += " The system may have run out of memory." }
        if rereadTokens > 0 {
            text += " It will re-read \(StatusFormat.tokens(rereadTokens)) tokens"
            if let secs = rereadSecs, secs > 0 {
                text += ", about \(StatusFormat.estimate(Double(secs)))"
            }
            text += ", when it starts again."
        }
        return text
    }

    /// "No connection to api.anthropic.com."
    public static func offline(_ host: String) -> String {
        "No connection to \(host)."
    }

    /// "Anthropic rejected the key (401)."
    public static func keyRejected(_ provider: String, status: Int?) -> String {
        let name = SettingsProvider.displayName(provider)
        return status.map { "\(name) rejected the key (\($0))." } ?? "\(name) rejected the key."
    }

    /// The text of the "open elsewhere" empty state (6.11): "It is in use by low in a
    /// terminal (process 4242)." `nil` without a process.
    public static func elsewhere(_ holder: ErrorData) -> String? {
        guard let pid = holder.pid else { return nil }
        let program =
            switch holder.app {
            case "terminal", "interactive", "headless": "low in a terminal"
            case "app": "the LOW app"
            default: "another LOW process"
            }
        return "It is in use by \(program) (process \(pid))."
    }

    /// A local model's id in config.toml: `bonsai` of `local/bonsai`.
    public static func localID(_ model: String) -> String {
        model.hasPrefix("local/") ? String(model.dropFirst("local/".count)) : model
    }

    public static let llamaMissing = ModelsWords.serverMissing
    public static let contextFull = "The context is full. Compact it to continue."

    /// "The folder ~/code/api-server was not found."
    public static func folderMissing(_ path: String) -> String {
        "The folder \((path as NSString).abbreviatingWithTildeInPath) was not found."
    }

    /// "config.toml has an error on line 14: expected a string."
    public static func config(_ problem: ConfigProblem) -> String {
        let name = (problem.file as NSString).lastPathComponent
        let file = name.isEmpty ? "config.toml" : name
        let at = problem.line.map { " on line \($0)" } ?? ""
        var message = problem.message
        if !message.hasSuffix(".") { message += "." }
        return "\(file) has an error\(at): \(message)"
    }

    /// A remedy's row: "Use a 32K context (needs 8.9 GB)".
    public static func remedy(_ remedy: MemoryRemedy) -> String? {
        switch remedy {
        case .context(let ctx, let needed):
            "Use a \(ModelsFormat.context(ctx)) context (needs \(StatusFormat.memory(mib: needed)))"
        case .kvCache(let kv, let needed):
            "Use a \(kv) KV cache (needs \(StatusFormat.memory(mib: needed)))"
        case .smallerFile: "Pick a smaller file"
        case .closeApps: "Close other applications, then try again"
        case .unknown: nil
        }
    }
}

extension SessionProblem {
    /// The session banner, for the problems that have one (6.11).
    public var banner: ProblemBanner? {
        switch self {
        case .loadFailed(let model, _):
            ProblemBanner(
                ProblemWords.couldNotLoad(model), level: .error,
                buttons: [
                    ProblemButton(.runModel(ProblemWords.localID(model))),
                    ProblemButton(.openModels),
                ])
        case .offline(_, let host):
            ProblemBanner(
                ProblemWords.offline(host), level: .warning,
                buttons: [
                    ProblemButton(.continueTurn),
                    ProblemButton(.chooseModel, label: "Use a local model"),
                ])
        case .keyRejected(let provider, let status):
            ProblemBanner(
                ProblemWords.keyRejected(provider, status: status), level: .error,
                buttons: [ProblemButton(.openProviders)])
        case .llamaMissing:
            ProblemBanner(
                ProblemWords.llamaMissing, level: .warning,
                buttons: [ProblemButton(.howToInstall), ProblemButton(.locateServer)])
        case .contextFull:
            ProblemBanner(
                ProblemWords.contextFull, level: .warning, buttons: [ProblemButton(.compact)])
        case .folderMissing(let path):
            ProblemBanner(
                ProblemWords.folderMissing(path), level: .warning,
                buttons: [ProblemButton(.locateProject), ProblemButton(.removeProject)])
        case .noMemory, .modelStopped, .unknown:
            nil
        }
    }

    /// The error block at the end of the transcript, for the problems that have one (6.11).
    public var block: ProblemBlock? {
        switch self {
        case .loadFailed(let model, let logTail):
            let run = ProblemButton(.runModel(ProblemWords.localID(model)))
            return ProblemBlock(
                ProblemWords.couldNotLoad(model), log: logTail,
                buttons: [run, ProblemButton(.openModels), ProblemButton(.chooseModel)])
        case .noMemory(let model, let needed, let available, let remedies):
            let local = ProblemWords.localID(model)
            let rows = remedies.compactMap { remedy -> ProblemBlock.Row? in
                guard let text = ProblemWords.remedy(remedy) else { return nil }
                switch remedy {
                case .smallerFile:
                    return ProblemBlock.Row(text, button: ProblemButton(.openCatalog))
                case .closeApps:
                    return ProblemBlock.Row(text, button: ProblemButton(.runModel(local)))
                case .context(let ctx, _):
                    let change = ProblemAction.changeLocalModel(local, .ctx, .number(Double(ctx)))
                    return ProblemBlock.Row(text, button: ProblemButton(change))
                case .kvCache(let kv, _):
                    let change = ProblemAction.changeLocalModel(local, .kv, .string(kv))
                    return ProblemBlock.Row(text, button: ProblemButton(change))
                case .unknown: return ProblemBlock.Row(text)
                }
            }
            var block = ProblemBlock(
                ProblemWords.noMemory(model, neededMb: needed, availableMb: available),
                rows: rows)
            block.memory = ProblemBlock.Memory(neededMib: needed, availableMib: available)
            return block
        case .modelStopped(let model, let exitCode, let tokens, let secs):
            return ProblemBlock(
                ProblemWords.modelStopped(
                    exitCode: exitCode, rereadTokens: tokens, rereadSecs: secs),
                buttons: [
                    ProblemButton(
                        .runModel(ProblemWords.localID(model)), label: "Restart the model"),
                    ProblemButton(.openModels),
                ])
        case .offline, .keyRejected, .llamaMissing, .contextFull, .folderMissing, .unknown:
            return nil
        }
    }

    /// The composer is disabled while the project's folder is missing (6.11).
    public var disablesComposer: Bool {
        if case .folderMissing = self { return true }
        return false
    }
}
