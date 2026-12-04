import Foundation
import LowProtocol

// Following the end of the transcript, and the "Jump to latest" pill (ui-spec 7.6, 5.25;
// plan-frontier 4.2). `tests/fixtures/ui/follow.json` holds the vectors both apps replay.

/// Whether the transcript keeps its end in view, and whether the pill shows, as a state
/// machine of the view's geometry and the events of 7.6.
///
/// - It follows from the start, and while it follows new content keeps the end in view.
/// - Any upward scroll by the user stops following at once: what is read must not move.
/// - Following resumes when the user scrolls back to within `threshold` of the end; when
///   the whole transcript fits in the view; when the view comes back to the end by itself
///   `settleAfterUp` samples or more after the last scroll up; when the user jumps (the
///   pill, End, ⌘↓); or when a message is sent. Content that shrinks under the view right
///   after a scroll up does not resume it: the lazy stack re-estimates the rows below after
///   a small scroll up, which would pull the reader back to the end. A jump starts a glide
///   the app runs, which ends with `glideEnded`.
/// - The pill shows only while following is paused and one of these holds: the end is
///   more than `max(pillDistance, pillViewFraction × view)` below the view; a request waits
///   below with its card not fully in view; more than one view of new content arrived
///   since the pause. Once shown it stays until the end is back within `threshold`, so it
///   cannot flicker at the boundary. Never during a glide the app started.
public struct FollowState: Hashable, Sendable {
    /// `[limits] follow_threshold`: the end counts as reached within this many points.
    public static let threshold = 24.0
    /// Samples after a scroll up before a view back at the end by itself follows again.
    public static let settleAfterUp = 8
    /// `[limits] pill_distance`: the pill shows when the end is farther below than this...
    public static let pillDistance = 240.0
    /// ...or than `[limits] pill_view_frac` of the view's height, whichever is larger.
    public static let pillViewFraction = 0.4

    public private(set) var following = true
    /// Content arrived since the user scrolled away from the end.
    public private(set) var unseen = false
    /// The pill shows (4.2); what it says is `pill(firstPending:)`.
    public private(set) var showsPill = false
    /// A glide to the end that the app started runs: the pill stays away.
    public private(set) var gliding = false
    /// How far the content's end is below the view's bottom edge, as last measured.
    public private(set) var distanceFromEnd = 0.0
    /// The viewport's height, as last measured.
    public private(set) var viewHeight = 0.0
    /// Points of new content since following paused.
    public private(set) var arrived = 0.0
    /// A request waits below the view and its card is not fully in view.
    public private(set) var waiting = false
    /// Content arrived and its growth has not been counted yet: growth without it is the
    /// lazy stack re-estimating rows, not new content.
    private var growthDue = false
    /// The last sample, to tell the user's scrolling from the scroll view's adjustments.
    private var last: ScrollSample?
    /// Samples taken since the last upward scroll: content that shrinks under the view
    /// within `settleAfterUp` of the user's scroll up does not bring following back.
    private var samplesSinceUp = Int.max

    public init() {}

    public enum Event: Hashable, Sendable {
        /// The view was measured: the viewport and the content's place in it.
        case sampled(ScrollSample)
        /// The view was measured where the app had just put it (a pass to the end, the
        /// start or end of a glide): whatever moved since the last sample, the user did
        /// not scroll. A move worked out from one sample can land after the lazy stack
        /// re-estimated its rows, and then looks just like a scroll up.
        case placed(ScrollSample)
        /// The view was measured after the app kept the place read across cells put in or
        /// taken out above it (a page, a trim): the sample and the geometry are replaced,
        /// and nothing else changes. It is neither a scroll nor growth, so it never stops
        /// or resumes following, never counts as new content and never moves the pill; the
        /// next sample is measured against it.
        case rebased(ScrollSample)
        /// The user scrolled; `distanceFromEnd` is where the view's bottom edge is now.
        case scrolled(Scroll, distanceFromEnd: Double)
        /// The view was measured where it is, with no upward scroll since the last time;
        /// near the end it follows again, whatever moved it there.
        case settled(distanceFromEnd: Double)
        /// The content grew by this many points.
        case grew(Double)
        /// The pill, or the "Jump to latest" key: following, and a glide to the end starts.
        case jumped
        /// The user sent a message: the same as a jump.
        case sent
        /// The glide the app started landed (or was given up).
        case glideEnded
        /// The user went to an earlier message (⌥↑, ⌥↓): the view leaves the end.
        case leftEnd
        /// Cells were added, or a cell grew.
        case contentArrived
        /// Whether a request waits below the view with its card not fully in view.
        case waiting(Bool)
    }

    public enum Scroll: Hashable, Sendable {
        case up
        case down
    }

    public mutating func handle(_ event: Event) {
        switch event {
        case .sampled(let sample), .placed(let sample):
            if samplesSinceUp < Int.max { samplesSinceUp += 1 }
            viewHeight = sample.viewHeight
            let byApp = if case .placed = event { true } else { false }
            let scroll = byApp ? nil : last.flatMap { sample.scroll(since: $0) }
            let growth = last.map { sample.contentHeight - $0.contentHeight } ?? 0
            last = sample
            switch scroll {
            case .some(let direction):
                handle(.scrolled(direction, distanceFromEnd: sample.distanceFromEnd))
            case nil:
                handle(.settled(distanceFromEnd: sample.distanceFromEnd))
            }
            if growth > ScrollSample.epsilon { handle(.grew(growth)) }
            return
        case .rebased(let sample):
            viewHeight = sample.viewHeight
            distanceFromEnd = sample.distanceFromEnd
            last = sample
            return
        case .scrolled(.up, let distance):
            distanceFromEnd = distance
            if following { arrived = 0 }
            following = false
            gliding = false
            samplesSinceUp = 0
        case .scrolled(.down, let distance):
            distanceFromEnd = distance
            if distance <= FollowState.threshold { resume() }
        case .settled(let distance):
            distanceFromEnd = distance
            // Back at the end by itself: a transcript that fits follows again; so does a view
            // that moved on for a while after the last scroll up (the app's own moves, a
            // layout that settled). Right after a scroll up it does not: the lazy stack
            // re-estimates the rows below, and the reader would be pulled back to the end.
            let fits = (last?.clampedOffset ?? 0) <= ScrollSample.epsilon
            let settledSinceUp = samplesSinceUp >= FollowState.settleAfterUp
            if !following && distance <= FollowState.threshold && (fits || settledSinceUp) {
                resume()
            }
        case .grew(let points):
            if !following && growthDue && points > 0 {
                arrived += points
                growthDue = false
            }
        case .jumped, .sent:
            resume()
            gliding = true
        case .glideEnded:
            gliding = false
        case .leftEnd:
            if following { arrived = 0 }
            following = false
            gliding = false
        case .contentArrived:
            if !following {
                unseen = true
                growthDue = true
            }
        case .waiting(let now):
            waiting = now
        }
        updatePill()
    }

    private mutating func resume() {
        following = true
        unseen = false
        arrived = 0
        growthDue = false
    }

    /// The far rule's distance for the view as last measured.
    public var pillDistance: Double {
        max(FollowState.pillDistance, FollowState.pillViewFraction * viewHeight)
    }

    private mutating func updatePill() {
        guard !following, !gliding else {
            showsPill = false
            return
        }
        let sticky = showsPill && distanceFromEnd > FollowState.threshold
        let far = distanceFromEnd > pillDistance
        let aView = arrived > viewHeight && viewHeight > 0
        showsPill = sticky || far || waiting || aView
    }

    /// What the pill says while it shows; nil otherwise. A request that waits outranks new
    /// content, which outranks having scrolled away.
    public func pill(firstPending: PendingView?) -> JumpPill? {
        guard showsPill else { return nil }
        switch firstPending {
        case .approval: return .approval
        case .ask: return .question
        case .unknown, nil: return unseen ? .newContent : .scrolledUp
        }
    }

    /// What the rest of the window sees: following, the pill, a glide. Geometry that
    /// changes on every scroll frame is left out, so it redraws nothing.
    public var outward: Outward {
        Outward(following: following, unseen: unseen, showsPill: showsPill, gliding: gliding)
    }

    public struct Outward: Hashable, Sendable {
        public var following: Bool
        public var unseen: Bool
        public var showsPill: Bool
        public var gliding: Bool
    }
}

/// What the "Jump to latest" pill says (5.25).
public enum JumpPill: String, Hashable, Sendable, CaseIterable {
    /// The user scrolled up.
    case scrolledUp
    /// New content arrived since: a `dot` glyph in `accent` before the label.
    case newContent
    /// An approval waits below: `diamond_filled` in `warning`.
    case approval
    /// A question waits below: `diamond_dot` in `warning`.
    case question

    /// The label, which is also the pill's accessible name (8.3).
    public var label: String {
        switch self {
        case .scrolledUp, .newContent: "Jump to latest"
        case .approval: "Approval needed"
        case .question: "Question waiting"
        }
    }
}

/// Where the content is in the viewport. Two samples tell the user's scrolling apart from
/// what the scroll view does by itself. SwiftUI keeps the end pinned when the content
/// changes at the end, and keeps what is read in place when cells are added above it;
/// neither moves the view away from the end while the content's top moves up the screen,
/// which is what a user scrolling up does. Lazy stacks re-estimate the height of rows they
/// have not laid out yet, which moves the end without any scrolling; that moves neither the
/// top in the other direction. An overscroll bounce goes past an edge and back: positions
/// past the edges count as at the edge, so the spring back is no scroll either.
public struct ScrollSample: Hashable, Sendable {
    /// How far the viewport's top is below the content's top.
    public var offset: Double
    /// How far the content's end is below the viewport's bottom edge (0 at the end).
    public var distanceFromEnd: Double
    /// The viewport's height.
    public var viewHeight: Double

    public init(offset: Double, distanceFromEnd: Double, viewHeight: Double = 0) {
        self.offset = offset
        self.distanceFromEnd = distanceFromEnd
        self.viewHeight = viewHeight
    }

    /// Movements smaller than this are layout noise.
    public static let epsilon = 0.5

    /// The content's height.
    public var contentHeight: Double { offset + viewHeight + distanceFromEnd }

    /// The offset with an overscroll at either edge taken back to that edge.
    var clampedOffset: Double { max(0, min(offset, offset + distanceFromEnd)) }

    /// The scroll from `previous` to `self` that the user made, if any: up when the view
    /// moved towards the content's top and away from its end, down when it moved towards
    /// the end.
    public func scroll(since previous: ScrollSample) -> FollowState.Scroll? {
        let moved = clampedOffset - previous.clampedOffset
        let towardsEnd = max(0, previous.distanceFromEnd) - max(0, distanceFromEnd)
        if moved < -ScrollSample.epsilon && towardsEnd < -ScrollSample.epsilon { return .up }
        if moved > ScrollSample.epsilon && towardsEnd > ScrollSample.epsilon { return .down }
        return nil
    }
}
