import Foundation
import LowClient
import LowProtocol

/// Allow everything (ui-spec 6.15): the confirmation asked the first time in a project,
/// and Settings › Permissions' "Forget confirmations". Seam S1 gives the flow; lane MAC
/// draws the dialog and the indication.
///
/// `choose(session:project:)` asks the host what the dialog would say
/// (`permissions.allow_all_info`). A confirmed project switches at once; otherwise
/// `asking` holds the dialog until `confirm()` (which records the confirmation with
/// `permissions.ack_allow_all`, then sends `set_mode allow-all`) or `cancel()` (the default,
/// also Esc; the scrim does not close it).
@MainActor @Observable public final class AllowAllModel {
    /// The dialog: the session, its project and what the host said.
    public struct Asking: Equatable, Sendable {
        public var session: SessionID
        public var project: ProjectID
        public var info: AllowAllInfo
    }

    public private(set) var asking: Asking?
    /// The dialog's "Allow everything" is being written.
    public private(set) var confirming = false
    /// "Forget confirmations" is under way.
    public private(set) var forgetting = false

    @ObservationIgnored private let client: any LowClient

    public init(client: any LowClient) {
        self.client = client
    }

    /// Allow everything was chosen for `session` (mode picker, palette, `/mode allow-all`).
    public func choose(session: SessionID, project: ProjectID) async throws {
        let info = try await client.allowAllInfo(project: project)
        if info.acked {
            try await client.op(session, .setMode(.allowAll))
        } else {
            asking = Asking(session: session, project: project, info: info)
        }
    }

    /// The dialog's "Allow everything".
    public func confirm() async throws {
        guard let ask = asking, !confirming else { return }
        confirming = true
        defer { confirming = false }
        try await client.ackAllowAll(project: ask.project)
        asking = nil
        try await client.op(ask.session, .setMode(.allowAll))
    }

    /// The dialog's Cancel, also Esc.
    public func cancel() {
        guard !confirming else { return }
        asking = nil
    }

    /// Settings › Permissions › "Forget confirmations".
    public func forget() async throws {
        guard !forgetting else { return }
        forgetting = true
        defer { forgetting = false }
        try await client.forgetAcks()
    }
}
