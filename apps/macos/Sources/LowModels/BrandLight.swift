import LowProtocol

/// The mark's hole as the app's status light, in the sidebar's brand row (6.1.1, 5.9): a
/// ring at rest, filled `accent` while a session works, `warning` while one needs the
/// user, `error` after a failure not yet seen. Needing the user wins over a failure, and a
/// failure over work. The same rule as `low_view::brand::Light`.
public enum BrandLight: Hashable, Sendable {
    case rest
    /// This many sessions work (starting, running or queued for a local model).
    case working(Int)
    /// This many wait for an approval or an answer.
    case needsYou(Int)
    /// This many ended their last turn with an error the user has not seen.
    case failed(Int)

    public static func of(_ statuses: some Sequence<SessionStatus>) -> BrandLight {
        var (working, needs, failed) = (0, 0, 0)
        for status in statuses {
            switch status {
            case .needsApproval, .asked: needs += 1
            case .failed: failed += 1
            case .starting, .running, .queued: working += 1
            case .idle, .finished, .unknown: break
            }
        }
        if needs > 0 { return .needsYou(needs) }
        if failed > 0 { return .failed(failed) }
        if working > 0 { return .working(working) }
        return .rest
    }

    /// The brand row's accessible value (its name is "LOW", 8.3): "1 session needs you",
    /// "2 sessions working", "1 session failed"; `nil` at rest.
    public var words: String? {
        func sessions(_ n: Int) -> String { n == 1 ? "1 session" : "\(n) sessions" }
        switch self {
        case .rest: return nil
        case .working(let n): return "\(sessions(n)) working"
        case .needsYou(1): return "1 session needs you"
        case .needsYou(let n): return "\(sessions(n)) need you"
        case .failed(let n): return "\(sessions(n)) failed"
        }
    }
}

extension SidebarModel {
    /// The brand row's light, from every session the sidebar lists.
    public var brandLight: BrandLight { BrandLight.of(allSessions.map(\.status)) }
}
