import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

// Earlier history (ui-spec 5.19, 7.6; plan 3.3). Two suites open no window and run
// anywhere: the tracker's arithmetic for keeping the place read across a page, with an
// AppKit scroll view that is in no window, and the markdown cut off the main thread. The
// third, `TranscriptHistoryTests`, opens windows and runs on CI only.

/// The tracker holds the place read across a page: the view moves by exactly as much as
/// the rows read moved in the content, however often the lazy stack places them, and the
/// user's scrolling meanwhile stands; a view on the end stays on it; a kept screen shown
/// again is where it was left.
@MainActor
@Suite("The place read is held across a page")
struct ScrollTrackerRebaseTests {
    /// The scroll views the trackers hold weakly, as SwiftUI holds the real one.
    let held = Held()

    final class Held {
        var views: [NSScrollView] = []
    }

    final class Flipped: NSView {
        override var isFlipped: Bool { true }
    }

    /// The top in the column of a row `at` points below the view's top edge, the view's top
    /// being 3,000 below the content's.
    func top(_ at: Double) -> CGFloat {
        CGFloat(3000 + at) - TranscriptColumn.edge
    }

    /// A tracker with an AppKit scroll view in no window over a document 200,000 high, its
    /// view's top at 3,000, a column 100,000 high, and rows 4, 5 and 6 laid out 84 above
    /// the view's top edge, 6 below it and 216 below it. Its rebases last until a test ends
    /// them: a loaded runner's sleeps outlast the quiet time (`ends` tests the timers).
    func tracker() -> ScrollTracker {
        let tracker = ScrollTracker()
        tracker.rebaseQuiet = .seconds(60)
        tracker.rebaseLongest = .seconds(60)
        let scrollView = NSScrollView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        held.views.append(scrollView)
        scrollView.documentView = Flipped(
            frame: NSRect(x: 0, y: 0, width: 800, height: 200_000))
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: 3000))
        tracker.scrollView = scrollView
        tracker.viewport = 600
        column(tracker, 100_000)
        tracker.rowMoved(4, top: top(-84))
        tracker.rowMoved(5, top: top(6))
        tracker.rowMoved(6, top: top(216))
        return tracker
    }

    /// The column is `height` high now.
    func column(_ tracker: ScrollTracker, _ height: CGFloat) {
        let offset = tracker.scrollView?.contentView.bounds.origin.y ?? 0
        tracker.content = CGRect(x: 0, y: -offset, width: 800, height: height)
    }

    /// Where the scroll view has the view's top.
    func offset(_ tracker: ScrollTracker) -> Double {
        Double(tracker.scrollView?.contentView.bounds.origin.y ?? .nan)
    }

    /// The scroll view moves the view by itself: SwiftUI's anchor, or the user's wheel.
    func scroll(_ tracker: ScrollTracker, to y: Double) {
        tracker.scrollView?.contentView.scroll(to: NSPoint(x: 0, y: y))
    }

    /// Turns until `condition` holds, at most ten seconds: timers fire late while window
    /// tests hold the main actor alongside.
    func eventually(_ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(10)
        while !condition() && Date() < end { try await Task.sleep(for: .milliseconds(10)) }
    }

    /// The main queue's next turns: the first look waits for the page's own layout to be
    /// over. Long enough for a few turns when window tests hold the main actor alongside
    /// (the fixture's timers are long, so nothing ends meanwhile).
    func later() async throws {
        for _ in 0..<10 { try await Task.sleep(for: .milliseconds(20)) }
    }

    @Test("a view still blank after its nudge places itself by a row, twice at most")
    func stillBlank() async throws {
        let tracker = ScrollTracker()
        let scrollView = NSScrollView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        held.views.append(scrollView)
        scrollView.documentView = Flipped(
            frame: NSRect(x: 0, y: 0, width: 800, height: 40_000))
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: 39_400))
        tracker.scrollView = scrollView
        tracker.viewport = 600
        column(tracker, 40_000)
        var placed = 0
        tracker.stillBlank = { placed += 1 }
        // No row laid out in the view: nudged, then placed by a row.
        tracker.nudgeIfBlank(rowsExist: true)
        try await eventually { placed == 1 }
        #expect(placed == 1)
        #expect(offset(tracker) == 39_400, "the nudge puts the view back")
        tracker.nudgeIfBlank(rowsExist: true)
        try await eventually { placed == 2 }
        // Twice at most until rows are laid out again.
        tracker.nudgeIfBlank(rowsExist: true)
        try await later()
        #expect(placed == ScrollTracker.maxPlacedByRow)
        // A row laid out: not blank, nothing is done.
        tracker.placedByRow = 0
        tracker.rowMoved(7, top: top(10))
        tracker.nudgeIfBlank(rowsExist: true)
        try await later()
        #expect(placed == 2)
    }

    @Test("nothing in view: no row alive lies in the view's range, by its last top and height")
    func nothingInView() {
        let tracker = tracker()
        // Rows 4, 5 and 6 are in the view.
        #expect(!tracker.nothingInView)
        for id in [4, 5, 6] { tracker.rowLeft(id) }
        // A row kept alive 30,000 above the view, 200 high: nothing in view.
        tracker.rowMoved(9, top: top(-30_000))
        tracker.heights[9] = 200
        #expect(tracker.nothingInView)
        // As tall as that, it reaches into the view.
        tracker.heights[9] = 30_100
        #expect(!tracker.nothingInView)
        // Its height unknown: taken as reaching it.
        tracker.heights[9] = nil
        #expect(!tracker.nothingInView)
    }

    @Test("the arithmetic: a row's place, the first look's choice, the place kept")
    func arithmetic() {
        let edge = Double(TranscriptColumn.edge)
        #expect(ScrollTracker.view(top: 1000, live: 900, inset: 0) == edge + 100)
        #expect(ScrollTracker.offset(top: 1000, at: edge + 100, inset: 0) == 900)
        #expect(ScrollTracker.offset(top: 1000, at: edge + 100, inset: 12) == 912)
        // The row read first: at or below the top edge; else the nearest above it.
        #expect(ScrollTracker.anchor([3: -40, 4: 10, 5: 300]) == 4)
        #expect(ScrollTracker.anchor([3: -40, 7: -300]) == 3)
        #expect(ScrollTracker.anchor([:]) == nil)
        // The first look: a row laid out says how far the rows read moved, whatever the
        // column did; with none laid out, the column's growth stands in.
        #expect(ScrollTracker.firstShift(row: 4010, grew: 4000) == 4010)
        #expect(ScrollTracker.firstShift(row: 40, grew: -24_641) == 40)
        #expect(ScrollTracker.firstShift(row: nil, grew: 47_042) == 47_042)
        #expect(ScrollTracker.firstShift(row: nil, grew: 0) == nil)
        #expect(ScrollTracker.firstShift(row: 4000, grew: nil) == 4000)
        #expect(ScrollTracker.firstShift(row: -120, grew: -120) == -120)
        // Kept by the scroll view: it moved by the shift, to within a point or 1 %.
        #expect(ScrollTracker.kept(4000, moved: 4000))
        #expect(ScrollTracker.kept(4000, moved: 3970))
        #expect(!ScrollTracker.kept(4000, moved: 0))
        #expect(!ScrollTracker.kept(4000, moved: -600))
        #expect(ScrollTracker.kept(60, moved: 59.5))
        #expect(!ScrollTracker.kept(60, moved: 30))
    }

    @Test("a rebase remembers where the rows laid out are, and holds by the one read first")
    func remembers() {
        let t = tracker()
        t.beginRebase(following: false)
        #expect(t.rebase?.place.views == [4: -84, 5: 6, 6: 216])
        #expect(t.rebase?.place.anchor == 5)
        #expect(t.rebase?.kind == .page && t.rebase?.end == false)
    }

    @Test("a page the scroll view did not follow moves the view down by its height")
    func applied() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The page is laid out: the rows are 4,000 lower, the offset is as it was.
        column(t, 104_000)
        t.rowMoved(5, top: top(6) + 4000)
        #expect(offset(t) == 3000)
        try await later()
        #expect(offset(t) == 7000)
        #expect(t.placements == [7000])
        // The other rows report the same: nothing more moves.
        t.rowMoved(6, top: top(216) + 4000)
        t.rowMoved(4, top: top(-84) + 4000)
        #expect(offset(t) == 7000)
        #expect(t.rebase?.moves == 1)
    }

    @Test("a page the scroll view kept the place across moves nothing")
    func kept() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        scroll(t, to: 7000)
        column(t, 104_000)
        t.rowMoved(5, top: top(6) + 4000)
        try await later()
        #expect(offset(t) == 7000)
        #expect(t.rebase?.moves == 0)
    }

    @Test("rows the stack places twice: the view follows the row each time, not the column")
    func placedTwice() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The column grew by thousands as the stack estimated other rows anew; the row read
        // moved 1,074.5: the view moves by the row's move.
        column(t, 147_042)
        t.rowMoved(5, top: top(6) + 1074.5)
        try await later()
        #expect(offset(t) == 4074.5)
        // In the next layout it goes 4 lower: the view follows by those 4.
        t.rowMoved(5, top: top(6) + 1078.5)
        #expect(offset(t) == 4078.5)
        #expect(t.rebase?.moves == 2)
    }

    @Test("the wheel's steps while a page goes in stand: the view moves by the rows' shift only")
    func wheelStands() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The wheel takes the view up 600 while the page goes in.
        scroll(t, to: 2400)
        column(t, 104_000)
        t.rowMoved(5, top: top(6) + 4000)
        try await later()
        #expect(offset(t) == 6400)
        // Up 600 more; the rows above the one read are measured and it moves 4 lower.
        scroll(t, to: 5800)
        t.rowMoved(5, top: top(6) + 4004)
        #expect(offset(t) == 5804)
    }

    @Test("rows the user scrolled out of view move nothing; nothing is scrolled to")
    func scrolledAway() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        column(t, 104_000)
        t.rowMoved(5, top: top(6) + 4000)
        try await later()
        #expect(offset(t) == 7000)
        // The wheel takes the view far up: the rows read leave the layout.
        scroll(t, to: 1000)
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        try await later()
        #expect(offset(t) == 1000)
        #expect(t.rebase?.moves == 1)
    }

    @Test("rows that left in the page's own layout: the column's growth, then a row back")
    func lostInLayout() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The scroll view kept its offset, so the rows went below the view and out of the
        // layout; the column grew by the piece as the stack estimated it.
        column(t, 104_000)
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        try await later()
        #expect(offset(t) == 7000)
        // The row read first is laid out again, 4 lower than the estimate: followed.
        t.rowShown(5)
        t.rowMoved(5, top: top(6) + 4004)
        #expect(offset(t) == 7004)
    }

    @Test("the wheel's steps stand when the rows read left the layout")
    func lostKeepsWheel() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The wheel took the view up 600 as the piece went in, and the rows read left.
        scroll(t, to: 2400)
        column(t, 104_000)
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        try await later()
        #expect(offset(t) == 6400)
        // Laid out again where the column said: nothing more moves.
        t.rowShown(5)
        t.rowMoved(5, top: top(6) + 4000)
        #expect(offset(t) == 6400)
    }

    @Test("rows read gone before a piece's first look: the view moves by what a cell has moved")
    func lostPiece() async throws {
        let t = tracker()
        t.cellHeight = 87
        t.beginRebase(following: false)
        t.rebase?.pieceCells = 10
        // The column grew by more than the piece (rows estimated anew); the wheel carried
        // the rows read out of the view before the first look.
        column(t, 101_214)
        scroll(t, to: 2400)
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        try await later()
        #expect(offset(t) == 2400 + 870)
    }

    @Test("a row not placed in the latest layout is not where it says")
    func stale() {
        let t = tracker()
        t.rowMoved(4, top: top(-84), in: RowLayout(offset: 3000))
        t.rowMoved(5, top: top(6), in: RowLayout(offset: 3000))
        // The view scrolled: row 5 is placed again, row 4 is kept but not placed again.
        t.rowMoved(5, top: top(6), in: RowLayout(offset: 2900))
        #expect(t.placed(5) && !t.placed(4))
        #expect(t.currentPlace().views.keys.contains(5))
        #expect(!t.currentPlace().views.keys.contains(4))
    }

    @Test("a page goes in by pieces sized to the view; each ends after its first look")
    func pieces() async throws {
        let t = tracker()
        // Before any piece: the content's height per cell held, 100,000 over 500; at most
        // 100.
        #expect(t.pieceLimit(cellsHeld: 500) == 2)
        #expect(t.pieceLimit(cellsHeld: 5000) == 27)
        #expect(t.pieceLimit(cellsHeld: 500_000) == 100)
        t.beginRebase(following: false)
        t.rebase?.pieceCells = 3
        t.rebase?.morePieces = true
        // The piece moved the rows read 270 (the column grew by other than that).
        column(t, 100_900)
        t.rowMoved(5, top: top(6) + 270)
        try await later()
        #expect(offset(t) == 3270)
        // 90 a cell: the next piece holds 600 × 0.9 / 90 = 6 cells.
        #expect(t.cellHeight == 90)
        #expect(t.pieceLimit(cellsHeld: 500) == 6)
        // More of the page waits: this piece's hold is over at once, not after the quiet
        // time, and the next sample is rebased.
        #expect(t.rebase == nil && t.rebasedNext)
    }

    @Test("what leaves above, a trim or the sentinel, moves the view up by its height")
    func negative() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        column(t, 99_880)
        t.rowMoved(5, top: top(6) - 120)
        try await later()
        #expect(offset(t) == 2880)
    }

    @Test("a rebase that keeps being moved stops after its most moves")
    func mostMoves() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        t.rowMoved(5, top: top(6) + 100)
        try await later()
        for i in 2...ScrollTracker.rebaseMostMoves + 1 {
            t.rowMoved(5, top: top(6) + 100 * CGFloat(i))
        }
        #expect(t.rebase == nil && t.rebasedNext)
        #expect(offset(t) == 3000 + 100 * Double(ScrollTracker.rebaseMostMoves))
    }

    @Test("a view on the end holds the end, not a row")
    func end() {
        let t = tracker()
        t.beginRebase(following: true)
        #expect(t.rebase?.end == true)
        // The page went in above and the scroll view kept its offset: off the end.
        t.rebaseSampled(ScrollSample(offset: 3000, distanceFromEnd: 30_000, viewHeight: 600))
        #expect(offset(t) == 200_000 - 600)
        // Rows reporting move nothing; a sample on the end neither.
        t.rowMoved(5, top: top(6) + 1074.5)
        t.rebaseSampled(ScrollSample(offset: 199_400, distanceFromEnd: 0, viewHeight: 600))
        #expect(offset(t) == 200_000 - 600)
        #expect(t.rebase?.moves == 1)
    }

    @Test("a kept screen shown again is where it was left, whatever laid it out meanwhile")
    func shownAgain() async throws {
        let t = tracker()
        t.screenHidden()
        #expect(t.hiddenAt?.anchor == 5 && t.hiddenAt?.offset == 3000)
        // Hidden, the rows above were measured anew and the scroll view moved its offset.
        t.rowMoved(5, top: top(6) + 256.5)
        t.rowMoved(4, top: top(-84) + 256.5)
        scroll(t, to: 3330)
        #expect(offset(t) == 3330)
        t.screenShown(following: false)
        try await later()
        // The row read is back 6 below the view's top.
        #expect(offset(t) == 3256.5)
        #expect(ScrollTracker.view(top: t.tops[5]!, live: offset(t), inset: 0) == 6)
        #expect(t.hiddenAt == nil)
        // Then it is held as for a page: a later shift of the rows is followed.
        t.rowMoved(5, top: top(6) + 260.5)
        #expect(offset(t) == 3260.5)
    }

    @Test("hidden, the rows read are kept where they were in the view as the stack moves them")
    func heldWhileHidden() async throws {
        let t = tracker()
        t.screenHidden()
        // Rows above them estimated again: the rows read move 1,485 up the column.
        t.rowMoved(5, top: top(6) - 1485)
        #expect(offset(t) == 1515)
        t.rowMoved(4, top: top(-84) - 1485)
        t.rowMoved(6, top: top(216) - 1485)
        #expect(offset(t) == 1515)
        // A row it does not remember moves nothing.
        t.rowMoved(9, top: 40)
        #expect(offset(t) == 1515)
        // Shown again: already where it was left; nothing moves.
        t.screenShown(following: false)
        try await later()
        #expect(offset(t) == 1515)
        #expect(ScrollTracker.view(top: t.tops[5]!, live: offset(t), inset: 0) == 6)
    }

    @Test("shown again with the rows read gone from the layout: by the column from the last hold")
    func shownAgainLost() async throws {
        let t = tracker()
        t.screenHidden()
        // Hidden: the rows above came out 1,184 shorter, and the view followed the rows read.
        column(t, 100_000 - 1184)
        t.rowMoved(5, top: top(6) - 1184)
        #expect(offset(t) == 1816)
        // Shown: the stack lays it out anew, the rows above 4,428 taller, and the rows read
        // leave the layout before any reports.
        column(t, 100_000 - 1184 + 4428)
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        t.screenShown(following: false)
        try await later()
        #expect(offset(t) == 1816 + 4428)
        // Laid out again there, where they were in the view: nothing more moves.
        t.rowShown(5)
        t.rowMoved(5, top: top(6) - 1184 + 4428)
        try await later()
        #expect(offset(t) == 6244)
        #expect(ScrollTracker.view(top: t.tops[5]!, live: offset(t), inset: 0) == 6)
    }

    @Test("shown again, a row read laid out again unmoved is held by its last top")
    func shownAgainUnmoved() async throws {
        let t = tracker()
        t.screenHidden()
        t.rowLeft(5)
        t.screenShown(following: false)
        try await later()
        // Something moved the view as it was shown; the row comes back with no new top.
        scroll(t, to: 5000)
        t.rowShown(5)
        try await later()
        #expect(offset(t) == 3000)
    }

    @Test("shown again with no row it remembers laid out: the view's top where it was held")
    func shownAgainNoRow() async throws {
        let t = tracker()
        t.screenHidden()
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        scroll(t, to: 5000)
        t.screenShown(following: false)
        try await later()
        #expect(offset(t) == 3000)
        // A row laid out again where it was in the column: nothing more moves.
        t.rowShown(5)
        try await later()
        #expect(offset(t) == 3000)
        // Shown again following: the end is held; shown with nothing remembered: nothing.
        t.screenHidden()
        t.screenShown(following: true)
        #expect(t.rebase?.end == true && t.rebase?.kind == .back)
        t.rebaseSampled(ScrollSample(offset: 3000, distanceFromEnd: 900, viewHeight: 600))
        #expect(offset(t) == 200_000 - 600)
        t.cancelRebase()
        t.screenShown(following: false)
        #expect(t.rebase == nil)
    }

    @Test("a hold past its first look gives way to the next piece; one before it does not")
    func yields() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        #expect(!t.yieldToPage())
        t.rowMoved(5, top: top(6) + 40)
        try await later()
        #expect(t.yieldToPage() && t.rebase == nil)
        // Holding the end, it gives way at once; a screen shown again does not.
        t.beginRebase(following: true)
        #expect(t.yieldToPage())
        t.screenHidden()
        t.screenShown(following: false)
        #expect(!t.yieldToPage())
        t.cancelRebase()
    }

    @Test("a rebase ends once the layout is still, at the latest after its longest time")
    func ends() async throws {
        #expect(ScrollTracker.rebaseQuietTime == .milliseconds(120))
        let t = tracker()
        t.rebaseQuiet = ScrollTracker.rebaseQuietTime
        t.rebaseLongest = ScrollTracker.rebaseLongestTime
        // Nothing moves: it ends after the quiet time, and the next sample is rebased.
        t.beginRebase(following: false)
        #expect(t.rebase != nil && !t.rebasedNext)
        try await eventually { t.rebase == nil }
        #expect(t.rebase == nil && t.rebasedNext)
        #expect(offset(t) == 3000)

        // Each move starts the quiet time again.
        t.rebasedNext = false
        t.rebaseQuiet = .seconds(3)
        t.beginRebase(following: false)
        t.rowMoved(5, top: top(6) + 4000)
        try await eventually { t.rebase?.moves == 1 }
        #expect(t.rebase?.moves == 1)
        try await eventually { t.rebase == nil }
        #expect(t.rebase == nil && t.rebasedNext)

        // One that keeps moving ends at its longest; its timers end no later one.
        t.rebaseQuiet = .seconds(30)
        t.rebaseLongest = .milliseconds(200)
        t.beginRebase(following: false)
        try await eventually { t.rebase == nil }
        #expect(t.rebase == nil)
        t.beginRebase(following: false)
        t.cancelRebase()
        t.rebaseLongest = .seconds(30)
        t.beginRebase(following: false)
        let serial = t.rebaseSerial
        try await Task.sleep(for: .milliseconds(400))
        #expect(t.rebase?.serial == serial)
        t.cancelRebase()
    }

    @Test("rows report their tops as they are laid out; a row that leaves keeps its last")
    func tops() {
        let t = tracker()
        #expect(t.shown == [4, 5, 6])
        t.rowLeft(5)
        #expect(t.shown == [4, 6])
        #expect(t.tops[5] == top(6))
        // No rebase: a row moving moves nothing.
        t.rowMoved(6, top: 900)
        #expect(offset(t) == 3000)
    }

    @Test("the user's hand on the scroll view clears the app's placements; letting go says so")
    func hand() {
        let t = tracker()
        t.placing(10)
        #expect(!t.hand(true))
        #expect(t.userScrolling && t.placements.isEmpty)
        #expect(!t.hand(true))
        #expect(t.hand(false))
        #expect(!t.userScrolling)
    }
}

/// The model puts a staged page in piece by piece, the cells next to those held first.
@MainActor
@Suite("A page put in by pieces")
struct TranscriptPiecesTests {
    @Test("a staged page goes in a piece at a time; the last piece fetches the next page")
    func pieces() async throws {
        let (host, session) = TranscriptHistoryTests.paged(total: 1200, held: 400)
        let t = session.transcript
        t.commitsThroughView = true
        t.topReached()
        try await waitFor { t.stagedCells > 0 }
        #expect(t.stagedCells == t.pageMax)
        #expect(t.firstIndex == 800)
        // The cells next to the first held go first.
        #expect(t.commitStaged(atMost: 3) == 3)
        #expect(t.firstIndex == 797 && t.stagedCells == t.pageMax - 3)
        #expect(t.cells.first?.index == 797)
        // No next page is asked for while a piece waits.
        #expect(host.params(of: "session.cells").count == 1)
        // The rest at once (what a view that follows takes).
        #expect(t.commitStaged() == t.pageMax - 3)
        #expect(t.stagedCells == 0 && t.firstIndex == 800 - t.pageMax)
    }

    @Test("pieces of a page that no longer fits go nowhere")
    func stale() async throws {
        let (_, session) = TranscriptHistoryTests.paged(total: 1200, held: 400)
        let t = session.transcript
        t.commitsThroughView = true
        t.topReached()
        try await waitFor { t.stagedCells > 0 }
        _ = t.commitStaged(atMost: 2)
        // A rewind: the cells held are replaced, and the page no longer ends next to them.
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: 50,
                cells: (0..<50).map {
                    Cell(index: $0, version: 1, kind: .notice, level: .info, text: "n \($0)")
                }, status: Status(model: "m")))
        #expect(t.commitStaged(atMost: 2) == 0)
        #expect(t.stagedCells == 0)
    }

    /// Turns the main queue until `condition` holds, at most ten seconds (window tests can
    /// hold the main actor alongside for long stretches).
    func waitFor(_ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(10)
        while !condition() && Date() < end { try await Task.sleep(for: .milliseconds(5)) }
        #expect(condition())
    }
}

/// A fetched page's messages are cut into segments off the main thread, and the view takes
/// them as its own.
@MainActor
@Suite("Markdown cut off the main thread")
struct MarkdownPrepareTests {
    nonisolated static let blocks: [Block] = [
        Block(.heading(level: 2), [Span("Done")]),
        Block(
            .paragraph,
            [Span("It reads "), Span("numbers", .bold), Span(" and "), Span("signs", .code)]),
        Block(.item(depth: 0, marker: "•"), [Span("one")]),
        Block(.item(depth: 1, marker: "2."), [Span("two", .italic)]),
        Block(.quote, [Span("quoted")]),
        Block(.code(lang: "rust"), [Span("let", c: .keyword), Span(" x = 1;")]),
        Block(.row(header: true, cells: [[Span("input")], [Span("time")]])),
        Block(.row(header: false, cells: [[Span("1 KB")], [Span("2.07 µs")]])),
        Block(.rule),
        Block(.paragraph, [Span("See "), Span("docs", .link, href: "https://x.org")]),
    ]

    @Test("the segments are the same on the main actor and off it")
    func sameOffMain() async {
        for look in [Look(), Look(density: .compact, textScale: 1.2), Look(lowMemory: true)] {
            let main = MarkdownRenderer(look: look).segments(Self.blocks)
            let off = await Task.detached {
                MarkdownRenderer(look: look).segments(MarkdownPrepareTests.blocks)
            }.value
            #expect(main == off)
            #expect(!main.isEmpty)
        }
    }

    @Test("prepare cuts the assistant messages of a page, as the view would read them")
    func prepare() async throws {
        let look = Look()
        let cells = [
            Cell(index: 40, version: 3, kind: .user, text: "Go", item: 1),
            Cell(index: 41, version: 7, kind: .assistant, blocks: Self.blocks),
            Cell(index: 42, version: 1, kind: .notice, level: .info, text: "note"),
        ]
        let drawn = await DrawnMarkdown.prepare(look)(cells)
        #expect(Set(drawn.keys) == [41])
        let cut = try #require(drawn[41] as? DrawnMarkdown)
        #expect(cut.version == 7 && !cut.streaming && cut.blocks == Self.blocks.count)
        #expect(cut.look == look)
        #expect(cut.segments == MarkdownRenderer(look: look).segments(Self.blocks))
    }
}

/// A page of earlier messages in a window: what is read stays where it is, a view on the
/// end stays there, following, and the top sentinel fetches. These open windows: CI only.
@MainActor
@Suite("Earlier history in a window")
struct TranscriptHistoryTests {
    /// A session of `total` cells of very different heights, the last `held` of them held,
    /// whose host answers `session.cells` from all of them.
    static func paged(
        total: Int = 1200, held: Int = 400, id: SessionID = "s", preloads: Bool = false
    ) -> (FakeHost, SessionModel) {
        let all = (0..<total).map { (i: Int) -> Cell in
            switch i % 4 {
            case 0:
                let lines = (0...(i * 7 % 30)).map { "line \($0) of \(i)" }
                return Cell(
                    index: i, version: 1, kind: .user, text: lines.joined(separator: "\n"),
                    item: ItemID(i))
            case 2:
                return Cell(
                    index: i, version: 1, kind: .assistant,
                    blocks: (0...(i % 5)).map {
                        Block(.paragraph, [Span("answer \(i), part \($0)")])
                    })
            default:
                return Cell(index: i, version: 1, kind: .notice, level: .info, text: "notice \(i)")
            }
        }
        let host = FakeHost()
        host.on(RPC.SessionCells.self) { query in
            CellList(cells: Array(all.filter { $0.index < query.before }.suffix(query.limit)))
        }
        let session = SessionModel(id: id, client: host, env: .testing(preloads: preloads))
        session.reset(
            SessionState(
                id: id, cwd: "/p", totalCells: total, cells: Array(all.suffix(held)),
                status: Status(model: "m")))
        return (host, session)
    }

    /// The transcript in a window that draws, on macOS 14's way or the newer one, gliding or
    /// not, at its end; `probe` sees it.
    func shown(_ t: TranscriptModel, _ probe: TranscriptProbe, byRow: Bool, glides: Bool) async
        -> HostedView
    {
        let hosted = HostedView(
            TranscriptView(model: t)
                .environment(\.transcriptGlidesAnyway, glides)
                .environment(\.transcriptScrollsByRow, byRow)
                .environment(\.transcriptProbe, probe),
            height: 600, onScreen: true)
        await hosted.turn(20)
        t.jumpToLatest()
        await settle(hosted)
        return hosted
    }

    /// Turns until the view has stood still for 30 of them and no page is on its way, at
    /// most 4 seconds scaled by `Slowdown`.
    func settle(_ hosted: HostedView, _ t: TranscriptModel? = nil) async {
        var last = hosted.offset
        var still = 0
        let end = Date().addingTimeInterval(Slowdown.seconds(4))
        while (still < 30 || t?.isLoadingEarlier == true) && Date() < end {
            await hosted.turn(1)
            still = abs(hosted.offset - last) < 0.01 ? still + 1 : 0
            last = hosted.offset
        }
    }

    /// What the probe saw, for a check that tripped: the rows laid out and where, then the
    /// last samples and what each rebase did.
    func report(_ what: String, _ probe: TranscriptProbe, _ hosted: HostedView) {
        print(
            "[history] \(what): the scroll view's top at \(hosted.offset), "
                + "\(hosted.distanceFromEnd) from the end; " + probe.laidOut())
        print("[history] \(what), the last samples:\n" + probe.trace.joined(separator: "\n"))
    }

    static let ways: [(byRow: Bool, glides: Bool)] = [
        (false, false), (false, true), (true, false), (true, true),
    ]

    /// Not on CI (`CI` is set there): its runner's windows never draw, and the lazy stack
    /// there drops the row read while a page goes in by pieces, though this passes on a Mac,
    /// drawing or not (`LOW_TEST_NO_DRAW`). The bundled-host self-test still checks drift
    /// around pages there.
    @Test(
        "a page put in while scrolled up moves the row at the top at most 1 pt",
        .disabled(if: ProcessInfo.processInfo.environment["CI"] != nil, "runs on a real Mac only")
    )
    func scrolledUp() async throws {
        for way in Self.ways {
            let probe = TranscriptProbe()
            let (_, session) = Self.paged()
            let t = session.transcript
            let hosted = await shown(t, probe, byRow: way.byRow, glides: way.glides)
            defer { hosted.close() }
            let what = "by row \(way.byRow), glides \(way.glides)"
            await settle(hosted, t)
            // Up a little: off the end, far from the first cell held. Where the window does
            // not draw, rows below can come out shorter than estimated and undo a turn of
            // the wheel (`TranscriptFollowTests.wheelAway`), so again while it follows.
            for _ in 0..<12 where t.follow.following {
                hosted.wheel(300, times: 2)
                await hosted.turn(2)
            }
            await settle(hosted, t)
            #expect(!t.follow.following, "\(what)")
            let first = t.firstIndex
            let rebases = probe.rebases
            let row = try #require(probe.rowAtTop(), "\(what)")
            let before = try #require(probe.viewTop(of: row), "\(what)")
            print("[history] \(what): before the page, row \(row) at \(before); " + probe.laidOut())

            t.topReached()
            #expect(
                await hosted.until(3) { t.firstIndex < first && probe.rebases > rebases },
                "\(what): the page went in")
            // Every turn after it, wherever the row is laid out (U1, U2).
            var worst = 0.0
            var missing = 0
            for _ in 0..<40 {
                await hosted.turn(1)
                if let y = probe.viewTop(of: row) {
                    worst = max(worst, abs(y - before))
                } else {
                    missing += 1
                }
            }
            await settle(hosted, t)
            let after = probe.viewTop(of: row)
            #expect(after != nil, "\(what): row \(row) is no longer laid out")
            if let after {
                #expect(abs(after - before) <= 1, "\(what): row \(row) \(before) → \(after)")
            }
            #expect(!t.follow.following, "\(what)")
            print(
                "[history] \(what): \(probe.rebases - rebases) rebases; row \(row) moved by "
                    + "\((after ?? .nan) - before) pt; on the 40 turns after the page, at most "
                    + "\(worst) pt, not laid out on \(missing)")
            if after.map({ abs($0 - before) > 1 }) ?? true || worst > 1 || missing > 0 {
                report(what, probe, hosted)
            }
        }
    }

    @Test("a page put in while following leaves the view on the end, following, no pill")
    func following() async {
        for way in Self.ways {
            let probe = TranscriptProbe()
            let (_, session) = Self.paged()
            let t = session.transcript
            let hosted = await shown(t, probe, byRow: way.byRow, glides: way.glides)
            defer { hosted.close() }
            let what = "by row \(way.byRow), glides \(way.glides)"
            await settle(hosted, t)
            #expect(t.follow.following, "\(what)")
            let first = t.firstIndex
            let rebases = probe.rebases

            t.topReached()
            var pill = false
            var stopped = false
            let end = Date().addingTimeInterval(Slowdown.seconds(3))
            while !(t.firstIndex < first && probe.rebases > rebases) && Date() < end {
                await hosted.turn(1)
                pill = pill || t.pill != nil
                stopped = stopped || !t.follow.following
            }
            #expect(t.firstIndex < first, "\(what): the page went in")
            for _ in 0..<40 {
                await hosted.turn(1)
                pill = pill || t.pill != nil
                stopped = stopped || !t.follow.following
            }
            await settle(hosted, t)
            await hosted.turn(20)
            // Not blank: the stack estimated the rows put in from the tall ones it had
            // measured, and its column ran on past the rows it lays out.
            let laidOut = probe.liveBy[ObjectIdentifier(t)]?.count ?? 0
            #expect(laidOut > 0, "\(what): no row laid out")
            #expect(abs(hosted.distanceFromEnd) <= 1, "\(what): \(hosted.distanceFromEnd)")
            #expect(t.follow.following && !stopped, "\(what)")
            #expect(!pill && t.pill == nil, "\(what)")
            print(
                "[history] \(what): \(probe.rebases - rebases) rebases; "
                    + "\(hosted.distanceFromEnd) from the end, following \(t.follow.following), "
                    + "stopped on the way \(stopped), pill \(pill)")
            if abs(hosted.distanceFromEnd) > 1 || !t.follow.following || stopped || pill {
                report(what, probe, hosted)
            }
        }
    }

    @Test("a kept session left scrolled up comes back where it was left")
    func keptScrolledUp() async throws {
        for way in Self.ways {
            let probe = TranscriptProbe()
            let (_, left) = Self.paged(id: "left")
            let (_, other) = Self.paged(held: 60, id: "other")
            let t = left.transcript
            let target = ObjectIdentifier(t)
            let shown = KeptPair.Shown()
            let hosted = HostedView(
                KeptPair(first: t, second: other.transcript, shown: shown)
                    .environment(\.transcriptGlidesAnyway, way.glides)
                    .environment(\.transcriptScrollsByRow, way.byRow)
                    .environment(\.transcriptProbe, probe),
                height: 600, onScreen: true)
            defer { hosted.close() }
            let what = "by row \(way.byRow), glides \(way.glides)"
            await hosted.turn(20)
            t.jumpToLatest()
            await settle(hosted, t)
            let scroll = try #require(probe.scrollView(of: target), "\(what): its scroll view")
            // Up, off the end.
            for turn in 0..<12 where turn < 2 || t.follow.following {
                Self.wheel(scroll, 300)
                await hosted.turn(2)
            }
            await settle(hosted, t)
            #expect(!t.follow.following, "\(what)")
            let leftAt = Self.place(probe, target, scroll)
            let row = try #require(HistoryMeter.rowAtTop(leftAt.tops), "\(what)")

            // Another session shown: this one hidden under it and parked, for longer than
            // a page's hold lasts.
            shown.first = false
            await left.park()
            await hosted.turn(80)
            // Back: shown, and shown to the host.
            shown.first = true
            try await left.unpark()
            await settle(hosted, t)
            let back = Self.place(probe, target, scroll)
            let moved = HistoryMeter.placeMoved(
                left: leftAt.tops, offset: leftAt.offset, back: back.tops,
                offsetBack: back.offset)
            #expect(back.tops[row] != nil, "\(what): row \(row) is not laid out")
            #expect(moved.moved <= 1, "\(what): came back \(moved.moved) pt away")
            #expect(!t.follow.following, "\(what)")
            print(
                "[history] \(what): left at \(leftAt.offset) with row \(row) at "
                    + "\(leftAt.tops[row] ?? .nan); back at \(back.offset) with it at "
                    + "\(back.tops[row] ?? .nan): moved \(moved.moved) by \(moved.rows) rows")
            if moved.moved > 1 || back.tops[row] == nil {
                print("[history] \(what), the last notes:\n" + probe.trace.joined(separator: "\n"))
            }
        }
    }

    /// The scroll view's offset and the rows laid out with their tops in the view.
    static func place(_ probe: TranscriptProbe, _ target: ObjectIdentifier, _ scroll: NSScrollView)
        -> (offset: Double, tops: [Int: Double])
    {
        let clip = scroll.contentView.bounds
        let offset = Double(clip.origin.y)
        return (offset, probe.viewTops(of: target, offset: offset))
    }

    /// The wheel turned `dy` points towards the top on `scroll`, as `HostedView.wheel` turns
    /// it on the first scroll view it finds.
    static func wheel(_ scroll: NSScrollView, _ dy: Int32) {
        let event = CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: dy, wheel2: 0,
            wheel3: 0)
        if let event, let ns = NSEvent(cgEvent: event) { scroll.scrollWheel(with: ns) }
    }

    @Test("small wheel steps up from the end stop following, after a preload and during one")
    func wheelUpFromEnd() async throws {
        for (step, during) in [(10, false), (50, false), (50, true)] {
            let probe = TranscriptProbe()
            let (_, session) = Self.paged(total: 3000, held: 200, preloads: true)
            let t = session.transcript
            t.preloadGap = .milliseconds(during ? 1 : 50)
            t.preloadDelay = .milliseconds(1)
            let hosted = HostedView(
                TranscriptView(model: t).environment(\.transcriptProbe, probe), height: 600,
                onScreen: true)
            defer { hosted.close() }
            let what = "\(step) pt, \(during ? "during the preload" : "after it")"
            if during {
                // Right after a page of the preload went in.
                _ = await hosted.until(5) { t.cells.count > 200 }
            } else {
                _ = await hosted.until(10) { !t.hasEarlier }
                await settle(hosted, t)
            }
            if !t.follow.following {
                t.jumpToLatest()
                _ = await hosted.until(5) { t.follow.following && !t.follow.gliding }
            }
            #expect(t.follow.following, "\(what)")
            let end = hosted.offset
            for _ in 0..<3 {
                hosted.wheel(Int32(step), times: 1)
                await hosted.turn(1)
            }
            await hosted.turn(20)
            #expect(!t.follow.following, "\(what): still following")
            if during {
                // Off the end (pages going in above move the offset, not that).
                #expect(
                    hosted.distanceFromEnd > 1,
                    "\(what): \(hosted.distanceFromEnd) from the end")
            } else {
                // Rows above and below come out of their estimates as they are laid out:
                // the offset moves with the row read, and content that came out shorter
                // under the view puts it onto the new end, never past it, still not
                // following, rows in view.
                #expect(
                    hosted.distanceFromEnd > -1,
                    "\(what): \(hosted.distanceFromEnd) from the end")
                #expect(
                    !(probe.liveBy[ObjectIdentifier(t)] ?? []).isEmpty,
                    "\(what): no row laid out")
            }
            print(
                "[history] wheel \(what): \(end) → \(hosted.offset), following \(t.follow.following)"
            )
            if t.follow.following || hosted.offset >= end - 1 {
                print("[history] " + probe.trace.suffix(25).joined(separator: "\n"))
            }
        }
    }

    @Test("the top sentinel fetches earlier cells as it appears")
    func sentinel() async throws {
        // Alone: nothing else lays out a row.
        let (host, session) = Self.paged()
        let t = session.transcript
        let hosted = HostedView(TopSentinel(model: t).frame(width: 600), height: 300)
        defer { hosted.close() }
        #expect(await hosted.until(2) { !host.params(of: "session.cells").isEmpty })
        #expect(host.params(of: "session.cells").first?["before"]?.intValue == 800)

        // In the transcript: a session holding three cells shows it at once, and fetches.
        let (few, small) = Self.paged(held: 3)
        let shown = HostedView(
            TranscriptView(model: small.transcript).environment(
                \.transcriptProbe, TranscriptProbe()),
            height: 600)
        defer { shown.close() }
        #expect(await shown.until(2) { !few.params(of: "session.cells").isEmpty })
        #expect(await shown.until(3) { small.transcript.firstIndex < 1197 })
    }

    @Test("no element is named \"Show … earlier messages\"")
    func noButton() async {
        let (_, session) = Self.paged(held: 30)
        let t = session.transcript
        #expect(t.hasEarlier)
        // What assistive technology is told, as the outlines list it: the conversation and
        // its blocks, nothing before the first.
        let outline = TranscriptA11y.outline(t, now: Date())
        #expect(outline.first == TranscriptA11y.conversation.description)
        #expect(!outline.contains { $0.contains("earlier message") }, "\(outline.prefix(3))")
        let parity = ParityOutline.transcript(session, now: Date())
        #expect(parity.first?.role == "list")
        #expect(!parity.contains { $0.name.contains("earlier message") })
        // And the view itself, where the runner builds its accessibility tree (a headless
        // one may build none).
        let hosted = HostedView(TranscriptView(model: t), height: 600)
        defer { hosted.close() }
        await hosted.turn(20)
        let names = Self.names(hosted.host)
        let earlier = names.filter { $0.hasPrefix("Show ") && $0.contains("earlier message") }
        #expect(earlier.isEmpty, "\(earlier)")
        print("[history] the transcript's accessibility tree: \(names.count) names")
    }

    /// Every accessible element's label under `element`, depth first.
    static func names(_ element: Any, depth: Int = 0) -> [String] {
        guard depth < 40, let object = element as? NSAccessibilityProtocol else { return [] }
        var out: [String] = []
        if let label = object.accessibilityLabel(), !label.isEmpty { out.append(label) }
        for child in object.accessibilityChildren() ?? [] {
            out += names(child, depth: depth + 1)
        }
        return out
    }
}

/// Two sessions' transcripts kept as the shell keeps its screens (`KeptScreens`): both in
/// the tree, the one not shown transparent, disabled, hidden from assistive technology and
/// under the other.
private struct KeptPair: View {
    let first: TranscriptModel
    let second: TranscriptModel
    let shown: Shown

    @MainActor @Observable final class Shown {
        var first = true
    }

    var body: some View {
        ZStack {
            screen(first, on: shown.first)
            screen(second, on: !shown.first)
        }
    }

    private func screen(_ t: TranscriptModel, on: Bool) -> some View {
        TranscriptView(model: t)
            .opacity(on ? 1 : 0)
            .allowsHitTesting(on)
            .disabled(!on)
            .accessibilityHidden(!on)
            .zIndex(on ? 1 : 0)
    }
}
