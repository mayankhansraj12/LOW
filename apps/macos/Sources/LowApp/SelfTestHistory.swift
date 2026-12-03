import AppKit
import Foundation
import LowClient
import LowModels
import LowProtocol
import LowUI
import Observation

// The self-test's `history` case (the plan for seamless history, G2 and 7): a session of
// 5,005 cells shaped like R5K (`SwitchLog.Shape.long`) is saved in the test's project and
// shown as a click in the sidebar shows it, at its end, holding the attach window. The wheel
// then turns towards the top on every frame until the first cell is at the top, the
// transcript fetching earlier pages by itself as it goes: for `HistoryDrive.paceTime` seconds
// at G2's 3,000 points a second, then `historyStep` a frame, far faster than the pages are
// fetched ahead for (G3's reader who outruns them). Then "Jump to latest" takes it back to
// the end, and it is held still for two seconds.
//
// The wheel is turned on the AppKit scroll view the transcript's own view found
// (`TranscriptProbe.scrollView(of:)`), as the window tests turn it
// (`HostedView.wheel`), and the window is laid out after each turn and before each
// measurement, so a window that does not draw (CI's) moves and lays out as one that does.
// Frames come from a display link; where the display gives none, a timer stands in.
//
// - `history_cells`: the session's cells.
// - `history_drift_pt`: the most the row read at the top of the view moved from one frame to
//   the next beyond the wheel's step, in a frame where the view moved, something above the
//   row changed height, and a page or a piece of one was going in or its hold could still be
//   running (the probe's `rebases`, the first cell held, the cells staged: within
//   `HistoryMeter.pageHoldMs`): `HistoryMeter`. At most `HISTORY_DRIFT_MAX_PT`.
// - `history_estimate_drift_pt`: the same in frames with no page going in, where it is the
//   lazy stack re-estimating rows above as they are first laid out, which the plan leaves
//   alone this round (8.1, U4); reported, with no limit. `history_estimate_drift_at` (this
//   app's own) says where.
// - `history_gap_frames`: frames at G2's speed in which the row of the first cell held was in
//   view while earlier cells existed (the reader outran the pages); 0 to pass. After it,
//   where the reader outruns the pages by design, such frames are G3's: this app's own
//   `history_fast_gap_frames` and `history_sentinels` count them and their runs, and
//   `history_sentinel_ms_max` is the longest run, at most `historySentinelMaxMs` (250) in a
//   release build. `history_pace_frames` and `history_pace_pages` are the G2 segment's.
// - `history_page_ms_p95`: a page's time from its request (`isLoadingEarlier` set) to its
//   rows in the model (the mounted view commits it); reported, with no limit.
// - `history_hitch_ms`: the longest frame, from one frame to the next while the wheel
//   turned; at most `HISTORY_HITCH_MAX_MS` in a release build.
// - `history_preload_ms`: from the click that opens the session to every earlier cell held
//   by the preload (or `limits.transcript_preload_max` of them); the wheel turns only then,
//   so the figures below measure scrolling a history that is held, as a reader finds it a
//   moment after opening a session.
// - `history_cuts_main`: fetched messages whose markdown was cut into segments on the main
//   thread, not by the transcript's `prepare` off it; 0 to pass.
// - This app's own: `history_frames`, `history_pages`; `history_moving_frames`,
//   `history_stalled_frames` (the wheel turned and the view did not move) and
//   `history_irregular_frames` (it moved by other than the step with nothing changed above
//   the row read) and `history_held_frames` (something above changed and the row read stayed
//   put, the step taken back), which tell the wheel's doing from the transcript's; and
//   `history_drift_at`, the frame the drift came in, in words. The probe's latest notes at
//   that frame go to standard error.

/// What the history case measured.
struct HistoryResult {
    var cells: Int
    var drift: Double
    var gapFrames: Int
    var pageMsP95: Double?
    var hitchMs: Double?
    var cutsMain: Int
    /// From opening the session to its history held by the preload, in milliseconds; nil
    /// when it did not finish in time.
    var preloadMs: Double?
    var frames: Int
    var pages: Int
    var moving: Int
    var stalled: Int
    var irregular: Int
    var held: Int
    /// The frame the drift came in, in words.
    var driftAt: String?
    /// The most the row read moved with no page going in (the stack's estimates), and where.
    var estimateDrift: Double
    var estimateDriftAt: String?
    /// Frames at G2's speed, and pages that went in meanwhile (`gapFrames` are theirs).
    var paceFrames: Int
    var pacePages: Int
    /// After it, a step a frame: frames with the top sentinel in view, the runs of them, and
    /// the longest run, in milliseconds (G3: each page in at most 250 ms).
    var fastGapFrames: Int
    var sentinels: Int
    var sentinelMsMax: Double

    /// Its counts are within their limits (the hitch is a time: `SelfTest.run` holds it).
    var countsOK: Bool {
        drift <= SelfTest.historyDriftMaxPt && gapFrames == 0 && cutsMain == 0
    }
}

extension SelfTest {
    /// How far the wheel turns a frame, in points (the egui case's `HISTORY_STEP`).
    static let historyStep = 600.0
    /// The long session the case saves (the switch case's is another).
    static let historyID = "20260101-0009-history"
    /// The longest the scroll to the first cell may take before the case gives up.
    static let historyLimit: Duration = .seconds(180)
    /// The most `history_drift_pt` may be (`low_view::selftest::HISTORY_DRIFT_MAX_PT`).
    nonisolated static let historyDriftMaxPt = 1.0
    /// The most `history_hitch_ms` may be (`low_view::selftest::HISTORY_HITCH_MAX_MS`).
    nonisolated static let historyHitchMaxMs = 50.0
    /// The longest the top sentinel may stay in view once the reader outran the pages
    /// (the plan for seamless history, G3: each page in at most 250 ms).
    nonisolated static let historySentinelMaxMs = 250.0

    /// The history case: the long session saved, shown, scrolled to its first cell by the
    /// wheel a frame at a time, taken back to the latest, and held still.
    func historyCase(_ session: SessionModel) async -> SelfTestCase {
        model.route = .workspace
        model.setView(.rich, for: session.id)
        guard let place = savedSessionsPlace(of: session) else {
            return SelfTestCase(name: "history", problem: "no project to save the session in")
        }
        guard let probe else {
            return SelfTestCase(name: "history", problem: "the transcript has no probe")
        }
        let id = SessionID(Self.historyID)
        do {
            let log = SwitchLog.make(
                id: Self.historyID, cwd: place.cwd, turns: Self.longTurns, shape: .long,
                title: "History \(Self.longTurns)")
            try FileManager.default.createDirectory(
                at: place.dir, withIntermediateDirectories: true)
            try log.write(to: place.dir.appendingPathComponent("\(Self.historyID).jsonl"))
        } catch {
            return SelfTestCase(name: "history", problem: "cannot save the session: \(error)")
        }
        if let problem = await listed([(id: id, name: Self.historyID)], in: place.project) {
            return SelfTestCase(name: "history", problem: problem)
        }
        let clicked = Date()
        await model.select(id)
        guard model.selection == id, let shown = model.sessions.model(for: id) else {
            return SelfTestCase(name: "history", problem: "the long session did not open")
        }
        let t = shown.transcript
        let target = ObjectIdentifier(t)
        // `prepare` noted as soon as the view installs it: what is preloaded after that counts.
        let cuts = PreparedCuts()
        let installBy = Date().addingTimeInterval(5)
        while t.prepare == nil && Date() < installBy {
            try? await Task.sleep(for: .milliseconds(2))
        }
        cuts.install(on: t)
        let first = t.firstIndex
        let opened = Date().addingTimeInterval(15)
        while !atEnd(t, probe: probe) && Date() < opened {
            try? await Task.sleep(for: .milliseconds(20))
        }
        guard atEnd(t, probe: probe) else {
            Self.note("history: the long session's end", probe: probe)
            return SelfTestCase(
                name: "history",
                problem: "the long session did not show its end (\(t.cells.count) cells held)")
        }
        guard t.totalCells >= Self.longMinCells else {
            return SelfTestCase(
                name: "history",
                problem: "the long session has \(t.totalCells) cells, not \(Self.longMinCells)")
        }
        // The history held by the preload, then the wheel.
        var preloadMs: Double?
        let preloadBy = Date().addingTimeInterval(60)
        while Date() < preloadBy {
            let done =
                t.preloadMax == 0 || !t.hasEarlier || t.cells.count >= t.preloadMax
            if done, t.stagedCells == 0, !t.isLoadingEarlier {
                preloadMs = Date().timeIntervalSince(clicked) * 1000
                break
            }
            try? await Task.sleep(for: .milliseconds(5))
        }
        await settled(t)
        guard let scroll = transcriptScrollView(of: target) else {
            return SelfTestCase(
                name: "history",
                problem: "the long session's transcript has no scroll view in a window ("
                    + Self.found(probe.scrollView(of: target), target, probe: probe) + ")")
        }

        let drive = HistoryDrive(
            transcript: t, probe: probe, scroll: scroll, step: Self.historyStep,
            limit: Self.historyLimit)
        await drive.run()
        let meter = drive.meter
        history = HistoryResult(
            cells: t.totalCells, drift: meter.drift, gapFrames: drive.paceGaps.frames,
            pageMsP95: HistoryMeter.p95(drive.pages.ms), hitchMs: meter.hitch,
            cutsMain: cuts.cutOnMain(t, before: first), preloadMs: preloadMs,
            frames: meter.frames,
            pages: drive.pages.ms.count, moving: meter.moving, stalled: meter.stalled,
            irregular: meter.irregular, held: meter.held, driftAt: meter.worst?.words,
            estimateDrift: meter.estimateDrift, estimateDriftAt: meter.estimateWorst?.words,
            paceFrames: drive.paceFrames, pacePages: drive.pacePages,
            fastGapFrames: drive.fastGaps.frames, sentinels: drive.fastGaps.count,
            sentinelMsMax: drive.fastGaps.longest)
        Self.note(
            "history: \(meter.frames) frames, \(meter.moving) moving, \(meter.stalled) "
                + "stalled, \(meter.irregular) irregular, \(meter.held) held, "
                + "\(drive.pages.ms.count) pages; at 3,000 pt/s \(drive.paceFrames) frames, "
                + "\(drive.pacePages) pages, \(drive.paceGaps.frames) gap frames; then "
                + "\(drive.fastGaps.frames) frames with the sentinel in view in "
                + "\(drive.fastGaps.count) runs, the longest "
                + "\(Int(drive.fastGaps.longest)) ms; drift \(meter.worst?.words ?? "none"); "
                + "the stack's estimates \(meter.estimateWorst?.words ?? "none")",
            lines: drive.notesAtWorst + drive.notesAtEstimate)
        if let problem = drive.problem {
            Self.note("history: stopped", probe: probe)
            return SelfTestCase(name: "history", problem: problem)
        }

        // "Jump to latest" from the first cell. It has landed when the view follows the end
        // and is at it; the wait goes on for the last row to be laid out too, so the screen
        // held still is the settled one, but whether the stack lays it out is not the jump's.
        t.jumpToLatest()
        let wait = Date().addingTimeInterval(8)
        func landed() -> Bool {
            HistoryMeter.landed(following: t.follow.following, probe.sampleBy[target])
        }
        while !(landed() && atEnd(t, probe: probe)) && Date() < wait {
            Self.layOut(scroll)
            try? await Task.sleep(for: .milliseconds(20))
        }
        if !landed() || !atEnd(t, probe: probe) {
            Self.note("history: the jump to the latest", probe: probe)
        }
        guard landed() else {
            let s = probe.sampleBy[target]
            let place = s.map { String(format: "%.1f pt from the end", $0.distanceFromEnd) }
            return SelfTestCase(
                name: "history",
                problem: "the jump from the first cell to the latest did not land: "
                    + (t.follow.following ? "following" : "not following") + ", "
                    + (place ?? "never measured"))
        }
        await settled(t)
        let result = await hold()
        // Back to the session the other cases use.
        await model.select(session.id)
        try? await Task.sleep(for: Self.settle)
        return result
    }

    /// The transcript's last row is laid out and its view is at the end.
    private func atEnd(_ t: TranscriptModel, probe: TranscriptProbe) -> Bool {
        let target = ObjectIdentifier(t)
        guard let last = t.rows.last?.id, probe.liveBy[target]?.contains(last) == true,
            let s = probe.sampleBy[target]
        else { return false }
        return s.distanceFromEnd <= 1 && s.viewHeight > 0
    }

    /// The AppKit scroll view a transcript is drawn in, as its own view found it (the one its
    /// tracker reads and places through), while it is in a window. Nil before.
    func transcriptScrollView(of target: ObjectIdentifier) -> NSScrollView? {
        guard let scroll = probe?.scrollView(of: target), scroll.window != nil else { return nil }
        return scroll
    }

    /// The scroll view and the transcript's last sample in words: what a problem says it
    /// found.
    static func found(
        _ scroll: NSScrollView?, _ target: ObjectIdentifier, probe: TranscriptProbe?
    ) -> String {
        let f = { (v: Double) in String(format: "%.1f", v) }
        var out = "scroll view "
        if let scroll {
            let document = Double(scroll.documentView?.frame.height ?? 0)
            out +=
                "\(type(of: scroll)) \(scroll.window == nil ? "in no window" : "in a window"), "
                + "content \(f(document)), view \(f(Double(scroll.contentView.bounds.height))), "
                + "top at \(f(liveOffset(scroll)))"
        } else {
            out += "none"
        }
        if let s = probe?.sampleBy[target] {
            out +=
                "; the transcript's sample: content \(f(s.contentHeight)), view "
                + "\(f(s.viewHeight)), top at \(f(s.offset))"
        }
        return out + "; \(probe?.topsBy[target]?.count ?? 0) rows laid out"
    }

    /// The wheel turned `dy` points towards the top, as the window tests turn it
    /// (`HostedView.wheel`): a pixel scroll-wheel event to the scroll view.
    static func wheel(_ scroll: NSScrollView, up dy: Double) {
        let event = CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(dy),
            wheel2: 0, wheel3: 0)
        if let event, let ns = NSEvent(cgEvent: event) { scroll.scrollWheel(with: ns) }
    }

    /// Lay out the scroll view's window now if it does not draw (CI's runner), as a window
    /// that draws is before each frame (`HostedView.pump`); one that does not otherwise lays
    /// out late, or not at all where nothing else asks. A window that draws is left to its
    /// own display cycle, so what is measured there is the app's own timing.
    static func layOut(_ scroll: NSScrollView) {
        guard let window = scroll.window else { return }
        layOut(window)
    }

    /// `layOut` for a window.
    static func layOut(_ window: NSWindow) {
        guard window.isVisible, !window.occlusionState.contains(.visible) else { return }
        window.contentView?.layoutSubtreeIfNeeded()
    }

    /// How far the view's top is below the content's top, as the scroll view has it now.
    static func liveOffset(_ scroll: NSScrollView) -> Double {
        guard let document = scroll.documentView else { return 0 }
        let clip = scroll.contentView.bounds
        return Double(
            document.isFlipped
                ? clip.origin.y : document.frame.height - clip.height - clip.origin.y)
    }

    /// `what`, then `lines` or the probe's rows laid out and latest notes, to standard
    /// error: what CI's log keeps beside the report.
    static func note(_ what: String, probe: TranscriptProbe? = nil, lines: [String] = []) {
        var all = ["[self-test] " + what]
        if let probe {
            all.append("  laid out: " + probe.laidOut())
            all += probe.trace.suffix(16).map { "  " + $0 }
        }
        all += lines.map { "  " + $0 }
        FileHandle.standardError.write(Data((all.joined(separator: "\n") + "\n").utf8))
    }
}

/// Turns the wheel towards the top on every frame until the transcript's first cell is at the
/// top, and measures each frame (`HistoryMeter`): the row tops the probe has for the
/// transcript, in the view the scroll view has now. First for `paceTime` at G2's speed
/// (`pace` points a second, whatever the frame rate), where the reader must never outrun the
/// pages (`paceGaps` held to 0); then `step` points a frame, tens of thousands a second, far
/// faster than the runway is made for, where the top sentinel may show and each time it does
/// is measured against G3 (`fastGaps`). A window that does not draw is laid out before each
/// measurement and after each turn. Each page is timed from its request to its rows in the
/// model.
@MainActor final class HistoryDrive: NSObject {
    let transcript: TranscriptModel
    let probe: TranscriptProbe
    let scroll: NSScrollView
    let step: Double
    private(set) var meter = HistoryMeter()
    private(set) var pages = HistoryMeter.Pages()
    /// Frames with the first cell held in view while earlier cells existed: at G2's speed,
    /// and after it.
    private(set) var paceGaps = HistoryMeter.Stretches()
    private(set) var fastGaps = HistoryMeter.Stretches()
    /// Frames at G2's speed, and pages that went in meanwhile.
    private(set) var paceFrames = 0
    private(set) var pacePages = 0
    /// Why it stopped before the first cell was at the top.
    private(set) var problem: String?
    /// The probe's latest notes when the drift was found.
    private(set) var notesAtWorst: [String] = []
    private(set) var notesAtEstimate: [String] = []

    /// No more than one step in this many milliseconds: 60 a second on a faster display.
    static let minFrameMs = 12.0
    /// With no frame from the display link for this long, the timer steps instead.
    static let linkLostMs = 100.0
    /// The frame by which the wheel must have moved the transcript.
    static let checkAfter = 30
    /// G2's speed, and how long the wheel turns at it before it turns a step a frame.
    static let pace = 3000.0
    static let paceTime = 15.0

    /// The wheel at G2's speed, while `pacing`.
    private var paced = HistoryMeter.Pace(pointsPerSecond: HistoryDrive.pace, most: 600)
    /// Which frames a page or a piece was going in.
    private var paging = HistoryMeter.Paging(hold: HistoryMeter.pageHoldMs)
    private var pacing = true
    private let target: ObjectIdentifier
    private let limitMs: Double
    private let clock = DispatchTime.now()
    /// The scroll view's offset less the samples' (a constant inset).
    private var inset = 0.0
    /// The transcript's sample, and the scroll view's offset, when it started.
    private var startSample: ScrollSample?
    private var startOffset = 0.0
    private var lastStep: Double?
    private var lastLink: Double?
    /// The first cell held, to tell a page's rows.
    private var lastFirst: Int
    private var running = false
    private var link: CADisplayLink?
    private var timer: Timer?
    private var done: CheckedContinuation<Void, Never>?

    init(
        transcript: TranscriptModel, probe: TranscriptProbe, scroll: NSScrollView, step: Double,
        limit: Duration
    ) {
        self.transcript = transcript
        self.probe = probe
        self.scroll = scroll
        self.step = step
        target = ObjectIdentifier(transcript)
        limitMs = Double(limit.components.seconds) * 1000
        lastFirst = transcript.firstIndex
    }

    /// Until the first cell is at the top, or the limit.
    func run() async {
        SelfTest.layOut(scroll)
        startSample = probe.sampleBy[target]
        startOffset = SelfTest.liveOffset(scroll)
        inset = startOffset - (startSample?.offset ?? startOffset)
        running = true
        watchLoading()
        watchRows()
        let link = scroll.displayLink(target: self, selector: #selector(displayFrame(_:)))
        link.add(to: .main, forMode: .common)
        self.link = link
        let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.timerFired() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        await withCheckedContinuation { done = $0 }
    }

    private func now() -> Double {
        Double(DispatchTime.now().uptimeNanoseconds - clock.uptimeNanoseconds) / 1e6
    }

    @objc private func displayFrame(_ link: CADisplayLink) {
        lastLink = now()
        onFrame()
    }

    private func timerFired() {
        let at = now()
        if at - (lastLink ?? 0) > Self.linkLostMs { onFrame() }
    }

    /// One frame: measure what is on screen, then turn the wheel.
    private func onFrame() {
        guard running else { return }
        let at = now()
        if let lastStep, at - lastStep < Self.minFrameMs { return }
        let since = lastStep.map { at - $0 } ?? 0
        lastStep = at
        SelfTest.layOut(scroll)
        let t = transcript
        let offset = SelfTest.liveOffset(scroll) - inset
        let viewHeight =
            probe.sampleBy[target]?.viewHeight ?? Double(scroll.contentView.bounds.height)
        let tops = probe.viewTops(of: target, offset: offset)
        let drawn = HistoryMeter.Frame(
            at: at, tops: tops, offset: offset, viewHeight: viewHeight,
            firstRows: t.rows.prefix(2).map(\.id), hasEarlier: t.hasEarlier,
            paging: paging.frame(
                at: at, rebases: probe.rebases, first: t.firstIndex, staged: t.stagedCells))
        let gap = HistoryMeter.showsFirst(drawn)
        if pacing {
            paceGaps.add(gap, at: at)
            paceFrames += 1
            if at >= Self.paceTime * 1000 {
                // G2's speed for long enough: a step a frame from here.
                paceGaps.close(at: at)
                pacing = false
                pacePages = pages.ms.count
            }
        } else {
            fastGaps.add(gap, at: at)
        }
        // Every cell held, and the first one's row at or below the view's top edge (or the
        // view at the content's top): done.
        let firstTop = t.rows.first.flatMap { tops[$0.id] }
        if !t.hasEarlier && ((firstTop ?? -1) >= 0 || offset <= 0.5) {
            meter.add(drawn, wheel: 0)
            return finish(at: at)
        }
        if at > limitMs {
            meter.add(drawn, wheel: 0)
            problem =
                "the first cell was not reached in \(Int(limitMs / 1000)) s (the first held "
                + "is \(t.firstIndex) of \(t.totalCells), \(meter.moving) of \(meter.frames) "
                + "frames moved; \(SelfTest.found(scroll, target, probe: probe)))"
            return finish(at: at)
        }
        if meter.frames == Self.checkAfter, let why = notMoving() {
            meter.add(drawn, wheel: 0)
            problem = why
            return finish(at: at)
        }
        let wheel = pacing ? paced.step(after: since) : step
        if wheel > 0 {
            SelfTest.wheel(scroll, up: wheel)
            SelfTest.layOut(scroll)
        }
        let (worst, estimate) = (meter.worst, meter.estimateWorst)
        meter.add(drawn, wheel: wheel)
        if meter.worst != worst {
            notesAtWorst = [meter.worst?.words ?? "", probe.laidOut()] + probe.trace.suffix(12)
        }
        if meter.estimateWorst != estimate {
            notesAtEstimate =
                [meter.estimateWorst?.words ?? "", probe.laidOut()] + probe.trace.suffix(12)
        }
    }

    /// After `checkAfter` frames, why the wheel has not moved the transcript, or nil.
    private func notMoving() -> String? {
        let now = SelfTest.liveOffset(scroll)
        let f = { (v: Double) in String(format: "%.1f", v) }
        if meter.moving == 0 {
            return "the wheel moved nothing in \(meter.frames) frames (the scroll view's top "
                + "\(f(startOffset)) → \(f(now)); \(SelfTest.found(scroll, target, probe: probe)))"
        }
        if let start = startSample, let s = probe.sampleBy[target],
            abs(s.offset - start.offset) < 1, abs(s.contentHeight - start.contentHeight) < 1
        {
            return "the wheel moved the scroll view (its top \(f(startOffset)) → \(f(now))) "
                + "and the transcript measured no move: \(SelfTest.found(scroll, target, probe: probe))"
        }
        return nil
    }

    private func finish(at time: Double) {
        paceGaps.close(at: time)
        fastGaps.close(at: time)
        if pacing { pacePages = pages.ms.count }
        running = false
        link?.invalidate()
        link = nil
        timer?.invalidate()
        timer = nil
        done?.resume()
        done = nil
    }

    /// A page is asked for when `isLoadingEarlier` becomes true: told before it changes, so
    /// a false value then is one about to become true.
    private func watchLoading() {
        guard running else { return }
        let t = transcript
        withObservationTracking {
            _ = t.isLoadingEarlier
        } onChange: { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                if !t.isLoadingEarlier { self.pages.requested(at: self.now()) }
                DispatchQueue.main.async { MainActor.assumeIsolated { self.watchLoading() } }
            }
        }
    }

    /// A page's rows are in when the rows change with an earlier first cell: told before the
    /// rows change, after the page's cells went in (the regroup assigns the rows last).
    private func watchRows() {
        guard running else { return }
        let t = transcript
        withObservationTracking {
            _ = t.rows
        } onChange: { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                if t.firstIndex < self.lastFirst {
                    self.lastFirst = t.firstIndex
                    self.pages.arrived(at: self.now())
                }
                DispatchQueue.main.async { MainActor.assumeIsolated { self.watchRows() } }
            }
        }
    }
}

/// What the transcript's `prepare` cut off the main thread for each fetched page, by cell
/// index: a fetched message drawn with other segments was cut on the main thread after all.
final class PreparedCuts: @unchecked Sendable {
    private let lock = NSLock()
    private var byIndex: [Int: ObjectIdentifier] = [:]

    /// The transcript's `prepare`, wrapped so what it returns is noted. Without one, every
    /// fetched message drawn is cut on the main thread.
    @MainActor func install(on t: TranscriptModel) {
        guard let inner = t.prepare else { return }
        t.prepare = { [self] cells in
            let cut = await inner(cells)
            note(cut)
            return cut
        }
    }

    private func note(_ cut: [Int: any AnyObject & Sendable]) {
        lock.withLock {
            for (index, drawn) in cut { byIndex[index] = ObjectIdentifier(drawn) }
        }
    }

    private func prepared(_ index: Int) -> ObjectIdentifier? {
        lock.withLock { byIndex[index] }
    }

    /// The assistant messages fetched (before the cell `first`) that are drawn with
    /// segments `prepare` did not make.
    @MainActor func cutOnMain(_ t: TranscriptModel, before first: Int) -> Int {
        t.cells.filter { cell in
            guard cell.index < first, cell.kind == .assistant, let drawn = cell.drawn else {
                return false
            }
            return prepared(cell.index) != ObjectIdentifier(drawn)
        }.count
    }
}
