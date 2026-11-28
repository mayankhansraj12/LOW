import Foundation
import LowProtocol

// Following the end of the transcript, and the "Jump to latest" pill (ui-spec 7.6, 5.25).

/// Whether the transcript keeps its end in view, as a state machine of the events of 7.6.
///
/// - It follows from the start, and while it follows new content keeps the end in view.
/// - Any upward scroll by the user stops following at once.
/// - Following resumes when the view is back within `threshold` of the end, whether the
///   user scrolled there or the content shrank under it; when the user jumps (the pill,
///   End, ⌘↓); or when a message is sent.
/// - While it does not follow, new content is added out of sight and marks the pill; an
///   approval or a question that arrives does not scroll the view either: the pill says so.
public struct FollowState: Hashable, Sendable {
    /// `[limits] follow_threshold`: the end counts as reached within this many points.
    public static let threshold = 24.0

    public private(set) var following = true
    /// Content arrived since the user scrolled away from the end.
    public private(set) var unseen = false

    public init() {}

    public enum Event: Hashable, Sendable {
        /// The user scrolled; `distanceFromEnd` is where the view's bottom edge is now.
        case scrolled(Scroll, distanceFromEnd: Double)
        /// The view was measured where it is, with no upward scroll since the last time;
        /// near the end it follows again, whatever moved it there.
        case settled(distanceFromEnd: Double)
        /// The pill, or the "Jump to latest" key.
        case jumped
        /// The user sent a message.
        case sent
        /// The user went to an earlier message (⌥↑, ⌥↓): the view leaves the end.
        case leftEnd
        /// Cells were added, or a cell grew.
        case contentArrived
    }

    public enum Scroll: Hashable, Sendable {
        case up
        case down
    }

    public mutating func handle(_ event: Event) {
        switch event {
        case .scrolled(.up, _):
            following = false
        case .scrolled(.down, let distance):
            if distance <= FollowState.threshold {
                following = true
                unseen = false
            }
        case .settled(let distance):
            if !following && distance <= FollowState.threshold {
                following = true
                unseen = false
            }
        case .jumped, .sent:
            following = true
            unseen = false
        case .leftEnd:
            following = false
        case .contentArrived:
            if !following { unseen = true }
        }
    }

    /// The pill while the transcript is not at its end; nil while it follows. A request
    /// that waits outranks new content, which outranks having scrolled away.
    public func pill(firstPending: PendingView?) -> JumpPill? {
        guard !following else { return nil }
        switch firstPending {
        case .approval: return .approval
        case .ask: return .question
        case .unknown, nil: return unseen ? .newContent : .scrolledUp
        }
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

/// Tells the user's scrolling apart from what the scroll view does by itself, from two
/// samples of where the content is. SwiftUI keeps the end pinned when the content changes
/// at the end, and keeps what is read in place when cells are added above it; neither
/// moves the view away from the end while the content's top moves up the screen, which is
/// what a user scrolling up does. Lazy stacks re-estimate the height of rows they have not
/// laid out yet, which moves the end without any scrolling; that moves neither the top in
/// the other direction.
public struct ScrollSample: Hashable, Sendable {
    /// How far the viewport's top is below the content's top.
    public var offset: Double
    /// How far the content's end is below the viewport's bottom edge (0 at the end).
    public var distanceFromEnd: Double

    public init(offset: Double, distanceFromEnd: Double) {
        self.offset = offset
        self.distanceFromEnd = distanceFromEnd
    }

    /// Movements smaller than this are layout noise.
    public static let epsilon = 0.5

    /// The scroll from `previous` to `self` that the user made, if any: up when the view
    /// moved towards the content's top and away from its end, down when it moved towards
    /// the end.
    public func scroll(since previous: ScrollSample) -> FollowState.Scroll? {
        let moved = offset - previous.offset
        let towardsEnd = previous.distanceFromEnd - distanceFromEnd
        if moved < -ScrollSample.epsilon && towardsEnd < -ScrollSample.epsilon { return .up }
        if moved > ScrollSample.epsilon && towardsEnd > ScrollSample.epsilon { return .down }
        return nil
    }
}
