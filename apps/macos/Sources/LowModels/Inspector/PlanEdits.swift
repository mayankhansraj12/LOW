import Foundation
import LowProtocol

// The Plan tab (plan-frontier 5.2, ui-spec 6.1.5), the Swift twin of `low_view::app::plan`:
// the user's edits, which go to the engine whole as `Op.editTodos`, and what each row says
// about the steps that ran while its item was in progress.

/// What the user did to the plan: the step menu's Edit, Skip, Move up, Move down and
/// Remove, and "Add a step…". Items are named by their position in the list shown.
public enum PlanEdit: Hashable, Sendable {
    /// New words for an item; blank words leave it as it was.
    case edit(at: Int, text: String)
    /// Mark it done without doing it.
    case skip(at: Int)
    case moveUp(at: Int)
    case moveDown(at: Int)
    /// Take an item to another place (a drag): `to` is its position afterwards.
    case move(at: Int, to: Int)
    case remove(at: Int)
    /// A new pending item at the end (id 0: the engine numbers it).
    case add(text: String)
}

/// One row's facts beside its text: "0:41 · 6", "live · 2".
public struct PlanActivity: Hashable, Sendable {
    /// When it went in progress, while it is.
    public var started: Date?
    /// The time it was in progress, once it left.
    public var elapsedMs: Int?
    /// The tool calls that ran while it was in progress.
    public var actions: Int
    /// The transcript cell of its first call.
    public var cell: Int?

    public init(started: Date? = nil, elapsedMs: Int? = nil, actions: Int = 0, cell: Int? = nil) {
        self.started = started
        self.elapsedMs = elapsedMs
        self.actions = actions
        self.cell = cell
    }
}

public enum PlanEdits {
    /// "3 of 5": the items done, and all of them.
    public static func progress(_ todos: [Todo]) -> (done: Int, total: Int) {
        (todos.filter { $0.status == .done }.count, todos.count)
    }

    /// The list `edit` makes of `todos`, to send as `Op.editTodos`; nil when it changes
    /// nothing (a position out of range, an item already first or last, blank words).
    public static func apply(_ todos: [Todo], _ edit: PlanEdit) -> [Todo]? {
        var out = todos
        let n = out.count
        switch edit {
        case .edit(let at, let text):
            let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard out.indices.contains(at), !text.isEmpty, out[at].text != text else {
                return nil
            }
            out[at].text = text
        case .skip(let at):
            guard out.indices.contains(at), out[at].status != .done else { return nil }
            out[at].status = .done
        case .moveUp(let at):
            guard at > 0, at < n else { return nil }
            out.swapAt(at - 1, at)
        case .moveDown(let at):
            guard at >= 0, at + 1 < n else { return nil }
            out.swapAt(at, at + 1)
        case .move(let at, let to):
            guard out.indices.contains(at), out.indices.contains(to), at != to else {
                return nil
            }
            out.insert(out.remove(at: at), at: to)
        case .remove(let at):
            guard out.indices.contains(at) else { return nil }
            out.remove(at: at)
        case .add(let text):
            let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return nil }
            out.append(Todo(text: text, status: .pending))
        }
        return out
    }

    /// A row's facts: "0:41 · 6" once it left progress, "live · 2" while in it, "" when
    /// nothing is known.
    public static func facts(_ activity: PlanActivity?, status: TodoStatus) -> String {
        let calls = activity?.actions ?? 0
        if status == .inProgress { return calls > 0 ? "live \u{00b7} \(calls)" : "live" }
        guard let ms = activity?.elapsedMs else { return "" }
        let time = InspectorWords.elapsed(Double(ms / 1000))
        return calls > 0 ? "\(time) \u{00b7} \(calls)" : time
    }

    /// A row's facts in words, for assistive technology: "41 seconds, 6 actions".
    public static func spokenFacts(_ activity: PlanActivity?) -> String {
        guard let activity else { return "" }
        var parts: [String] = []
        if let ms = activity.elapsedMs {
            parts.append(InspectorWords.estimateSpoken(Double(ms) / 1000))
        }
        if activity.actions > 0 {
            parts.append(activity.actions == 1 ? "1 action" : "\(activity.actions) actions")
        }
        return parts.joined(separator: ", ")
    }
}
