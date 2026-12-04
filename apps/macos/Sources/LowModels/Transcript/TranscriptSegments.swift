import Foundation
import LowProtocol

/// The transcript's rows, a turn at a time (plan-seamless-transcript 3.3).
///
/// `TranscriptSteps.steps` closes what it gathers and flushes at every user message, so the
/// rows of one turn depend only on that turn's cells, the requests that wait, the
/// sub-agents' nodes, whether a user message follows it, and for the last turn whether the
/// session is busy. The cells held are cut into segments: the cells before the first user
/// message held, then one per user message. A change marks the segments it touches (a
/// patch its cell's, an append the last, a truncate the one it cuts, a page the ones it
/// adds and the one it joins, a change of "Tool steps" all of them), and only marked
/// segments are grouped again. The other "Tool steps" modes (`TranscriptGrouping.rows`)
/// use the same segments.
@MainActor struct TranscriptSegments {
    struct Segment {
        /// The index of its first cell: the first cell held, or a user message.
        var start: Int
        /// One past the index of its last cell.
        var end: Int
        var rows: [TranscriptRow] = []
        /// The ids of its step rows whose row above, and whose row below, is a step too. A
        /// user message's row begins every segment but the first, so the trace rail never
        /// joins rows of two segments.
        var fromAbove: [Int] = []
        var toBelow: [Int] = []
        /// Its last assistant cell: the reply's end once the turn has finished.
        var lastAssistant: Int?
        /// It holds a cell that streams: the requests that wait decide its tools' states.
        var streaming = false
        /// It was grouped as the last segment (with `busy`, no user message after it).
        var groupedAsLast = false
        /// It must be grouped again.
        var marked = true

        init(start: Int, end: Int) {
            self.start = start
            self.end = end
        }
    }

    /// What grouping reads besides the cells.
    struct Context {
        /// A `task` cell's sub-agent's call, by the cell's index.
        var calls: [Int: String]
        /// The sub-agents' nodes, by call.
        var agents: [String: AgentView]
        var pending: [PendingView]
        var busy: Bool
        var mode: ToolStepsMode
    }

    /// What one `regroup` changed, for the model to put in its observed properties.
    struct Changes {
        /// The first segment whose rows the model's `rows` no longer holds as they are, and
        /// where its rows start in `rows`: everything from there is replaced.
        var rowsFrom: (segment: Int, row: Int)?
        /// Rail ids to take out of the model's sets, then ids to put in.
        var railsOut: (above: [Int], below: [Int]) = ([], [])
        var railsIn: (above: [Int], below: [Int]) = ([], [])
        /// A reply's end may have changed.
        var ends = false
    }

    private(set) var segments: [Segment] = []
    /// Segments grouped since the transcript was made (tests count them).
    private(set) var grouped = 0
    /// The boundaries must be found again from the cells' kinds.
    private var stale = true
    /// Something is marked, or the segments changed: `regroup` has work to do.
    private var pending = true
    /// The first segment whose rows `rows` does not hold as they are now.
    private var changedFrom: Int?
    /// Rails of segments taken away or grouped again since the last `regroup`, and the
    /// rails of those grouped again.
    private var railsOut: (above: [Int], below: [Int]) = ([], [])
    private var railsIn: (above: [Int], below: [Int]) = ([], [])
    private var endsChanged = false

    init() {}

    // MARK: Changes to the cells

    /// Every boundary is found again and every segment grouped (a full state).
    mutating func reset() {
        for s in segments { dropRails(of: s) }
        segments = []
        stale = true
        pending = true
        changedFrom = 0
        endsChanged = true
    }

    /// The cells changed in a way the segments cannot follow by themselves (a page, a
    /// user message that became another kind): the boundaries are found again from the
    /// kinds, and the segments whose cells kept their place keep their rows.
    mutating func restructure() {
        stale = true
        pending = true
    }

    /// A cell was put at the end.
    mutating func appended(_ index: Int, kind: CellKind) {
        guard !stale else { return }
        if kind == .user || segments.isEmpty {
            segments.append(Segment(start: index, end: index + 1))
            changed(from: segments.count - 1)
            endsChanged = true
        } else {
            segments[segments.count - 1].end = index + 1
            mark(segment: segments.count - 1)
        }
    }

    /// Cells from `n` on were dropped (a rewind).
    mutating func truncated(to n: Int) {
        guard !stale else { return }
        while let last = segments.last, last.start >= n {
            dropRails(of: last)
            segments.removeLast()
            changed(from: segments.count)
            endsChanged = true
        }
        if let k = segments.indices.last, segments[k].end > n {
            segments[k].end = n
            mark(segment: k)
        }
    }

    /// Cells before `first` were dropped (a session left at its end).
    mutating func cut(before first: Int) {
        guard !stale else { return }
        var drop = 0
        while drop < segments.count, segments[drop].end <= first { drop += 1 }
        for s in segments.prefix(drop) { dropRails(of: s) }
        segments.removeFirst(drop)
        if !segments.isEmpty, segments[0].start < first {
            segments[0].start = first
            segments[0].marked = true
        }
        changed(from: 0)
        endsChanged = true
    }

    // A mark made while the boundaries are stale still lands: `resegment` keeps a marked
    // segment marked, and a segment whose cells changed is new, so marked anyway.

    /// The segment that holds cell `index` must be grouped again.
    mutating func mark(cell index: Int) {
        guard let k = segment(holding: index) else { return }
        mark(segment: k)
    }

    /// The last segment must be grouped again, and the reply ends counted (`busy` changed).
    mutating func markLast() {
        endsChanged = true
        pending = true
        guard !segments.isEmpty else { return }
        mark(segment: segments.count - 1)
    }

    /// The segments that hold a cell that streams (the requests that wait changed).
    mutating func markStreaming() {
        for k in segments.indices where segments[k].streaming { mark(segment: k) }
    }

    mutating func markAll() {
        for k in segments.indices { mark(segment: k) }
    }

    private mutating func mark(segment k: Int) {
        segments[k].marked = true
        pending = true
    }

    private mutating func changed(from k: Int) {
        changedFrom = min(changedFrom ?? k, k)
        pending = true
    }

    private mutating func dropRails(of s: Segment) {
        railsOut.above += s.fromAbove
        railsOut.below += s.toBelow
    }

    // MARK: Finding

    /// The segment whose cells include `index`: by binary search on the starts.
    func segment(holding index: Int) -> Int? {
        var lo = 0
        var hi = segments.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if segments[mid].start <= index { lo = mid + 1 } else { hi = mid }
        }
        let k = lo - 1
        guard k >= 0, index < segments[k].end else { return nil }
        return k
    }

    /// The row of the segment that holds cell `index` that draws it.
    func row(holding index: Int) -> TranscriptRow? {
        guard let k = segment(holding: index) else { return nil }
        return segments[k].rows.first { $0.draws(index) }
    }

    // MARK: Grouping

    /// Group the marked segments again, and say what changed. `cells` are the cells held,
    /// the first numbered `first`.
    mutating func regroup(_ cells: [CellModel], first: Int, context: Context) -> Changes {
        guard pending else { return Changes() }
        pending = false
        if stale { resegment(cells, first: first) }
        let count = segments.count
        for k in segments.indices {
            let last = k == count - 1
            guard segments[k].marked || segments[k].groupedAsLast != last else { continue }
            let old = segments[k]
            let fresh = group(old, last: last, cells: cells, first: first, context: context)
            grouped += 1
            if fresh.rows != old.rows { changedFrom = min(changedFrom ?? k, k) }
            if fresh.fromAbove != old.fromAbove || fresh.toBelow != old.toBelow {
                railsOut.above += old.fromAbove
                railsOut.below += old.toBelow
                railsIn.above += fresh.fromAbove
                railsIn.below += fresh.toBelow
            }
            if fresh.lastAssistant != old.lastAssistant || old.groupedAsLast != last {
                endsChanged = true
            }
            segments[k] = fresh
        }
        var out = Changes()
        if let from = changedFrom {
            let row = segments.prefix(from).reduce(0) { $0 + $1.rows.count }
            out.rowsFrom = (from, row)
        }
        out.railsOut = railsOut
        out.railsIn = railsIn
        out.ends = endsChanged
        changedFrom = nil
        railsOut = ([], [])
        railsIn = ([], [])
        endsChanged = false
        return out
    }

    /// The boundaries from the cells' kinds. A segment with the same first and last cell
    /// as one held keeps it, rows and marks with it.
    private mutating func resegment(_ cells: [CellModel], first: Int) {
        stale = false
        var starts: [Int] = []
        for (i, cell) in cells.enumerated() where i == 0 || cell.kind == .user {
            starts.append(first + i)
        }
        let end = first + cells.count
        var old: [Int: Segment] = [:]
        for s in segments { old[s.start] = s }
        var fresh: [Segment] = []
        fresh.reserveCapacity(starts.count)
        var kept: Set<Int> = []
        for (k, start) in starts.enumerated() {
            let stop = k + 1 < starts.count ? starts[k + 1] : end
            if let held = old[start], held.end == stop {
                fresh.append(held)
                kept.insert(start)
            } else {
                fresh.append(Segment(start: start, end: stop))
            }
        }
        for s in segments where !kept.contains(s.start) { dropRails(of: s) }
        var from = 0
        while from < fresh.count, from < segments.count,
            fresh[from].start == segments[from].start, fresh[from].end == segments[from].end
        {
            from += 1
        }
        if from < fresh.count || from < segments.count {
            changedFrom = min(changedFrom ?? from, from)
            endsChanged = true
        }
        segments = fresh
    }

    /// One segment grouped as `TranscriptSteps.steps` (or `TranscriptGrouping.rows`) groups
    /// the whole transcript. A segment that is not the last is grouped with the user
    /// message after it, whose row is then left out: what comes after a turn's last cell
    /// is all the steps look ahead at.
    private func group(
        _ segment: Segment, last: Bool, cells: [CellModel], first: Int, context: Context
    ) -> Segment {
        var out = Segment(start: segment.start, end: segment.end)
        out.groupedAsLast = last
        out.marked = false
        let lo = segment.start - first
        let hi = segment.end - first
        for i in lo..<hi {
            let cell = cells[i]
            if cell.kind == .assistant { out.lastAssistant = cell.index }
            if cell.streaming { out.streaming = true }
        }
        if context.mode == .grouped {
            let next = !last && hi < cells.count
            var steps: [StepCell] = []
            steps.reserveCapacity(hi - lo + 1)
            for i in lo..<(next ? hi + 1 : hi) {
                var step = cells[i].stepCell
                step.call = context.calls[cells[i].index]
                steps.append(step)
            }
            var rows = TranscriptSteps.steps(
                steps, pending: context.pending, agents: context.agents, busy: context.busy)
            if next, case .cell(let i)? = rows.last, i == hi - lo { rows.removeLast() }
            let base = segment.start
            out.rows = rows.map { row in
                switch row {
                case .cell(let i):
                    return .cell(base + i)
                case .step(var step):
                    step.cells = step.cells.map { base + $0 }
                    switch step.narration {
                    case .note(let i): step.narration = .note(base + i)
                    case .text(let i): step.narration = .text(base + i)
                    case nil: break
                    }
                    return .step(step)
                }
            }
        } else {
            out.rows = TranscriptGrouping.rows(
                cells[lo..<hi].map(\.step), first: segment.start, pending: context.pending,
                mode: context.mode)
        }
        for (a, b) in zip(out.rows, out.rows.dropFirst()) where a.isStep && b.isStep {
            out.toBelow.append(a.id)
            out.fromAbove.append(b.id)
        }
        return out
    }

    // MARK: The whole transcript at once

    /// The rows, rails and reply ends of the whole transcript grouped at once: what the
    /// segments must always equal (tests compare them).
    struct Whole: Equatable {
        var rows: [TranscriptRow]
        var railFromAbove: Set<Int>
        var railToBelow: Set<Int>
        var replyEnds: Set<Int>
        var latestReplyEnd: Int?
        var lastUserIndex: Int?
    }

    static func whole(_ cells: [CellModel], first: Int, context: Context) -> Whole {
        let rows: [TranscriptRow]
        if context.mode == .grouped {
            let steps = cells.map { cell -> StepCell in
                var step = cell.stepCell
                step.call = context.calls[cell.index]
                return step
            }
            rows = TranscriptSteps.steps(
                steps, pending: context.pending, agents: context.agents, busy: context.busy
            ).map { row in
                switch row {
                case .cell(let i):
                    return .cell(first + i)
                case .step(var step):
                    step.cells = step.cells.map { first + $0 }
                    switch step.narration {
                    case .note(let i): step.narration = .note(first + i)
                    case .text(let i): step.narration = .text(first + i)
                    case nil: break
                    }
                    return .step(step)
                }
            }
        } else {
            rows = TranscriptGrouping.rows(
                cells.map(\.step), first: first, pending: context.pending, mode: context.mode)
        }
        var above: Set<Int> = []
        var below: Set<Int> = []
        for (a, b) in zip(rows, rows.dropFirst()) where a.isStep && b.isStep {
            below.insert(a.id)
            above.insert(b.id)
        }
        let kinds = cells.map(\.kind)
        let ends = TranscriptModel.replyEnds(kinds, first: first, finishedLast: !context.busy)
        return Whole(
            rows: rows, railFromAbove: above, railToBelow: below, replyEnds: ends.all,
            latestReplyEnd: ends.latest,
            lastUserIndex: kinds.lastIndex(of: .user).map { first + $0 })
    }
}

extension TranscriptRow {
    /// Whether the row draws cell `index`: its own, one of its group's or of its step's,
    /// the step's narration, or the cell that names the step.
    func draws(_ index: Int) -> Bool {
        switch self {
        case .cell(let i): i == index
        case .group(let group): group.cells.contains(index)
        case .step(let step):
            step.cells.contains(index) || step.narration?.cell == index || step.key == index
        }
    }
}
