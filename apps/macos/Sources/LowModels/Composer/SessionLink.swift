import Foundation
import LowProtocol

/// The parts of one session that look at each other. The status line shows the composer's
/// hint ("Enter saves this line to LOW.md"), and an approval card takes focus when it
/// arrives only if the composer is empty. `SessionModel` creates every part with the same
/// session and environment and does not hand one part to another, so they meet here: each
/// part registers itself in the link of its session and environment, and holds the link.
/// The link holds the parts weakly, so it lives exactly as long as one of them does.
@MainActor final class SessionLink {
    weak var composer: ComposerModel?
    weak var approvals: ApprovalsModel?
    weak var status: StatusModel?
    weak var transcript: TranscriptModel?
    weak var agents: AgentsModel?

    private struct Key: Hashable {
        let session: SessionID
        /// The environment's `HostInfo`: one per app, one per test.
        let info: ObjectIdentifier
    }

    private final class Entry {
        weak var link: SessionLink?
        init(_ link: SessionLink) { self.link = link }
    }

    private static var links: [Key: Entry] = [:]

    /// The link of a session in an environment, made when its first part asks.
    static func of(_ session: SessionID, env: AppEnvironment) -> SessionLink {
        let key = Key(session: session, info: ObjectIdentifier(env.info))
        if let link = links[key]?.link { return link }
        links = links.filter { $0.value.link != nil }
        let link = SessionLink()
        links[key] = Entry(link)
        return link
    }
}
