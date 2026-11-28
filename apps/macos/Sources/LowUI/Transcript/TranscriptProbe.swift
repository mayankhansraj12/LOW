import SwiftUI

/// Counts the transcript's rows that are laid out, for the check of 10.2 ("cells laid
/// out: those in view plus one screen above and below"). Nil in the app.
@MainActor public final class TranscriptProbe {
    /// The rows laid out now, by row id.
    public private(set) var live: Set<Int> = []
    /// The most rows laid out at once.
    public private(set) var peak = 0
    /// Rows laid out since the probe was made.
    public private(set) var appearances = 0
    /// How often each cell's streaming content was drawn, by cell index.
    public private(set) var draws: [Int: Int] = [:]

    public init() {}

    func drew(_ index: Int) {
        draws[index, default: 0] += 1
    }

    func appeared(_ id: Int) {
        live.insert(id)
        appearances += 1
        peak = max(peak, live.count)
    }

    func disappeared(_ id: Int) {
        live.remove(id)
    }

    public func resetPeak() {
        peak = live.count
    }
}

private struct TranscriptProbeKey: EnvironmentKey {
    static let defaultValue: TranscriptProbe? = nil
}

extension EnvironmentValues {
    /// The probe the tests give the transcript.
    public var transcriptProbe: TranscriptProbe? {
        get { self[TranscriptProbeKey.self] }
        set { self[TranscriptProbeKey.self] = newValue }
    }
}
