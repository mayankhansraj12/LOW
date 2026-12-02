import LowModels
import SwiftUI

/// Counts the transcript's rows that are laid out, for the check of 10.2 ("cells laid
/// out: those in view plus one screen above and below"), and what a switch to another
/// session builds (the self-test's `switch` case). Nil in the app.
@MainActor public final class TranscriptProbe {
    /// The rows laid out now, by row id.
    public private(set) var live: Set<Int> = []
    /// The most rows laid out at once.
    public private(set) var peak = 0
    /// Rows laid out since the probe was made.
    public private(set) var appearances = 0
    /// How often each cell's streaming content was drawn, by cell index.
    public private(set) var draws: [Int: Int] = [:]
    /// Messages whose markdown was cut into segments (`MarkdownRenderer.segments`), and of
    /// those, the ones cut before in the same version (a switch back that made them again).
    public private(set) var renders = 0
    public private(set) var reparsed = 0
    /// Each transcript's cells cut into segments, with their versions. Kept by `restart`.
    private var parsed: [ObjectIdentifier: Set<[Int]>] = [:]
    /// The last scroll sample a transcript measured, and the transcript it came from.
    public private(set) var sample: ScrollSample?
    public private(set) var sampled: ObjectIdentifier?
    /// The last sample of each transcript: a kept screen shown again (L-04) measures no new
    /// one, its rows and scroll being as it left them.
    public private(set) var sampleBy: [ObjectIdentifier: ScrollSample] = [:]
    /// The latest samples, oldest first, each with whether the app had put the view there
    /// and whether the view followed after it: what a test prints when the view ends up
    /// where it should not.
    public private(set) var trace: [String] = []
    /// The rows laid out now, by transcript.
    public private(set) var liveBy: [ObjectIdentifier: Set<Int>] = [:]
    /// The rows whose views were made since `restart`, by transcript.
    public private(set) var madeBy: [ObjectIdentifier: Set<Int>] = [:]

    public init() {}

    /// Start counting afresh: what was built and drawn so far is forgotten; what is laid
    /// out stays.
    public func restart() {
        appearances = 0
        draws = [:]
        renders = 0
        reparsed = 0
        madeBy = [:]
        peak = live.count
    }

    func made(_ id: Int, in transcript: ObjectIdentifier) {
        madeBy[transcript, default: []].insert(id)
    }

    func rendered(_ cell: Int, version: Int, in transcript: ObjectIdentifier) {
        renders += 1
        if !parsed[transcript, default: []].insert([cell, version]).inserted { reparsed += 1 }
    }

    func measured(_ sample: ScrollSample, in transcript: ObjectIdentifier) {
        self.sample = sample
        sampled = transcript
        sampleBy[transcript] = sample
    }

    func traced(_ sample: ScrollSample, placed: Bool, following: Bool) {
        trace.append(
            "\(placed ? "placed" : "sample") at \(sample.offset), \(sample.distanceFromEnd) "
                + "from the end: \(following ? "following" : "not following")")
        if trace.count > 80 { trace.removeFirst(trace.count - 80) }
    }

    func appeared(_ id: Int, in transcript: ObjectIdentifier) {
        liveBy[transcript, default: []].insert(id)
        appeared(id)
    }

    func disappeared(_ id: Int, in transcript: ObjectIdentifier) {
        liveBy[transcript]?.remove(id)
        if liveBy[transcript]?.isEmpty == true { liveBy[transcript] = nil }
        disappeared(id)
    }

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
