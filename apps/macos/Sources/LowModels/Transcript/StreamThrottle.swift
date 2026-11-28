import Foundation

/// Spaces out the redraws of streamed text (ui-spec 7.6, 10.2: at most `stream_fps`, 30 a
/// second, 20 in low-memory mode). Text that grows within an interval of the last redraw
/// waits for the next slot; anything else is drawn at once. The model's data is always
/// current: only telling the views waits. Nothing is scheduled while nothing grows.
public struct StreamThrottle: Hashable, Sendable {
    /// Redraws a second.
    public var fps: Int {
        didSet { fps = max(1, fps) }
    }
    /// When the last redraw went out.
    public private(set) var last: Date?

    public init(fps: Int = 30) {
        self.fps = max(1, fps)
    }

    /// The shortest time between two redraws.
    public var interval: TimeInterval { 1 / Double(fps) }

    /// What to do with text that grew at `now`.
    public enum Decision: Hashable, Sendable {
        /// Redraw now.
        case now
        /// Redraw at this time, unless a redraw is already waiting for it.
        case at(Date)
    }

    public func decide(_ now: Date) -> Decision {
        guard let last else { return .now }
        let next = last.addingTimeInterval(interval)
        return now >= next ? .now : .at(next)
    }

    /// A redraw went out at `now`.
    public mutating func drew(_ now: Date) {
        last = now
    }
}
