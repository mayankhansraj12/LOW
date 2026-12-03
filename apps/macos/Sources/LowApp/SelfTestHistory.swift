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
// then turns `historyStep` towards the top on every frame of the display until the first
// cell is at the top, the transcript fetching earlier pages by itself as it goes; then
// "Jump to latest" takes it back to the end, and it is held still for two seconds.
//
// - `history_cells`: the session's cells.
// - `history_drift_pt`: the most the row read at the top of the view moved from one frame to
//   the next beyond what the wheel moved the view, whatever went in above it (a page, rows
//   measured for the first time); at most `low_view::selftest::HISTORY_DRIFT_MAX_PT`.
// - `history_gap_frames`: frames in which the row of the first cell held was in view while
//   earlier cells existed (the reader outran the pages); 0 to pass.
// - `history_page_ms_p95`: a page's time from its request (`isLoadingEarlier` set) to its
//   rows in the model (the mounted view commits it); reported, with no limit.
// - `history_hitch_ms`: the longest frame, from one display frame to the next while the
//   wheel turned; at most `HISTORY_HITCH_MAX_MS` in a release build.
// - `history_cuts_main`: fetched messages whose markdown was cut into segments on the main
//   thread, not by the transcript's `prepare` off it; 0 to pass.
// - `history_frames`, `history_pages` (this app's own): frames the wheel turned on, pages
//   that went in.
//
// Frames come from a display link on the transcript's scroll view; where the display gives
// none (a runner whose windows do not draw), a timer stands in at the same rate.

/// What the history case measured.
struct HistoryResult {
    var cells: Int
    var drift: Double
    var gapFrames: Int
    var pageMsP95: Double?
    var hitchMs: Double?
    var cutsMain: Int
    var frames: Int
    var pages: Int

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
    static let historyLimit: Duration = .seconds(150)
    /// The most `history_drift_pt` may be (`low_view::selftest::HISTORY_DRIFT_MAX_PT`).
    nonisolated static let historyDriftMaxPt = 1.0
    /// The most `history_hitch_ms` may be (`low_view::selftest::HISTORY_HITCH_MAX_MS`).
    nonisolated static let historyHitchMaxMs = 50.0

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
        await model.select(id)
        guard model.selection == id, let shown = model.sessions.model(for: id) else {
            return SelfTestCase(name: "history", problem: "the long session did not open")
        }
        let t = shown.transcript
        let target = ObjectIdentifier(t)
        let opened = Date().addingTimeInterval(15)
        while !atEnd(t, probe: probe) && Date() < opened {
            try? await Task.sleep(for: .milliseconds(20))
        }
        guard atEnd(t, probe: probe) else {
            return SelfTestCase(
                name: "history",
                problem: "the long session did not show its end (\(t.cells.count) cells held)")
        }
        guard t.totalCells >= Self.longMinCells else {
            return SelfTestCase(
                name: "history",
                problem: "the long session has \(t.totalCells) cells, not \(Self.longMinCells)")
        }
        await settled(t)
        guard let scroll = transcriptScrollView(of: target) else {
            return SelfTestCase(
                name: "history", problem: "no scroll view under the long session's transcript")
        }

        let cuts = PreparedCuts()
        cuts.install(on: t)
        let first = t.firstIndex
        let drive = HistoryDrive(
            transcript: t, probe: probe, scroll: scroll, step: Self.historyStep,
            limit: Self.historyLimit)
        await drive.run()
        history = HistoryResult(
            cells: t.totalCells, drift: drive.meter.drift, gapFrames: drive.meter.gapFrames,
            pageMsP95: HistoryMeter.p95(drive.pages.ms), hitchMs: drive.meter.hitch,
            cutsMain: cuts.cutOnMain(t, before: first), frames: drive.meter.frames,
            pages: drive.pages.ms.count)
        if let problem = drive.problem {
            return SelfTestCase(name: "history", problem: problem)
        }

        // "Jump to latest" from the first cell.
        t.jumpToLatest()
        let landed = Date().addingTimeInterval(8)
        while !(t.follow.following && atEnd(t, probe: probe)) && Date() < landed {
            try? await Task.sleep(for: .milliseconds(20))
        }
        guard t.follow.following, atEnd(t, probe: probe) else {
            let away = probe.sampleBy[target].map { "\(Int($0.distanceFromEnd)) pt" } ?? "far"
            return SelfTestCase(
                name: "history",
                problem: "the jump from the first cell to the latest ended \(away) from the end")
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

    /// The AppKit scroll view a transcript on screen is drawn in, the one the wheel reaches
    /// over it: of the windows' scroll views as high as the transcript's view, the one under
    /// the middle of that view; else, of them (or of all, when none is that high), the one
    /// whose height, content and offset are nearest the transcript's last sample's. Nil
    /// until the transcript has measured its view.
    func transcriptScrollView(of target: ObjectIdentifier) -> NSScrollView? {
        guard let probe, let sample = probe.sampleBy[target], sample.viewHeight > 0 else {
            return nil
        }
        let all = NSApp.windows.filter(\.isVisible).flatMap { Self.scrollViews(in: $0.contentView) }
        let tall = all.filter { abs(Double($0.contentView.bounds.height) - sample.viewHeight) <= 2 }
        for scroll in tall {
            guard let content = scroll.window?.contentView else { continue }
            let middle = scroll.convert(
                NSPoint(x: scroll.bounds.midX, y: scroll.bounds.midY), to: nil)
            var view = content.hitTest(content.superview?.convert(middle, from: nil) ?? middle)
            while let v = view {
                if let s = v as? NSScrollView, tall.contains(where: { $0 === s }) { return s }
                view = v.superview
            }
        }
        func distance(_ s: NSScrollView) -> Double {
            let height = Double(s.contentView.bounds.height)
            let content = Double(s.documentView?.frame.height ?? 0)
            return abs(height - sample.viewHeight) + abs(content - sample.contentHeight)
                + abs(Self.liveOffset(s) - sample.offset)
        }
        return (tall.isEmpty ? all : tall).min { distance($0) < distance($1) }
    }

    /// Every scroll view with a document under `view`.
    static func scrollViews(in view: NSView?) -> [NSScrollView] {
        guard let view else { return [] }
        var out: [NSScrollView] = []
        if let s = view as? NSScrollView, s.documentView != nil { out.append(s) }
        for sub in view.subviews { out += scrollViews(in: sub) }
        return out
    }

    /// The wheel turned `dy` points towards the top, as a trackpad's continuous scroll
    /// sends it.
    static func wheel(_ scroll: NSScrollView, up dy: Double) {
        let event = CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: Int32(dy),
            wheel2: 0, wheel3: 0)
        if let event, let ns = NSEvent(cgEvent: event) { scroll.scrollWheel(with: ns) }
    }

    /// How far the view's top is below the content's top, as the scroll view has it now.
    static func liveOffset(_ scroll: NSScrollView) -> Double {
        guard let document = scroll.documentView else { return 0 }
        let clip = scroll.contentView.bounds
        return Double(
            document.isFlipped
                ? clip.origin.y : document.frame.height - clip.height - clip.origin.y)
    }
}

/// Turns the wheel `step` points towards the top on every frame of the display until the
/// transcript's first cell is at the top, and measures each frame as it was drawn
/// (`HistoryMeter`): the row tops the probe has for the transcript, in the view the scroll
/// view has now. Each page is timed from its request to its rows in the model.
@MainActor final class HistoryDrive: NSObject {
    let transcript: TranscriptModel
    let probe: TranscriptProbe
    let scroll: NSScrollView
    let step: Double
    private(set) var meter = HistoryMeter()
    private(set) var pages = HistoryMeter.Pages()
    /// Why it stopped before the first cell was at the top.
    private(set) var problem: String?

    /// No more than one step in this many milliseconds: 60 a second on a faster display.
    static let minFrameMs = 12.0
    /// With no frame from the display link for this long, the timer steps instead.
    static let linkLostMs = 100.0
    /// The frame after which the wheel must have moved the transcript.
    static let checkAfter = 30

    private let target: ObjectIdentifier
    private let limitMs: Double
    private let clock = DispatchTime.now()
    /// The scroll view's offset less the samples' (a constant inset).
    private var inset = 0.0
    /// The transcript's sample when it started.
    private var startSample: ScrollSample?
    /// What the wheel moved the view in all, and in how many frames running it moved
    /// nothing with every cell held.
    private var wheeled = 0.0
    private var stuck = 0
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
        startSample = probe.sampleBy[target]
        let live = SelfTest.liveOffset(scroll)
        inset = live - (startSample?.offset ?? live)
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

    /// One frame: measure what the last one put on screen, then turn the wheel.
    private func onFrame() {
        guard running else { return }
        let at = now()
        if let lastStep, at - lastStep < Self.minFrameMs { return }
        lastStep = at
        let t = transcript
        let offset = SelfTest.liveOffset(scroll)
        let viewHeight =
            probe.sampleBy[target]?.viewHeight ?? Double(scroll.contentView.bounds.height)
        let drawn = HistoryMeter.Frame(
            at: at, tops: probe.viewTops(of: target, offset: offset - inset),
            viewHeight: viewHeight, firstRows: t.rows.prefix(2).map(\.id),
            hasEarlier: t.hasEarlier)
        // Every cell held and the wheel moving the view no further: the first is at the top.
        if !t.hasEarlier && (stuck >= 2 || offset - inset <= 0.5) {
            meter.add(drawn, scrolled: 0)
            return finish()
        }
        if at > limitMs {
            meter.add(drawn, scrolled: 0)
            problem =
                "the first cell was not reached in \(Int(limitMs / 1000)) s "
                + "(the first held is \(t.firstIndex) of \(t.totalCells))"
            return finish()
        }
        if meter.frames == Self.checkAfter {
            if wheeled < step {
                problem = "the wheel did not move the long session's transcript"
                return finish()
            }
            if let start = startSample, let s = probe.sampleBy[target],
                abs(s.offset - start.offset) < 1, abs(s.contentHeight - start.contentHeight) < 1
            {
                problem = "the wheel moved a view other than the long session's transcript"
                return finish()
            }
        }
        SelfTest.wheel(scroll, up: step)
        let moved = offset - SelfTest.liveOffset(scroll)
        wheeled += moved
        // At the top with every cell held; not at the sentinel, waiting for a page.
        stuck = moved < 0.5 && !t.hasEarlier ? stuck + 1 : 0
        meter.add(drawn, scrolled: moved)
    }

    private func finish() {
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
