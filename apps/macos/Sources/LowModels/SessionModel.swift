import Foundation
import LowClient
import LowProtocol
import Observation

// Frozen after P0: the contracts between the model packages. Change them only through the
// lead (see docs/bridge-protocol.md, "Rule for change").

/// One part of a session's model: transcript, composer, approvals, status, inspector or
/// terminal. `SessionModel` creates every part with the same initialiser and hands each the
/// state after an attach and every update after that, in `seq` order without gaps.
@MainActor public protocol SessionPart: AnyObject {
    init(session: SessionID, client: any LowClient, env: AppEnvironment)
    /// Start over from a full state (after `session.attach`).
    func reset(_ state: SessionState)
    /// Fold in one update.
    func apply(_ update: SessionUpdate)
}

/// One app-level model (sidebar, jobs, notifications, ...). `AppModel` creates every part
/// with the same initialiser and hands each every host event, in order.
@MainActor public protocol AppPart: AnyObject {
    init(client: any LowClient, env: AppEnvironment)
    func apply(_ event: HostEvent)
}

public enum ViewMode: String, Codable, Sendable, CaseIterable {
    /// The native transcript.
    case rich
    /// The terminal interface, drawn by the host.
    case terminal
}

public enum AttachState: Equatable, Sendable {
    case detached
    case attaching
    case attached
    case failed(String)
}

/// One open session: its parts, and the `seq` bookkeeping that keeps them in step with the
/// host. Updates that skip a `seq` make it attach again; stale ones are dropped.
@MainActor @Observable public final class SessionModel {
    public let id: SessionID
    public let transcript: TranscriptModel
    public let composer: ComposerModel
    public let approvals: ApprovalsModel
    public let status: StatusModel
    public let inspector: InspectorModel
    public let terminal: TerminalModel
    public var viewMode: ViewMode = .rich
    public internal(set) var title: String?
    public private(set) var cwd = ""
    public private(set) var attachState: AttachState = .detached

    /// The `seq` of the last update applied.
    @ObservationIgnored public private(set) var seq = 0
    @ObservationIgnored private var window: Int
    /// Updates that arrived while an attach was in flight.
    @ObservationIgnored private var early: [SessionUpdate] = []
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(id: SessionID, client: any LowClient, env: AppEnvironment) {
        self.id = id
        self.client = client
        self.env = env
        window = env.info.window
        transcript = TranscriptModel(session: id, client: client, env: env)
        composer = ComposerModel(session: id, client: client, env: env)
        approvals = ApprovalsModel(session: id, client: client, env: env)
        status = StatusModel(session: id, client: client, env: env)
        inspector = InspectorModel(session: id, client: client, env: env)
        terminal = TerminalModel(session: id, client: client, env: env)
    }

    /// Every part, in the order updates reach them.
    public var parts: [any SessionPart] {
        [transcript, composer, approvals, status, inspector, terminal]
    }

    /// `session.attach`, then reset every part from the state it returns. The window
    /// defaults to what `hello` says (200 cells, 100 in low-memory mode).
    public func attach(window: Int? = nil) async throws {
        self.window = window ?? env.info.window
        attachState = .attaching
        early = []
        do {
            reset(try await client.attach(id, window: self.window))
        } catch {
            attachState = .failed("\(error)")
            throw error
        }
    }

    /// `session.detach`: updates stop, the session keeps running in the host.
    public func detach() async {
        attachState = .detached
        early = []
        try? await client.detach(id)
    }

    public func reset(_ state: SessionState) {
        seq = state.seq
        title = state.title
        cwd = state.cwd
        for part in parts { part.reset(state) }
        attachState = .attached
        let waiting = early.filter { $0.seq > state.seq }.sorted { $0.seq < $1.seq }
        early = []
        for update in waiting { apply(update) }
    }

    public func apply(_ update: SessionUpdate) {
        switch attachState {
        case .attaching:
            early.append(update)
            return
        case .detached, .failed:
            return
        case .attached:
            break
        }
        guard update.seq > seq else { return }
        let unknownPatch = update.cells.contains {
            if case .unknown = $0 { return true }
            return false
        }
        guard update.seq == seq + 1, !unknownPatch else {
            resync()
            return
        }
        seq = update.seq
        for part in parts { part.apply(update) }
    }

    public func apply(_ frame: TermFrame) {
        terminal.apply(frame)
    }

    /// A `seq` was skipped or a patch is unknown: attach again for the full state.
    private func resync() {
        guard attachState == .attached else { return }
        attachState = .attaching
        Task { try? await self.attach() }
    }
}
