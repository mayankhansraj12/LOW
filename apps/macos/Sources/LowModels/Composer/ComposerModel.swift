import Foundation
import LowClient
import LowProtocol
import Observation

/// The message being typed, and sending it. (Package S4 adds completion for `/`, `@` and
/// `!`, the queued-message chip and the mode, model and effort pickers.)
@MainActor @Observable public final class ComposerModel: SessionPart {
    public var draft = ""
    public private(set) var sending = false
    /// A turn is running: a message sent now waits for it.
    public private(set) var busy = false
    /// What the last `session.send` did, for the app to carry out (help, theme, ...).
    public private(set) var lastResult: SendResult?

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    /// Slash commands for completion and help.
    public var commands: [CommandInfo] { env.info.commands }

    public var canSend: Bool {
        !sending && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Send the draft; it is cleared once the host took it.
    @discardableResult
    public func send() async throws -> SendResult? {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !sending else { return nil }
        let result = try await send(text)
        draft = ""
        return result
    }

    @discardableResult
    public func send(_ text: String) async throws -> SendResult {
        sending = true
        defer { sending = false }
        let result = try await client.send(session, text: text)
        lastResult = result
        return result
    }

    /// Esc: stop the running turn.
    public func interrupt() async throws {
        try await client.op(session, .interrupt)
    }

    public func reset(_ state: SessionState) {
        busy = state.status.busy
    }

    public func apply(_ update: SessionUpdate) {
        if let status = update.status { busy = status.busy }
    }
}
