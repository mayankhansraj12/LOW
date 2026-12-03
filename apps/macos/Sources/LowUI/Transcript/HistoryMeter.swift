import Foundation
import LowModels

/// The arithmetic of the self-test's `history` case (the plan for seamless history, G2): a
/// long transcript is scrolled up by the wheel a step a frame, from its end to its first
/// cell, and each frame is measured as it was drawn. Pure, so the tests feed it frames of
/// their own; the self-test feeds it what `TranscriptProbe` and the scroll view say.
///
/// From one frame to the next, the row read at the top (laid out in both) should move down
/// the view by exactly what the wheel moved the view. Only moves of the view count:
///
/// - The view did not move although the wheel turned: `stalled`, no drift.
/// - Nothing above the row changed (its top in the content stayed) and the view moved by
///   other than the wheel's step: `irregular`, the wheel's own doing, no drift.
/// - Something above it changed and the row stayed exactly where it was in the view: `held`,
///   the wheel's step taken back while the place read was held, no drift.
/// - Something above it changed: how far the row moved beyond the wheel's step is drift.
///   Where a page or a piece of one was going in, or its hold could still be running
///   (`Frame.paging`, `Paging`), it is the transcript's own doing: the most is `drift`, at
///   most `low_view::selftest::HISTORY_DRIFT_MAX_PT`, in `worst`. Elsewhere it is the lazy
///   stack re-estimating rows above as they are first laid out, which the plan leaves alone
///   this round (8.1, U4): the most is `estimateDrift`, reported, in `estimateWorst`.
///
/// Frames in which the wheel's step may have been cut short by the top are not counted.
/// `gapFrames` are frames in which any part of the row holding the first cell held was in
/// view while earlier cells existed (the reader outran the pages fetched ahead); 0 to pass.
/// `intervals` are the times from each frame to the next, whose longest is the worst frame.
public struct HistoryMeter: Sendable {
    /// One frame as it was drawn.
    public struct Frame: Sendable, Equatable {
        /// When it was measured, in milliseconds from any fixed point.
        public var at: Double
        /// The tops of the rows laid out, by row id, in the view: 0 at its top edge,
        /// growing downwards.
        public var tops: [Int: Double]
        /// How far the view's top is below the content's top.
        public var offset: Double
        /// The view's height.
        public var viewHeight: Double
        /// The first two rows the transcript holds, by id: the first holds the first cell
        /// held, the second's top is where the first ends.
        public var firstRows: [Int]
        /// Earlier cells exist than those held.
        public var hasEarlier: Bool
        /// A page or a piece of one was going in, or its hold could still be running.
        public var paging: Bool

        public init(
            at: Double, tops: [Int: Double], offset: Double, viewHeight: Double,
            firstRows: [Int], hasEarlier: Bool, paging: Bool = false
        ) {
            self.at = at
            self.tops = tops
            self.offset = offset
            self.viewHeight = viewHeight
            self.firstRows = firstRows
            self.hasEarlier = hasEarlier
            self.paging = paging
        }
    }

    /// The row read, from one frame to the next, against the wheel's step.
    public struct Move: Sendable, Equatable {
        /// The later frame, counted from 0.
        public var frame: Int
        public var row: Int
        /// Where the row's top was in the view, before and after.
        public var before: Double
        public var after: Double
        /// Where the view's top was in the content, before and after.
        public var offsetBefore: Double
        public var offsetAfter: Double
        /// What the wheel moved the view towards the top.
        public var wheel: Double
        /// A page or a piece was going in, or its hold could be running, in either frame.
        public var paging: Bool

        /// How far the row moved beyond the wheel's step.
        public var drift: Double { abs(after - before - wheel) }
        /// How far the row's top moved in the content: something above it changed height.
        public var shifted: Double { (after - before) + (offsetAfter - offsetBefore) }

        /// The move in words, for a report.
        public var words: String {
            let f = { (v: Double) in String(format: "%.1f", v) }
            return "frame \(frame): row \(row) \(f(before)) → \(f(after)) in the view, the "
                + "view's top \(f(offsetBefore)) → \(f(offsetAfter)), the wheel \(f(wheel)), "
                + "the row's top moved \(f(shifted)) in the content, drift \(f(drift)), "
                + (paging ? "a page going in" : "no page going in")
        }
    }

    /// The most the row read moved beyond the wheel's step, where something above it
    /// changed, in points.
    public var drift: Double { worst?.drift ?? 0 }
    /// The move `drift` was found in.
    public private(set) var worst: Move?
    /// The same where no page was going in: the lazy stack's own estimates.
    public var estimateDrift: Double { estimateWorst?.drift ?? 0 }
    public private(set) var estimateWorst: Move?
    /// Frames that showed the first cell held while earlier cells existed.
    public private(set) var gapFrames = 0
    /// Moves from one frame to the next in which the view moved, and in which the wheel
    /// turned and it did not.
    public private(set) var moving = 0
    public private(set) var stalled = 0
    /// Moves in which nothing above the row read changed and the view moved by other than
    /// the wheel's step.
    public private(set) var irregular = 0
    /// Moves in which something above the row read changed and it stayed where it was.
    public private(set) var held = 0
    /// From each frame to the next, in milliseconds.
    public private(set) var intervals: [Double] = []
    /// Frames measured.
    public private(set) var frames = 0
    /// The previous frame, and what the wheel moved the view up after it.
    private var last: (frame: Frame, wheel: Double)?

    public init() {}

    /// A frame as drawn, and the step the wheel was turned by towards the top after it was
    /// measured (0 when it was not turned).
    public mutating func add(_ frame: Frame, wheel: Double) {
        if let last { compare(last.frame, frame, wheel: last.wheel) }
        if Self.showsFirst(frame) { gapFrames += 1 }
        frames += 1
        last = (frame, wheel)
    }

    private mutating func compare(_ before: Frame, _ after: Frame, wheel: Double) {
        intervals.append(after.at - before.at)
        let moved = abs(after.offset - before.offset) >= 0.5
        if moved { moving += 1 }
        guard wheel > 0 else { return }
        guard moved else {
            stalled += 1
            return
        }
        // Near the top the wheel may have been cut short.
        guard before.offset >= wheel + 1, let row = Self.anchor(before.tops, after.tops),
            let from = before.tops[row], let to = after.tops[row]
        else { return }
        let move = Move(
            frame: frames, row: row, before: from, after: to, offsetBefore: before.offset,
            offsetAfter: after.offset, wheel: wheel, paging: before.paging || after.paging)
        if abs(move.shifted) < 0.5 {
            if move.drift > 0.5 { irregular += 1 }
        } else if abs(move.after - move.before) < 0.5 {
            held += 1
        } else if move.paging {
            if move.drift > drift || worst == nil { worst = move }
        } else if move.drift > estimateDrift || estimateWorst == nil {
            estimateWorst = move
        }
    }

    /// The longest frame, in milliseconds; nil before the second frame.
    public var hitch: Double? { intervals.max() }

    /// The row read first: the one whose top is the first at or below the view's top edge.
    public static func rowAtTop(_ tops: [Int: Double]) -> Int? {
        tops.filter { $0.value >= 0 }.min { ($0.value, $0.key) < ($1.value, $1.key) }?.key
    }

    /// The row followed from one frame to the next: the one read first in the earlier
    /// frame when the later one still lays it out, else of the rows laid out in both, the
    /// one nearest the earlier frame's top edge.
    static func anchor(_ before: [Int: Double], _ after: [Int: Double]) -> Int? {
        if let top = rowAtTop(before), after[top] != nil { return top }
        return before.filter { after[$0.key] != nil }
            .min { (abs($0.value), $0.key) < (abs($1.value), $1.key) }?.key
    }

    /// Any part of the row holding the first cell held is in view while earlier cells
    /// exist (the top sentinel is above it). Its end is the next row's top; a next row not
    /// laid out is below the view.
    public static func showsFirst(_ frame: Frame) -> Bool {
        guard frame.hasEarlier, let first = frame.firstRows.first, let top = frame.tops[first]
        else { return false }
        let end = frame.firstRows.dropFirst().first.flatMap { frame.tops[$0] } ?? .infinity
        return top < frame.viewHeight && end > 0
    }

    /// A jump to the latest landed: the view follows the end and is within a point of it
    /// (past it by a bounce, or short of it). Whether the stack has laid out the last row
    /// yet is the stack's matter, not the jump's.
    public static func landed(following: Bool, _ sample: ScrollSample?) -> Bool {
        guard following, let sample, sample.viewHeight > 0 else { return false }
        return abs(sample.distanceFromEnd) <= 1
    }

    /// How far a view came back from where it was left: by the rows laid out both times,
    /// the most any moved in the view (`rows` of them); with none in both, by the view's
    /// top in the content (`rows` 0). Tops are in the view, offsets in the content.
    public static func placeMoved(
        left: [Int: Double], offset: Double, back: [Int: Double], offsetBack: Double
    ) -> (moved: Double, rows: Int) {
        let both = left.keys.filter { back[$0] != nil }
        guard !both.isEmpty else { return (abs(offsetBack - offset), 0) }
        return (both.map { abs(back[$0]! - left[$0]!) }.max() ?? 0, both.count)
    }

    /// The 95th percentile, as the egui self-test takes it: the value at 95 % of the sorted
    /// list. Nil for none.
    public static func p95(_ values: [Double]) -> Double? {
        guard !values.isEmpty else { return nil }
        let sorted = values.sorted()
        return sorted[min(Int(Double(sorted.count) * 0.95), sorted.count - 1)]
    }

    /// How long after a page or a piece began or went in its hold may still be running: the
    /// tracker's longest (`ScrollTracker.rebaseLongestTime`), in milliseconds.
    @MainActor public static var pageHoldMs: Double {
        let c = ScrollTracker.rebaseLongestTime.components
        return Double(c.seconds) * 1000 + Double(c.attoseconds) / 1e15
    }

    /// Tells the frames in which a page or a piece of one was going in, or its hold could
    /// still be running: one began (the probe's `rebases` changed) or went in (the first
    /// cell held changed) within `hold` milliseconds, or cells wait to go in.
    public struct Paging: Sendable, Equatable {
        public let hold: Double
        private var rebases: Int?
        private var first: Int?
        private var last: Double?

        public init(hold: Double) {
            self.hold = hold
        }

        /// The frame at `time`, with the probe's `rebases`, the first cell held and the cells
        /// staged then: whether it is one.
        public mutating func frame(at time: Double, rebases: Int, first: Int, staged: Int) -> Bool {
            if let was = self.rebases, let held = self.first, was != rebases || held != first {
                last = time
            }
            self.rebases = rebases
            self.first = first
            if staged > 0 { last = time }
            return last.map { time - $0 <= hold } ?? false
        }
    }

    /// The wheel turned at a speed (G2: 3,000 points a second), whatever the frame rate:
    /// whole points a frame, what is left over carried to the next, at most `most` at once
    /// (after a long frame).
    public struct Pace: Sendable, Equatable {
        public let pointsPerSecond: Double
        public let most: Double
        private var owed = 0.0

        public init(pointsPerSecond: Double, most: Double) {
            self.pointsPerSecond = pointsPerSecond
            self.most = most
        }

        /// The whole points to turn the wheel by, `ms` milliseconds after the last turn.
        public mutating func step(after ms: Double) -> Double {
            owed = min(owed + pointsPerSecond * max(0, ms) / 1000, most)
            let whole = owed.rounded(.down)
            owed -= whole
            return whole
        }
    }

    /// Runs of frames in which something held (the top sentinel in view): how many frames,
    /// how many runs, and the longest from its first frame to the first frame without.
    public struct Stretches: Sendable, Equatable {
        public private(set) var frames = 0
        public private(set) var count = 0
        public private(set) var longest = 0.0
        private var since: Double?

        public init() {}

        /// A frame at `time`, `on` or not.
        public mutating func add(_ on: Bool, at time: Double) {
            guard on else { return close(at: time) }
            frames += 1
            if since == nil {
                since = time
                count += 1
            }
        }

        /// The run under way, if any, ends at `time`.
        public mutating func close(at time: Double) {
            if let since { longest = max(longest, time - since) }
            since = nil
        }
    }

    /// Pages of earlier cells, each from its request to its rows in the model.
    public struct Pages: Sendable, Equatable {
        /// Each page's time, in milliseconds.
        public private(set) var ms: [Double] = []
        /// When the page on its way was asked for.
        private var asked: Double?

        public init() {}

        /// A page was asked for; one already on its way keeps its time.
        public mutating func requested(at time: Double) {
            if asked == nil { asked = time }
        }

        /// A page's rows are in the model. Rows no request is known for are not counted.
        public mutating func arrived(at time: Double) {
            if let asked { ms.append(time - asked) }
            asked = nil
        }
    }
}

extension TranscriptProbe {
    /// The tops of a transcript's rows laid out, by row id, in its view: 0 at the view's top
    /// edge, growing downwards, with the view's top `offset` below the content's top (as
    /// its samples measure it). `viewTop(of:)` for any transcript and offset.
    /// Only rows placed in the transcript's latest layout count (`placedTops`): the lazy
    /// stack keeps some rows it no longer places, at tops from older layouts, and what is
    /// measured must be what a reader sees.
    public func viewTops(of transcript: ObjectIdentifier, offset: Double) -> [Int: Double] {
        placedTops(of: transcript).mapValues { Double(TranscriptColumn.edge + $0) - offset }
    }
}
