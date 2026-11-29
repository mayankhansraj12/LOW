import Foundation
import LowClient
import LowProtocol

/// The Plan tab's actions (plan-frontier 5.2): the user's edits, sent whole as
/// `edit_todos`, and what each row knows of the steps that ran while its item was in
/// progress.
extension InspectorModel {
    /// The heading's count: "3 of 5".
    public var planCount: String {
        let (done, total) = PlanEdits.progress(todos)
        return "\(done) of \(total)"
    }

    /// A to-do's facts beside its text: "0:41 · 6", "live · 2".
    public func facts(_ todo: Todo) -> String {
        PlanEdits.facts(todo.id == 0 ? nil : planActivity[todo.id], status: todo.status)
    }

    /// The transcript cell a click on the row scrolls to, when it is known and the
    /// transcript can be scrolled.
    public func cell(of todo: Todo) -> Int? {
        guard onShowCell != nil, todo.id != 0 else { return nil }
        return planActivity[todo.id]?.cell
    }

    /// A click on a row: the transcript scrolls to its item's first step.
    public func showStep(_ todo: Todo) {
        guard let cell = cell(of: todo) else { return }
        onShowCell?(cell)
    }

    /// Whether an edit would change anything (the step menu greys out what would not).
    public func canEdit(_ edit: PlanEdit) -> Bool {
        PlanEdits.apply(todos, edit) != nil
    }

    /// An edit of the plan: the list it makes is shown at once and sent whole as
    /// `edit_todos`; the engine numbers new items, answers with the list and tells the
    /// model. During a turn it applies at the next step boundary.
    public func editPlan(_ edit: PlanEdit) async {
        guard let new = PlanEdits.apply(todos, edit) else { return }
        let before = todos
        todos = new
        do {
            try await client.op(session, .editTodos(new))
        } catch {
            if todos == new { todos = before }
        }
    }

    /// "Ask LOW to revise the plan…": the words in the composer, for the user to finish.
    public func askToRevisePlan() {
        onComment?(InspectorModel.reviseWords)
    }

    /// What "Ask LOW to revise the plan…" puts into the composer.
    public static let reviseWords = "Please revise the plan:"

    /// Count the tool calls of an update against the item in progress, and time each item
    /// from when it went in progress to when it left. Only what this window saw is known.
    func followPlan(_ update: SessionUpdate) {
        let live = todos.first { $0.status == .inProgress && $0.id != 0 }?.id
        var calls: [Int] = []
        for case .put(let cell) in update.cells where cell.kind == .tool {
            if cell.index > lastToolCell {
                calls.append(cell.index)
                lastToolCell = cell.index
            }
        }
        if let live, !calls.isEmpty {
            var activity = planActivity[live] ?? PlanActivity(started: env.clock.now())
            activity.actions += calls.count
            if activity.cell == nil { activity.cell = calls.first }
            planActivity[live] = activity
        }
        guard let next = update.todos else { return }
        let now = env.clock.now()
        let wasLive = Set(todos.filter { $0.status == .inProgress }.map(\.id))
        for todo in next where todo.id != 0 {
            let isLive = todo.status == .inProgress
            if isLive, !wasLive.contains(todo.id) {
                var activity = planActivity[todo.id] ?? PlanActivity()
                activity.started = now
                activity.elapsedMs = nil
                planActivity[todo.id] = activity
            } else if !isLive, wasLive.contains(todo.id) {
                var activity = planActivity[todo.id] ?? PlanActivity()
                if let started = activity.started {
                    activity.elapsedMs = max(0, Int(now.timeIntervalSince(started) * 1000))
                }
                activity.started = nil
                planActivity[todo.id] = activity
            }
        }
        // Items the list no longer has.
        let ids = Set(next.map(\.id))
        let left = planActivity.keys.filter { !ids.contains($0) }
        for id in left { planActivity[id] = nil }
    }
}
