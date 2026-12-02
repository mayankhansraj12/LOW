import Foundation
import LowProtocol

// The words of a session row in the sidebar (ui-spec 5.9, 5.13 and 7.9): its state, its
// second line and the time of its last activity. Pure functions, so the sidebar, the
// header and the tests say the same thing. The relative time mirrors
// `low_view::format::relative`.

/// The nine states of a session as the sidebar draws them (5.9). The raw values are the
/// names of `[status]` in the token file, as LowUI's `StatusKind` has them.
public enum RowState: String, CaseIterable, Hashable, Sendable {
    case idle
    case starting
    case running
    case needsApproval = "needs_approval"
    case asked
    case failed
    case finished
    /// Waiting for a local model another session is using (11.4, D2). The host does not
    /// send it yet: such a session reports `running`, and its row says "Working".
    case queued
    /// The engine process is down.
    case disconnected

    /// The state of a session from its status, or `disconnected` while the host is down. A
    /// status this app does not know reads as idle.
    public init(_ status: SessionStatus, connected: Bool = true) {
        guard connected else {
            self = .disconnected
            return
        }
        self = RowState(rawValue: status.rawValue) ?? .idle
    }

    /// The word: what the second line starts with and what a screen reader says.
    public var word: String {
        switch self {
        case .idle: "Idle"
        case .starting: "Starting"
        case .running: "Working"
        case .needsApproval: "Needs approval"
        case .asked: "Asked a question"
        case .failed: "Failed"
        case .finished: "Finished"
        case .queued: "Queued"
        case .disconnected: "Disconnected"
        }
    }

    /// The session waits for the user: an approval or a question.
    public var needsUser: Bool { self == .needsApproval || self == .asked }
}

public enum RowText {
    /// The joint between the parts of a line: " · ".
    public static let dot = " \u{00B7} "

    /// A model as rows name it: without its provider ("local/granite-4.2-3b" reads
    /// "granite-4.2-3b").
    public static func modelName(_ model: String) -> String {
        ModelRef(model)?.model ?? model
    }

    /// "1 turn", "4 turns".
    public static func turns(_ count: Int) -> String {
        count == 1 ? "1 turn" : "\(count) turns"
    }

    /// The second line of a session row for its state (the table of 5.13). `detail` is the
    /// host's few words for the state (11.4, D1): the phase of a running turn, the title of
    /// the request that waits, the error's first line, "6 files changed". The model is not
    /// named (plan-frontier 4.3): it is in the row's tooltip, the header's picker and the
    /// inspector; `model` is kept so callers need not change.
    public static func secondLine(
        state: RowState, detail: String?, model _: String, turns: Int
    ) -> String {
        let detail = detail.flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 }
        switch state {
        case .idle:
            return RowText.turns(turns)
        case .running:
            // The phase takes the word's place: "Reading 4.1K of 8.1K".
            return detail ?? state.word
        case .needsApproval, .failed, .finished:
            return detail.map { state.word + dot + $0 } ?? state.word
        case .starting, .asked, .queued, .disconnected:
            return state.word
        }
    }

    /// A session's live sub-agents as its row's value says them (plan-parallel-agents
    /// 4.6): "3 sub-agents working", "1 sub-agent working"; `nil` for none.
    public static func agents(_ live: Int) -> String? {
        live > 0 ? AgentWordsText.working(live) : nil
    }

    /// When something last happened, as the sidebar says it (5.13, 7.9): "now", "2m",
    /// "18m", "2h", "1d", "3d", then from a week the date, "12 Nov", with the year when it
    /// is not this year's. Times are Unix seconds; `utcOffset` (seconds east of UTC) puts
    /// the date in the user's own day. The same as `low_view::format::relative`.
    public static func relative(now: Int, then: Int, utcOffset: Int = 0) -> String {
        let ago = now - then
        switch ago {
        case ..<60: return "now"
        case 60..<3600: return "\(ago / 60)m"
        case 3600..<86_400: return "\(ago / 3600)h"
        case 86_400..<604_800: return "\(ago / 86_400)d"
        default:
            let date = civil(then + utcOffset)
            let today = civil(now + utcOffset)
            let text = "\(date.day) \(months[date.month - 1])"
            return date.year == today.year ? text : "\(text) \(date.year)"
        }
    }

    /// The user's offset from UTC, in seconds, at a moment.
    public static func utcOffset(at date: Date, in zone: TimeZone = .current) -> Int {
        zone.secondsFromGMT(for: date)
    }

    private static let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]

    /// The calendar date of a Unix time (days from civil, as low-view computes it).
    static func civil(_ unix: Int) -> (year: Int, month: Int, day: Int) {
        let z = floorDiv(unix, 86_400) + 719_468
        let era = floorDiv(z, 146_097)
        let doe = z - era * 146_097
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
        let mp = (5 * doy + 2) / 153
        let day = doy - (153 * mp + 2) / 5 + 1
        let month = mp < 10 ? mp + 3 : mp - 9
        let year = yoe + era * 400 + (month <= 2 ? 1 : 0)
        return (year, month, day)
    }

    private static func floorDiv(_ a: Int, _ b: Int) -> Int {
        let q = a / b
        return (a % b != 0 && (a < 0) != (b < 0)) ? q - 1 : q
    }
}
