import Foundation

/// The arithmetic of the self-test's `history` case (the plan for seamless history, G2): a
/// long transcript is scrolled up by the wheel a step a frame, from its end to its first
/// cell, and each frame is measured as it was drawn. Pure, so the tests feed it frames of
/// their own; the self-test feeds it what `TranscriptProbe` and the scroll view say.
///
/// - `drift`: the most the row read at the top of the view moved, from one frame to the
///   next, beyond what the wheel moved the view. A page put in above, a trim, or rows above
///   measured for the first time must move nothing that is read (ui-spec 7.6); at most
///   `low_view::selftest::HISTORY_DRIFT_MAX_PT`.
/// - `gapFrames`: frames in which any part of the row holding the first cell held was in
///   view while earlier cells existed: the reader outran the pages fetched ahead. 0 to pass.
/// - `intervals`: the time from each frame to the next, whose longest is the worst frame.
public struct HistoryMeter: Sendable {
    /// One frame as it was drawn.
    public struct Frame: Sendable, Equatable {
        /// When it was measured, in milliseconds from any fixed point.
        public var at: Double
        /// The tops of the rows laid out, by row id, in the view: 0 at its top edge,
        /// growing downwards.
        public var tops: [Int: Double]
        /// The view's height.
        public var viewHeight: Double
        /// The first two rows the transcript holds, by id: the first holds the first cell
        /// held, the second's top is where the first ends.
        public var firstRows: [Int]
        /// Earlier cells exist than those held.
        public var hasEarlier: Bool

        public init(
            at: Double, tops: [Int: Double], viewHeight: Double, firstRows: [Int],
            hasEarlier: Bool
        ) {
            self.at = at
            self.tops = tops
            self.viewHeight = viewHeight
            self.firstRows = firstRows
            self.hasEarlier = hasEarlier
        }
    }

    /// The most the row read moved beyond the wheel's move, in points.
    public private(set) var drift = 0.0
    /// The frame in which `drift` was found, counted from 0.
    public private(set) var driftFrame: Int?
    /// Frames that showed the first cell held while earlier cells existed.
    public private(set) var gapFrames = 0
    /// From each frame to the next, in milliseconds.
    public private(set) var intervals: [Double] = []
    /// Frames measured.
    public private(set) var frames = 0
    /// The previous frame, and how far the wheel moved the view up after it.
    private var last: (frame: Frame, scrolled: Double)?

    public init() {}

    /// A frame as drawn, and how far the wheel moved the view towards the top after it was
    /// measured (0 when no wheel event was sent, or the view was already at the top).
    public mutating func add(_ frame: Frame, scrolled: Double) {
        if let last {
            intervals.append(frame.at - last.frame.at)
            if let row = Self.anchor(last.frame.tops, frame.tops),
                let before = last.frame.tops[row], let after = frame.tops[row]
            {
                // Scrolling up moves what is read down by as much.
                let moved = abs(after - before - last.scrolled)
                if moved > drift {
                    drift = moved
                    driftFrame = frames
                }
            }
        }
        if Self.showsFirst(frame) { gapFrames += 1 }
        frames += 1
        last = (frame, scrolled)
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
    /// exist. Its end is the next row's top; a next row not laid out is below the view.
    static func showsFirst(_ frame: Frame) -> Bool {
        guard frame.hasEarlier, let first = frame.firstRows.first, let top = frame.tops[first]
        else { return false }
        let end = frame.firstRows.dropFirst().first.flatMap { frame.tops[$0] } ?? .infinity
        return top < frame.viewHeight && end > 0
    }

    /// The 95th percentile, as the egui self-test takes it: the value at 95 % of the sorted
    /// list. Nil for none.
    public static func p95(_ values: [Double]) -> Double? {
        guard !values.isEmpty else { return nil }
        let sorted = values.sorted()
        return sorted[min(Int(Double(sorted.count) * 0.95), sorted.count - 1)]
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
    public func viewTops(of transcript: ObjectIdentifier, offset: Double) -> [Int: Double] {
        (topsBy[transcript] ?? [:]).mapValues { Double(TranscriptColumn.edge + $0) - offset }
    }
}
