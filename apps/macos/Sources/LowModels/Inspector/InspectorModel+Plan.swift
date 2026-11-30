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

    /// The transcript can be scrolled to a step's calls.
    public var showsCells: Bool { onShowCell != nil }

    /// A click on one of a step's activity rows: the transcript scrolls to that call.
    public func showCell(_ cell: Int) {
        onShowCell?(cell)
    }

    /// What a step did, a row a call (D2-07): all of them for a step that ran, opened.
    public func stepRows(_ todo: Todo) -> [PlanStepRow] {
        todo.id == 0 ? [] : PlanEdits.rows(planActivity[todo.id])
    }

    /// The live step's last three calls.
    public func liveRows(_ todo: Todo) -> [PlanStepRow] {
        todo.id == 0 ? [] : PlanEdits.liveRows(planActivity[todo.id])
    }

    /// A step's one line under its title, "Explored 2 files, 1 search".
    public func stepSummary(_ todo: Todo) -> String? {
        todo.id == 0 ? nil : PlanEdits.summary(planActivity[todo.id])
    }

    /// The head of the tab (D2-07): the step's place, "Step 4 of 5" (or "All 5 steps
    /// done"), and the progress, "3 done".
    public var planHead: (place: String, progress: String) {
        guard let shelf = PlanShelf.of(todos) else { return ("", "") }
        return (shelf.place.isEmpty ? shelf.text : shelf.place, shelf.progress)
    }

    /// The share of the plan done, and of the step in progress, for the head's bar: done
    /// in ink, the live step in accent.
    public var planShares: (done: Double, live: Double) {
        guard !todos.isEmpty else { return (0, 0) }
        let n = Double(todos.count)
        let live = todos.contains { $0.status == .inProgress } ? 1.0 : 0
        return (Double(doneCount) / n, live / n)
    }

    /// A session shown again: what the transcript says each step did, for the steps this
    /// window did not see run.
    func rebuildPlan(_ state: SessionState) {
        let found = PlanEdits.activity(state.todos, cells: state.cells)
        for (id, activity) in found where planActivity[id] == nil {
            planActivity[id] = activity
        }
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
            for case .put(let cell) in update.cells
            where cell.kind == .tool && calls.contains(cell.index) {
                activity.calls.append(PlanCall(cell))
            }
            planActivity[live] = activity
        }
        // A call's title can come after its first put (it streams): keep the latest.
        for case .put(let cell) in update.cells
        where cell.kind == .tool && !calls.contains(cell.index) {
            for (id, var activity) in planActivity {
                guard let at = activity.calls.firstIndex(where: { $0.cell == cell.index })
                else { continue }
                let call = PlanCall(cell)
                if activity.calls[at] != call {
                    activity.calls[at] = call
                    planActivity[id] = activity
                }
                break
            }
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
