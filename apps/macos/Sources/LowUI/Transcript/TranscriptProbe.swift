import AppKit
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
    /// (or kept the place read across a page) and whether the view followed after it, and
    /// what each rebase did: what a test prints when the view ends up where it should not.
    public private(set) var trace: [String] = []
    /// The rows laid out now, by transcript.
    public private(set) var liveBy: [ObjectIdentifier: Set<Int>] = [:]
    /// The rows whose views were made since `restart`, by transcript.
    public private(set) var madeBy: [ObjectIdentifier: Set<Int>] = [:]
    /// The tops of the rows laid out, in the column, by transcript and row id.
    public private(set) var topsBy: [ObjectIdentifier: [Int: CGFloat]] = [:]
    /// The last top each row reported, laid out or not: a row laid out again where it was
    /// reports none.
    private var lastTopBy: [ObjectIdentifier: [Int: CGFloat]] = [:]
    /// The layout each row's top was reported in, and the latest any row reported in.
    private var seenBy: [ObjectIdentifier: [Int: RowLayout]] = [:]
    private var latestBy: [ObjectIdentifier: RowLayout] = [:]
    /// Pages and trims the view put in keeping the place read, since `restart`.
    public private(set) var rebases = 0
    /// The AppKit scroll view each transcript is drawn in, as its view found it.
    private var scrollViews: [ObjectIdentifier: WeakScrollView] = [:]

    private struct WeakScrollView {
        weak var view: NSScrollView?
    }

    public init() {
        if TranscriptProbe.logs { watchMainThread() }
    }

    /// `LOW_TRANSCRIPT_LOG` set: every note also goes to standard error with the time since
    /// the probe was made, and so does each turn of the main run loop that held it longer
    /// than `busyMs`: what a profile of a self-test run is read against.
    public static let logs = ProcessInfo.processInfo.environment["LOW_TRANSCRIPT_LOG"] != nil
    static let busyMs = 30.0
    private let born = DispatchTime.now().uptimeNanoseconds
    private var woke: UInt64?

    private func ms(_ t: UInt64 = DispatchTime.now().uptimeNanoseconds) -> Double {
        Double(t - born) / 1e6
    }

    /// Logs each turn of the main run loop from waking to waiting again longer than
    /// `busyMs`.
    private func watchMainThread() {
        let activities =
            CFRunLoopActivity.afterWaiting.rawValue | CFRunLoopActivity.beforeWaiting.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, activities, true, 0) {
            [weak self] _, activity in
            MainActor.assumeIsolated {
                guard let self else { return }
                let now = DispatchTime.now().uptimeNanoseconds
                if activity == .afterWaiting {
                    self.woke = now
                } else if let woke = self.woke {
                    let busy = Double(now - woke) / 1e6
                    if busy > TranscriptProbe.busyMs {
                        self.log("main thread busy \(Int(busy)) ms")
                    }
                    self.woke = nil
                }
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    private func log(_ line: String) {
        let text = String(format: "[transcript %9.1f] ", ms()) + line + "\n"
        FileHandle.standardError.write(Data(text.utf8))
    }

    /// Start counting afresh: what was built and drawn so far is forgotten; what is laid
    /// out stays.
    public func restart() {
        appearances = 0
        draws = [:]
        renders = 0
        reparsed = 0
        madeBy = [:]
        rebases = 0
        peak = live.count
    }

    /// Where a row's top is in the view of the transcript measured last: 0 at the view's
    /// top edge, growing downwards; nil while the row is not laid out.
    public func viewTop(of row: Int) -> Double? {
        guard let sampled, let sample, let top = placedTops(of: sampled)[row] else { return nil }
        return Double(TranscriptColumn.edge + top) - sample.offset
    }

    /// The row whose top is the first at or below the view's top edge, in the transcript
    /// measured last: what a reader reads first.
    public func rowAtTop() -> Int? {
        guard let sampled else { return nil }
        return placedTops(of: sampled).keys
            .compactMap { id in viewTop(of: id).map { (id, $0) } }
            .filter { $0.1 >= 0 }
            .min { $0.1 < $1.1 }?.0
    }

    /// The AppKit scroll view a transcript is drawn in, the one its tracker reads and
    /// places through: what the self-test turns the wheel on. Nil until the view found it.
    public func scrollView(of transcript: ObjectIdentifier) -> NSScrollView? {
        scrollViews[transcript]?.view
    }

    func found(_ scrollView: NSScrollView?, in transcript: ObjectIdentifier) {
        scrollViews[transcript] = scrollView.map { WeakScrollView(view: $0) }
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

    func traced(
        _ sample: ScrollSample, placed: Bool, following: Bool, rebased: Bool = false,
        in transcript: ObjectIdentifier? = nil
    ) {
        let kind = rebased ? "rebased" : placed ? "placed" : "sample"
        note(
            (transcript.map { TranscriptProbe.tag($0) + " " } ?? "")
                + "\(kind) at \(sample.offset), \(sample.distanceFromEnd) from the end: "
                + "\(following ? "following" : "not following")")
    }

    /// A short name for a transcript in the notes, the same for as long as it lives.
    static func tag(_ transcript: ObjectIdentifier) -> String {
        "#" + String(UInt(bitPattern: transcript.hashValue) % 0xFFFF, radix: 16)
    }

    func top(_ row: Int, _ top: CGFloat, in transcript: ObjectIdentifier) {
        topsBy[transcript, default: [:]][row] = top
        lastTopBy[transcript, default: [:]][row] = top
        seenBy[transcript, default: [:]][row] = latestBy[transcript]
    }

    /// A row's top and the layout it was placed in (`RowLayout`).
    func top(_ row: Int, _ top: CGFloat, layout: RowLayout, in transcript: ObjectIdentifier) {
        topsBy[transcript, default: [:]][row] = top
        lastTopBy[transcript, default: [:]][row] = top
        seenBy[transcript, default: [:]][row] = layout
        latestBy[transcript] = layout
    }

    /// The tops of a transcript's rows placed in its latest layout: the rows a reader sees
    /// or is about to. A row the lazy stack keeps without placing it again keeps its last
    /// top, from an older layout, and is left out.
    public func placedTops(of transcript: ObjectIdentifier) -> [Int: CGFloat] {
        let latest = latestBy[transcript]
        let seen = seenBy[transcript] ?? [:]
        return (topsBy[transcript] ?? [:]).filter { row, _ in
            seen[row].map { $0.same(latest) } ?? true
        }
    }

    func topShown(_ row: Int, in transcript: ObjectIdentifier) {
        guard topsBy[transcript]?[row] == nil, let top = lastTopBy[transcript]?[row] else {
            return
        }
        topsBy[transcript, default: [:]][row] = top
    }

    func topGone(_ row: Int, in transcript: ObjectIdentifier) {
        topsBy[transcript]?[row] = nil
        if topsBy[transcript]?.isEmpty == true { topsBy[transcript] = nil }
    }

    func rebaseBegan() {
        rebases += 1
    }

    func rebaseNote(_ text: String) {
        note(text)
    }

    /// The rows laid out in the transcript measured last, by id, with where each is in the
    /// view, top first: what a test prints when a row is not where it should be.
    public func laidOut() -> String {
        guard let sampled, let sample else { return "nothing measured" }
        let rows = placedTops(of: sampled).keys.sorted()
            .compactMap { id in viewTop(of: id).map { (id, $0) } }
            .sorted { $0.1 < $1.1 }
        let shown = rows.map { "\($0.0)@\(Int($0.1.rounded()))" }
        return "the view's top at \(sample.offset), \(sample.distanceFromEnd) from the end, "
            + "content \(sample.contentHeight); \(rows.count) rows: "
            + shown.joined(separator: " ")
    }

    private func note(_ line: String) {
        if TranscriptProbe.logs { log(line) }
        trace.append(line)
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
