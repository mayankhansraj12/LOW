import Foundation
import LowClient
import LowProtocol
import Observation

/// A session's sub-agents (plan-parallel-agents 3.5, 4.3): their nodes by `task` call, the
/// steps known of each, what the user opened and selected in the Agents tab, and
/// `session.agent` for a finished one whose steps are not here. It follows `agents` and
/// `agent_steps` from the session's updates.
///
/// Seam (PA-S): an empty part, so the session, the window and the inspector can name it;
/// PA-MACM gives it its state.
@MainActor @Observable public final class AgentsModel: SessionPart {
    @ObservationIgnored private let session: SessionID
    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(session: SessionID, client: any LowClient, env: AppEnvironment) {
        self.session = session
        self.client = client
        self.env = env
    }

    /// The session has had a sub-agent: its inspector has the Agents tab.
    public var hasAgents: Bool { false }

    public func reset(_ state: SessionState) {}

    public func apply(_ update: SessionUpdate) {}
}
