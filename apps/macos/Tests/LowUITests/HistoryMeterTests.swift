import Foundation
import Testing

@testable import LowUI

// The self-test's `history` case measures each frame of a scroll through a long transcript
// with `HistoryMeter`: the arithmetic, with made-up frames. Opens no window.

@Suite("The history case's measurements")
struct HistoryMeterTests {
    /// A frame at `at` ms with rows laid out at `tops`, in a view 600 high, whose first row
    /// held is 0 and second 1.
    func frame(
        _ at: Double, _ tops: [Int: Double], earlier: Bool = true, first: [Int] = [0, 1]
    ) -> HistoryMeter.Frame {
        HistoryMeter.Frame(
            at: at, tops: tops, viewHeight: 600, firstRows: first, hasEarlier: earlier)
    }

    @Test("rows that move down by the wheel's move drift by nothing")
    func steady() {
        var m = HistoryMeter()
        // Rows 40 and 41 laid out; the wheel moves the view up 600 a frame.
        m.add(frame(0, [40: 20, 41: 500]), scrolled: 600)
        m.add(frame(16, [39: -200, 40: 620, 41: 1100]), scrolled: 600)
        m.add(frame(33, [38: -100, 39: 400, 40: 1220]), scrolled: 0)
        #expect(m.drift == 0)
        #expect(m.driftFrame == nil)
        #expect(m.frames == 3)
        #expect(m.intervals == [16, 17])
        #expect(m.hitch == 17)
        #expect(m.gapFrames == 0)
    }

    @Test("a page that shifts what is read is drift, whatever the content offset did")
    func page() {
        var m = HistoryMeter()
        m.add(frame(0, [40: 20, 41: 500]), scrolled: 600)
        // A page went in above; the view kept the place but for 3 pt.
        m.add(frame(16, [40: 623, 41: 1103]), scrolled: 600)
        #expect(abs(m.drift - 3) < 1e-9)
        #expect(m.driftFrame == 1)
        // A frame in which the page's height was not taken back at all.
        m.add(frame(33, [40: 1223 + 4000]), scrolled: 0)
        #expect(abs(m.drift - 4000) < 1e-9)
        #expect(m.driftFrame == 2)
    }

    @Test("the wheel cut short at the top: only the move it made is expected")
    func clamped() {
        var m = HistoryMeter()
        // 250 pt from the top: the wheel moved the view 250, not 600.
        m.add(frame(0, [0: -234, 1: 166]), scrolled: 250)
        m.add(frame(16, [0: 16, 1: 416]), scrolled: 0)
        #expect(m.drift == 0)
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
        // Nothing in common: no drift can be told.
        #expect(HistoryMeter.anchor([4: 10], [9: 10]) == nil)
        var m = HistoryMeter()
        m.add(frame(0, [4: 10]), scrolled: 600)
        m.add(frame(16, [9: 10]), scrolled: 600)
        #expect(m.drift == 0)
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
        m.add(frame(0, [0: -900, 1: -10, 2: 300]), scrolled: 600)
        m.add(frame(16, [0: -300, 1: 590, 2: 900]), scrolled: 600)
        m.add(frame(33, [0: 300, 1: 1190]), scrolled: 0)
        m.add(frame(50, [0: 300, 1: 1190], earlier: false), scrolled: 0)
        #expect(m.gapFrames == 2)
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
}
