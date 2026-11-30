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

/// One row's facts beside its text: "0:41 · 6", "live · 2", and what its steps did.
public struct PlanActivity: Hashable, Sendable {
    /// When it went in progress, while it is.
    public var started: Date?
    /// The time it was in progress, once it left.
    public var elapsedMs: Int?
    /// The tool calls that ran while it was in progress.
    public var actions: Int
    /// The transcript cell of its first call.
    public var cell: Int?
    /// Its tool calls, in order: what a click on the row lists (D2-07).
    public var calls: [PlanCall]

    public init(
        started: Date? = nil, elapsedMs: Int? = nil, actions: Int = 0, cell: Int? = nil,
        calls: [PlanCall] = []
    ) {
        self.started = started
        self.elapsedMs = elapsedMs
        self.actions = actions
        self.cell = cell
        self.calls = calls
    }
}

/// A tool call of a plan step, as the Plan tab lists it: its transcript cell and its title.
public struct PlanCall: Hashable, Sendable {
    public var cell: Int
    /// The tool's title (`edit tests/parser.rs`).
    public var title: String
    /// A command's label (`bash`'s `description`).
    public var label: String?

    public init(cell: Int, title: String, label: String? = nil) {
        self.cell = cell
        self.title = title
        self.label = label
    }

    /// The call of a tool cell.
    public init(_ cell: Cell) {
        self.init(
            cell: cell.index, title: cell.title.isEmpty ? (cell.summary?.title ?? "") : cell.title,
            label: cell.label)
    }
}

/// One line of what a step did, under its row ("edit  tests/parser.rs"), the twin of
/// `low_view::app::plan::ActivityRow`: a click scrolls the transcript there.
public struct PlanStepRow: Hashable, Sendable, Identifiable {
    /// The tool's verb, in `code_small` ("edit", "read", "bash").
    public var verb: String
    /// What it acted on ("tests/parser.rs").
    public var argument: String
    /// The transcript cell.
    public var cell: Int

    public var id: Int { cell }
}

public enum PlanEdits {
    /// The live step shows its last this many trace rows (`low_view::app::plan::LIVE_ROWS`).
    public static let liveRows = 3

    /// A step's activity as rows (`low_view::app::plan::activity`): each of its tool calls,
    /// in order.
    public static func rows(_ activity: PlanActivity?) -> [PlanStepRow] {
        (activity?.calls ?? []).map { call in
            let (verb, argument) = ToolStep.verbAndArgument(call.title)
            return PlanStepRow(verb: verb, argument: argument, cell: call.cell)
        }
    }

    /// The live step's last `liveRows` rows (`live_rows`).
    public static func liveRows(_ activity: PlanActivity?) -> [PlanStepRow] {
        Array(rows(activity).suffix(liveRows))
    }

    /// A step's one-line summary under its title ("Explored 2 files, 1 search"), from its
    /// calls as a step's title is (`activity_summary`); `nil` before it has any.
    public static func summary(_ activity: PlanActivity?) -> String? {
        guard let calls = activity?.calls, !calls.isEmpty else { return nil }
        let cells = calls.map { StepCell(kind: .tool, title: $0.title, label: $0.label) }
        return TranscriptSteps.callsTitle(cells, calls: Array(cells.indices))
    }

    /// What the transcript says each to-do did, by its id (`low_view::app::plan::rows`), for
    /// a session shown again: each `todo` call's output marks the item it put in progress
    /// (`[~] text`), and the tool calls and reasoning after it, up to the next `todo` call,
    /// are that item's. Times are the calls' and the reasoning's own.
    public static func activity(_ todos: [Todo], cells: [Cell]) -> [Int: PlanActivity] {
        var out: [Int: PlanActivity] = [:]
        var current: Int?
        for c in cells {
            let ms: Int
            switch c.kind {
            case .tool where ToolStep.verbAndArgument(c.title).verb == "todo":
                current = inProgress(c.text).flatMap { text in
                    todos.first { $0.text == text && $0.id != 0 }?.id
                }
                continue
            case .tool: ms = c.summary?.elapsedMs ?? 0
            case .thinking: ms = c.elapsedMs ?? 0
            default: continue
            }
            guard let id = current else { continue }
            var a = out[id] ?? PlanActivity()
            if c.kind == .tool {
                a.actions += 1
                a.calls.append(PlanCall(c))
            }
            a.elapsedMs = (a.elapsedMs ?? 0) + ms
            if a.cell == nil { a.cell = c.index }
            out[id] = a
        }
        return out
    }

    /// The item a `todo` call's output puts in progress: its `[~] text` line.
    public static func inProgress(_ output: String) -> String? {
        for line in output.split(separator: "\n") {
            let t = line.drop { $0 == " " || $0 == "\t" }
            if t.hasPrefix("[~] ") {
                return t.dropFirst(4).trimmingCharacters(in: .whitespaces)
            }
        }
        return nil
    }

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
