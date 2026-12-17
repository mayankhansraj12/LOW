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

/// The words of the Allow everything dialog (6.15), from what the host said.
public enum AllowAllWords {
    /// "Allow everything in api-server?"
    public static func title(project: String) -> String {
        project.isEmpty ? "Allow everything?" : "Allow everything in \(project)?"
    }

    public static let message =
        "LOW will edit files and run commands in this session without asking."

    /// The sandbox line for the session it is chosen in: its own sandbox (`sandbox`, as
    /// the host says), never the one Settings has now; from a host that does not say, what
    /// `info` says of Settings. A shield line, or the warning strip with "Turn on the
    /// sandbox".
    public static func sandbox(
        _ info: AllowAllInfo, session sandbox: SessionSandbox?
    ) -> SessionSandboxWords.AllowAllLine {
        SessionSandboxWords.allowAllLine(info, sandbox: sandbox)
    }

    /// What still asks: the cannot-be-undone set, and the user's `ask` rules.
    public static func stillAsked(_ info: AllowAllInfo) -> String {
        let n = info.askRules.count
        let rules =
            n == 0 ? "" : n == 1 ? "; your \"ask first\" rule" : "; your \(n) \"ask first\" rules"
        return "Still asked: erasing a disk or your home folder\(rules)."
    }

    /// What is still blocked: keys and credentials, and the user's `deny` rules.
    public static func stillBlocked(_ info: AllowAllInfo) -> String {
        info.denyRules.isEmpty
            ? "Still blocked: keys and credentials."
            : "Still blocked: keys and credentials; your deny rules."
    }

    public static let lasts =
        "It lasts until you change the mode or this session closes. It is never a default."
    public static let turnOnSandbox = "Turn on the sandbox"
}
