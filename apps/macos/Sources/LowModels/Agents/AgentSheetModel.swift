import Foundation
import LowClient
import LowProtocol
import Observation

/// The sub-agent sheet (ui-spec 6.18; the plan for seamless history, 5.4): one sub-agent
/// of a session, its transcript as a guest `TranscriptModel` made for the sub-agent's own
/// session id (`session.agent_attach`), the calls of its turn for ‹ ›, and where it is.
/// `AppModel.agentSheet` holds the one that is open.
///
/// Seam (B-S): an empty shell, so the app model and the views can name it; B-MACM gives it
/// its state (attaching, the `seq` bookkeeping, the phases, closing).
@MainActor @Observable public final class AgentSheetModel {
    /// Where the sheet is (6.18's states).
    public enum Phase: Equatable, Sendable {
        /// Asked for; the head shows the node, the body its skeleton after 150 ms.
        case opening
        /// Waiting for a slot: it attaches by itself when the node starts.
        case queued
        /// It was never started.
        case notStarted
        /// Its engine runs: its updates stream into `transcript`.
        case live
        /// It ended, while open or before: its whole conversation.
        case ended
        /// Its log is gone.
        case missing
    }

    /// The session whose sub-agent it shows.
    public let parent: SessionID
    /// The sub-agent: the parent's `task` call.
    public private(set) var call: String
    /// The calls of the sub-agents of its turn, in order ("2 of 3", `[` and `]`).
    public private(set) var calls: [String] = []
    public private(set) var phase: Phase = .opening
    /// Its transcript, a guest (`TranscriptModel.isGuest`), once it has a session.
    public private(set) var transcript: TranscriptModel?

    @ObservationIgnored let client: any LowClient
    @ObservationIgnored let env: AppEnvironment

    public init(parent: SessionID, call: String, client: any LowClient, env: AppEnvironment) {
        self.parent = parent
        self.call = call
        self.client = client
        self.env = env
    }
}
