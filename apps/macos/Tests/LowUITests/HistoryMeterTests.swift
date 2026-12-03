import AppKit
import Foundation
import LowModels
import Testing

@testable import LowUI

// The self-test's `history` case measures each frame of a scroll through a long transcript
// with `HistoryMeter`, and the `switch` case where a kept session comes back: the
// arithmetic, with made-up frames. Opens no window.

@Suite("The history case's measurements")
struct HistoryMeterTests {
    /// A frame at `at` ms with the view's top `offset` in the content and rows laid out at
    /// `tops` in a view 600 high, whose first row held is 0 and second 1.
    func frame(
        _ at: Double, _ tops: [Int: Double], offset: Double = 10_000, earlier: Bool = true,
        first: [Int] = [0, 1], paging: Bool = true
    ) -> HistoryMeter.Frame {
        HistoryMeter.Frame(
            at: at, tops: tops, offset: offset, viewHeight: 600, firstRows: first,
            hasEarlier: earlier, paging: paging)
    }

    @Test("rows that move down by the wheel's step drift by nothing")
    func steady() {
        var m = HistoryMeter()
        // Rows 40 and 41 laid out; the wheel moves the view up 600 a frame.
        m.add(frame(0, [40: 20, 41: 500], offset: 10_000), wheel: 600)
        m.add(frame(16, [39: -200, 40: 620, 41: 1100], offset: 9400), wheel: 600)
        m.add(frame(33, [38: -100, 39: 400, 40: 1220], offset: 8800), wheel: 0)
        #expect(m.drift == 0)
        #expect(m.worst == nil)
        #expect(m.moving == 2 && m.stalled == 0 && m.irregular == 0)
        #expect(m.frames == 3)
        #expect(m.intervals == [16, 17])
        #expect(m.hitch == 17)
        #expect(m.gapFrames == 0)
    }

    @Test("a page that shifts what is read is drift; the frame it came in is told")
    func page() throws {
        var m = HistoryMeter()
        m.add(frame(0, [40: 20, 41: 500], offset: 10_000), wheel: 600)
        // 4,000 went in above; the view kept the place but for 3 pt.
        m.add(frame(16, [40: 623, 41: 1103], offset: 13_400), wheel: 600)
        #expect(abs(m.drift - 3) < 1e-9)
        let first = try #require(m.worst)
        #expect(first.frame == 1 && first.row == 40)
        #expect(abs(first.shifted - 4003) < 1e-9)
        // The stack put the page's rows 4,000 lower in its next layout, and nothing took it
        // back: what is read went down the view by that much more than the wheel's step.
        m.add(frame(33, [40: 5223], offset: 12_800), wheel: 0)
        #expect(abs(m.drift - 4000) < 1e-9)
        #expect(m.worst?.frame == 2)
        #expect(m.worst?.words.contains("drift 4000.0") == true)
    }

    @Test("with no page going in, a shift is the stack's estimate: reported apart")
    func estimates() throws {
        var m = HistoryMeter()
        m.add(frame(0, [6: 20, 7: 500], offset: 700, paging: false), wheel: 600)
        // Rows above measured for the first time put row 6 360 pt lower, and nothing took
        // it back: no page was in flight.
        m.add(frame(16, [6: 980, 7: 1460], offset: 100, paging: false), wheel: 0)
        #expect(m.drift == 0 && m.worst == nil)
        #expect(abs(m.estimateDrift - 360) < 1e-9)
        let worst = try #require(m.estimateWorst)
        #expect(worst.frame == 1 && worst.row == 6 && !worst.paging)
        #expect(worst.words.hasSuffix("no page going in"))
        // A page in either frame makes it the transcript's.
        var p = HistoryMeter()
        p.add(frame(0, [6: 20], offset: 10_000, paging: true), wheel: 600)
        p.add(frame(16, [6: 980], offset: 9_760, paging: false), wheel: 0)
        #expect(abs(p.drift - 360) < 1e-9 && p.estimateWorst == nil)
        var q = HistoryMeter()
        q.add(frame(0, [6: 20], offset: 10_000, paging: false), wheel: 600)
        q.add(frame(16, [6: 980], offset: 9_400, paging: true), wheel: 0)
        #expect(abs(q.drift - 360) < 1e-9 && q.estimateWorst == nil)
        #expect(q.worst?.words.hasSuffix("a page going in") == true)
    }

    @Test("a page or a piece began or went in within the hold, or cells wait: paging")
    @MainActor func paging() {
        var p = HistoryMeter.Paging(hold: 1000)
        let frames: [(at: Double, rebases: Int, first: Int, staged: Int, paging: Bool)] = [
            // The first frame sets what is known; nothing waits.
            (0, 3, 4805, 0, false),
            (16, 3, 4805, 0, false),
            // A rebase began.
            (33, 4, 4805, 0, true),
            // Its piece went in with more staged, and for the hold after the last of it.
            (50, 4, 4705, 400, true),
            (900, 4, 4705, 0, true),
            (1050, 4, 4705, 0, true),
            (1051, 4, 4705, 0, false),
            // Cells waiting to go in count without a change.
            (5000, 4, 4705, 100, true),
        ]
        for f in frames {
            let paging = p.frame(at: f.at, rebases: f.rebases, first: f.first, staged: f.staged)
            #expect(paging == f.paging, "at \(f.at)")
        }
        #expect(HistoryMeter.pageHoldMs == 1000)
    }

    @Test("a view that did not move reports no drift, however its rows moved")
    func stalled() {
        var m = HistoryMeter()
        m.add(frame(0, [40: 20, 41: 500], offset: 10_000), wheel: 600)
        // The wheel turned and the view stayed; the rows were placed 617 lower.
        m.add(frame(16, [40: 637, 41: 1117], offset: 10_000), wheel: 600)
        m.add(frame(33, [40: 637, 41: 1117], offset: 10_000), wheel: 600)
        #expect(m.drift == 0 && m.worst == nil)
        #expect(m.stalled == 2 && m.moving == 0)
    }

    @Test("the view moved by other than the step with nothing changed above: irregular")
    func irregular() {
        var m = HistoryMeter()
        m.add(frame(0, [40: 20, 41: 500], offset: 10_000), wheel: 600)
        // Only 300 of the step came in, the rows where the content had them.
        m.add(frame(16, [40: 320, 41: 800], offset: 9700), wheel: 600)
        #expect(m.irregular == 1 && m.moving == 1)
        #expect(m.drift == 0 && m.worst == nil)
    }

    @Test("a page while the place read is held, the row not moving at all: held, not drift")
    func held() {
        var m = HistoryMeter()
        m.add(frame(0, [40: 20, 41: 500], offset: 10_000), wheel: 600)
        // 4,000 went in above and the view went down with it: the wheel's step was taken
        // back with the rest, and the row stayed.
        m.add(frame(16, [40: 20, 41: 500], offset: 14_000), wheel: 600)
        #expect(m.held == 1 && m.moving == 1)
        #expect(m.drift == 0 && m.worst == nil)
    }

    @Test("near the top, where the step may be cut short, nothing is counted")
    func clamped() {
        var m = HistoryMeter()
        // 250 pt from the top: the wheel moved the view 250, not 600.
        m.add(frame(0, [0: -234, 1: 166], offset: 250), wheel: 600)
        m.add(frame(16, [0: 16, 1: 416], offset: 0), wheel: 0)
        #expect(m.drift == 0 && m.irregular == 0)
    }

    @Test("the row followed is the one read first, else the one nearest the top edge")
    func anchor() {
        #expect(HistoryMeter.rowAtTop([3: -40, 4: 10, 5: 300]) == 4)
        #expect(HistoryMeter.rowAtTop([3: -40]) == nil)
        #expect(HistoryMeter.rowAtTop([:]) == nil)
        // Row 4 was read first and is still laid out.
        #expect(HistoryMeter.anchor([3: -40, 4: 10], [3: 560, 4: 610]) == 4)
        // It left the layout: the row nearest the earlier frame's top edge.
        #expect(HistoryMeter.anchor([2: -900, 3: -40, 4: 10], [2: -300, 3: 560]) == 3)
        // One tall row over the view's top edge alone: it is followed.
        #expect(HistoryMeter.anchor([7: -120], [7: 480]) == 7)
        // Nothing in common: no drift can be told.
        #expect(HistoryMeter.anchor([4: 10], [9: 10]) == nil)
        var m = HistoryMeter()
        m.add(frame(0, [4: 10], offset: 10_000), wheel: 600)
        m.add(frame(16, [9: 10], offset: 13_000), wheel: 600)
        #expect(m.drift == 0 && m.worst == nil)
    }

    @Test("the first row held in view while earlier cells exist is a gap frame")
    func gaps() {
        // Its top in view.
        #expect(HistoryMeter.showsFirst(frame(0, [0: 100, 1: 700])))
        // Above the view's top, its end in view.
        #expect(HistoryMeter.showsFirst(frame(0, [0: -400, 1: 50])))
        // Above the view, its end too.
        #expect(!HistoryMeter.showsFirst(frame(0, [0: -900, 1: -10, 2: 300])))
        // Below the view.
        #expect(!HistoryMeter.showsFirst(frame(0, [0: 650, 1: 900])))
        // Not laid out.
        #expect(!HistoryMeter.showsFirst(frame(0, [5: 0, 6: 300])))
        // Laid out across the whole view, the next row not laid out.
        #expect(HistoryMeter.showsFirst(frame(0, [0: -2000], first: [0, 1])))
        // Nothing earlier: the first cell of the session is meant to be seen.
        #expect(!HistoryMeter.showsFirst(frame(0, [0: 100, 1: 700], earlier: false)))

        var m = HistoryMeter()
        m.add(frame(0, [0: -900, 1: -10, 2: 300]), wheel: 600)
        m.add(frame(16, [0: -300, 1: 590, 2: 900]), wheel: 600)
        m.add(frame(33, [0: 300, 1: 1190]), wheel: 0)
        m.add(frame(50, [0: 300, 1: 1190], earlier: false), wheel: 0)
        #expect(m.gapFrames == 2)
    }

    @Test("a kept view's return: by the rows laid out both times, else by the offset")
    func placeMoved() {
        let left: [Int: Double] = [7: -120, 8: 480]
        // The same rows where they were.
        #expect(
            HistoryMeter.placeMoved(left: left, offset: 900, back: left, offsetBack: 900) == (0, 2))
        // One of them 2 pt off; a row laid out only now does not count.
        let back: [Int: Double] = [7: -118, 8: 480, 9: 900]
        #expect(
            HistoryMeter.placeMoved(left: left, offset: 900, back: back, offsetBack: 902) == (2, 2))
        // None laid out both times (the view went to the end): the offset tells.
        #expect(
            HistoryMeter.placeMoved(left: left, offset: 900, back: [40: 10], offsetBack: 2700)
                == (1800, 0))
        #expect(
            HistoryMeter.placeMoved(left: [:], offset: 900, back: [:], offsetBack: 900.5) == (
                0.5, 0
            ))
    }

    @Test("the wheel at a speed: whole points a frame, the rest carried, at most a step")
    func pace() {
        var p = HistoryMeter.Pace(pointsPerSecond: 3000, most: 600)
        #expect(p.step(after: 0) == 0)
        // 60 frames a second: 50 points each.
        #expect(p.step(after: 1000 / 60) == 50)
        // Thirds of a frame: 16.67 points each, whole points now and the rest carried.
        let thirds = (0..<3).map { _ in p.step(after: 1000 / 180) }
        #expect(thirds.allSatisfy { $0 == $0.rounded() && (16...17).contains($0) })
        #expect(abs(thirds.reduce(0, +) - 50) <= 1)
        // A second's stall turns the wheel by a step at most, not 3,000 points.
        #expect(p.step(after: 1000) == 600)
        // Over many frames of any length the speed is kept.
        var q = HistoryMeter.Pace(pointsPerSecond: 3000, most: 600)
        let total = [7.0, 23, 16.7, 41, 3, 33.3, 12, 64].map { q.step(after: $0) }.reduce(0, +)
        #expect(abs(total - 3000 * 0.2) <= 1)
    }

    @Test("runs of frames with the sentinel in view: frames, runs, the longest")
    func stretches() {
        var s = HistoryMeter.Stretches()
        s.add(false, at: 0)
        s.add(true, at: 16)
        s.add(true, at: 33)
        s.add(false, at: 50)
        s.add(true, at: 300)
        s.add(true, at: 316)
        s.add(true, at: 400)
        s.close(at: 520)
        #expect(s.frames == 5 && s.count == 2)
        #expect(s.longest == 220)
        // Closing twice changes nothing.
        s.close(at: 900)
        #expect(s.longest == 220)
    }

    @Test("a jump landed: following, within a point of the end, rows laid out or not")
    func landed() {
        let at = { (d: Double) in ScrollSample(offset: 841_490, distanceFromEnd: d, viewHeight: 632)
        }
        // The run on the laptop: at the end, following, no row laid out yet.
        #expect(HistoryMeter.landed(following: true, at(0)))
        #expect(HistoryMeter.landed(following: true, at(-0.0)))
        #expect(HistoryMeter.landed(following: true, at(0.6)))
        #expect(HistoryMeter.landed(following: true, at(-1)))
        // Short of the end, past it, not following, never measured, no view.
        #expect(!HistoryMeter.landed(following: true, at(675)))
        #expect(!HistoryMeter.landed(following: true, at(-112)))
        #expect(!HistoryMeter.landed(following: false, at(0)))
        #expect(!HistoryMeter.landed(following: true, nil))
        #expect(
            !HistoryMeter.landed(
                following: true, ScrollSample(offset: 0, distanceFromEnd: 0, viewHeight: 0)))
    }

    @Test("p95 is the value at 95 % of the sorted list, as the egui self-test takes it")
    func p95() {
        #expect(HistoryMeter.p95([]) == nil)
        #expect(HistoryMeter.p95([7]) == 7)
        #expect(HistoryMeter.p95((1...20).map(Double.init).reversed()) == 20)
        #expect(HistoryMeter.p95((1...100).map(Double.init)) == 96)
    }

    @Test("a page is timed from its request to its rows; rows with no request are not")
    func pages() {
        var p = HistoryMeter.Pages()
        p.arrived(at: 5)
        p.requested(at: 10)
        // A second request while the first is on its way keeps the first's time.
        p.requested(at: 12)
        p.arrived(at: 42)
        p.requested(at: 100)
        p.arrived(at: 125.5)
        #expect(p.ms == [32, 25.5])
    }

    @Test("the probe's row tops, in a view whose top is at an offset")
    @MainActor func viewTops() {
        let probe = TranscriptProbe()
        let t = ObjectIdentifier(probe)
        probe.top(3, 100, in: t)
        probe.top(4, 400, in: t)
        let tops = probe.viewTops(of: t, offset: 300)
        let edge = Double(TranscriptColumn.edge)
        #expect(tops == [3: edge - 200, 4: edge + 100])
        #expect(probe.viewTops(of: ObjectIdentifier(TranscriptProbe()), offset: 0).isEmpty)
    }

    @Test("the probe keeps the scroll view each transcript found, until it leaves its window")
    @MainActor func scrollViews() {
        let probe = TranscriptProbe()
        let a = ObjectIdentifier(probe)
        let b = ObjectIdentifier(TranscriptProbe.self)
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 80, height: 60))
        probe.found(scroll, in: a)
        #expect(probe.scrollView(of: a) === scroll)
        #expect(probe.scrollView(of: b) == nil)
        // Out of its window: forgotten.
        probe.found(nil, in: a)
        #expect(probe.scrollView(of: a) == nil)
    }
}
