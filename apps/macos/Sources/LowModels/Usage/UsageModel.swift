import Foundation
import LowClient
import LowProtocol
import Observation

/// The Usage screen's model (ui-spec 6.13): the range, filters and grouping it asks
/// `usage.summary` with, and what came back. A seam: the MAC lane builds the page and its
/// reducer here; until then the route shows an empty page.
@MainActor @Observable
public final class UsageModel {
    /// What `/usage` or the palette asked for: `day`, `week`, `month`, `year`, `all`, or
    /// `session` (`session` then names it).
    public var range: UsageRange = .week
    /// The session whose drill-down is open, if any.
    public var session: SessionID?
    /// The last summary, once one came.
    public var summary: UsageSummary?

    @ObservationIgnored let client: any LowClient

    public init(client: any LowClient) {
        self.client = client
    }

    /// Open on `arg`, as `session.send` handed it back (`week` when empty or unknown);
    /// `session` opens the drill-down of `current`.
    public func open(_ arg: String?, current: SessionID?) {
        if arg == "session" {
            session = current
            return
        }
        session = nil
        range = arg.flatMap(UsageRange.init(rawValue:)) ?? .week
    }
}
