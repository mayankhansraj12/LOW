import Foundation
import LowClient
import LowProtocol
import Observation

/// Who has each local model and who waits for it, from the host's `queue` events: sessions
/// on one local model take turns, so a session whose turn waits shows "Queued for <model>"
/// on its status line, behind the session that has the model (ui-spec 5.18), and one that
/// waits on its user while the model serves another says so (6.8). The same words as
/// `crates/low-view/src/app/models.rs`.
///
/// One per environment, as `SessionLink` is: the app's `ModelsModel` feeds it every event,
/// the sidebar tells it the sessions' titles, and each session's status line reads it.
@MainActor @Observable public final class LocalQueues {
    /// One model's line.
    public struct Queue: Hashable, Sendable {
        /// The session whose turn has the model.
        public var holder: SessionID?
        /// Sessions whose turns wait for it, first in line first.
        public var waiting: [SessionID]
        /// The session that had it last, now or before: its prompt is the one in the
        /// server's cache.
        public var cached: SessionID?

        public init(holder: SessionID? = nil, waiting: [SessionID] = [], cached: SessionID? = nil) {
            self.holder = holder
            self.waiting = waiting
            self.cached = cached
        }
    }

    /// By local model id.
    public private(set) var queues: [String: Queue] = [:]
    /// A session's title, from whoever lists sessions (the sidebar).
    @ObservationIgnored public var title: (@MainActor (SessionID) -> String?)?

    public init() {}

    private struct Key: Hashable {
        let info: ObjectIdentifier
    }

    private final class Entry {
        weak var queues: LocalQueues?
        init(_ queues: LocalQueues) { self.queues = queues }
    }

    private static var all: [Key: Entry] = [:]

    /// The queues of an environment, made when first asked for.
    public static func of(_ env: AppEnvironment) -> LocalQueues {
        let key = Key(info: ObjectIdentifier(env.info))
        if let q = all[key]?.queues { return q }
        all = all.filter { $0.value.queues != nil }
        let q = LocalQueues()
        all[key] = Entry(q)
        return q
    }

    public func apply(_ event: HostEvent) {
        guard case .app(.queue(let model, let holder, let waiting)) = event else { return }
        var q = queues[model] ?? Queue()
        if let holder { q.cached = holder }
        q.holder = holder
        q.waiting = waiting
        queues[model] = q
    }

    /// The local model id of `provider/model`, when it is a local one.
    public static func local(_ model: String) -> String? {
        guard model.hasPrefix("local/") else { return nil }
        let id = String(model.dropFirst("local/".count))
        return id.isEmpty ? nil : id
    }

    /// What the status line says of a session at its local model `model` (`local/<id>`):
    /// queued behind another session, or (`approval`: it waits for one) its model lent.
    /// `nil` when neither.
    public func activity(
        for session: SessionID, model: String, approval: Bool, meter: ContextMeter
    ) -> ChatActivity? {
        guard let id = Self.local(model), let q = queues[id] else { return nil }
        let behind = q.holder.flatMap { $0 == session ? nil : (title?($0) ?? nil) }
        if q.waiting.contains(session) {
            var reread: (tokens: Int, secs: Double)?
            if q.cached != session && meter.used > 0 {
                reread = (meter.used, meter.readTps > 0 ? meter.fullRereadSecs : 0)
            }
            return .queued(
                model: id, behind: behind.map { $0.isEmpty ? "New session" : $0 },
                rereadTokens: reread?.tokens, rereadSecs: reread?.secs)
        }
        if approval, let holder = q.holder, holder != session { return .approvalLent }
        return nil
    }

    /// Before sending, when the local model's cache holds another session's prompt: "This
    /// session is not in the model's cache: about 2.5 min to re-read 18K tokens." `nil` when
    /// it holds this session's, nothing is known, or the conversation is empty.
    public func cacheNote(for session: SessionID, model: String, meter: ContextMeter) -> String? {
        guard let id = Self.local(model), let q = queues[id] else { return nil }
        guard let other = q.holder ?? q.cached, other != session, meter.used > 0 else {
            return nil
        }
        let tokens = StatusFormat.tokens(meter.used)
        if meter.readTps > 0 && meter.fullRereadSecs > 0 {
            return "This session is not in the model's cache: about "
                + StatusFormat.estimate(meter.fullRereadSecs) + " to re-read \(tokens) tokens."
        }
        return "This session is not in the model's cache: it will re-read \(tokens) tokens."
    }
}
