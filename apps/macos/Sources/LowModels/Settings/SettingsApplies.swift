import Foundation

/// When a change of a row reaches a session (plan-tui-settings 2.8, `low_view`'s
/// `settings::Applies`). The host passes every change on to open sessions: a key of the
/// first kind applies at once, one of the second from a session's next context, so the prompt
/// cache is not broken in the middle of one. The words are the shared ones, which
/// `settings-terminal.json` lists.
public enum SettingApplies: String, CaseIterable, Hashable, Sendable {
    /// At once, also in an open session.
    case now
    /// From a session's next context: a compaction, /clear or a change of model.
    case nextContext = "next_context"
    /// To sessions opened afterwards.
    case newSessions = "new_sessions"
    /// The next time a local model loads.
    case nextLoad = "next_load"
    /// When LOW restarts.
    case restart
    /// In the LOW app.
    case app

    /// The words for it: "to sessions opened afterwards".
    public var words: String {
        switch self {
        case .now: "now"
        case .nextContext: "from a session's next context"
        case .newSessions: "to sessions opened afterwards"
        case .nextLoad: "the next time a model loads"
        case .restart: "when LOW restarts"
        case .app: "in the LOW app"
        }
    }

    /// The short form: "now", "next context", "new sessions", "next load", "restart",
    /// "the app".
    public var tag: String {
        switch self {
        case .now: "now"
        case .nextContext: "next context"
        case .newSessions: "new sessions"
        case .nextLoad: "next load"
        case .restart: "restart"
        case .app: "the app"
        }
    }

    /// The line an app's page shows under a group whose rows all apply alike, when that is
    /// not at once: "A change applies to sessions opened afterwards." (`Applies::note`).
    public var note: String? {
        switch self {
        case .now, .app: nil
        case .nextContext: "A change applies from a session's next context."
        case .newSessions: "A change applies to sessions opened afterwards."
        case .nextLoad: "A change applies the next time a model loads."
        case .restart: "A change takes effect when LOW restarts."
        }
    }

    /// The note of a group of rows: their `note` when they all apply alike, else none.
    public static func note(_ rows: [SettingRow]) -> String? {
        guard let first = rows.first?.applies, rows.allSatisfy({ $0.applies == first }) else {
            return nil
        }
        return first.note
    }
}
