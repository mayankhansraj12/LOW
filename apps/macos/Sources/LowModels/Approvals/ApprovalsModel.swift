import Foundation
import LowClient
import LowProtocol
import Observation

/// Approvals and questions waiting for the user, and answering them. (Package S4.)
@MainActor @Observable public final class ApprovalsModel: SessionPart {
    /// Oldest first.
    public private(set) var pending: [PendingView] = []

    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    public func decide(_ request: RequestID, _ decision: Decision) async throws {
        try await client.op(session, .approval(request: request, decision: decision))
    }

    public func answer(_ request: RequestID, _ text: String) async throws {
        try await client.op(session, .askAnswer(request: request, answer: text))
    }

    public func reset(_ state: SessionState) {
        pending = state.pending
    }

    public func apply(_ update: SessionUpdate) {
        if let pending = update.pending { self.pending = pending }
    }
}
