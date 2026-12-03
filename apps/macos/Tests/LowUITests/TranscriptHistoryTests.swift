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

/// The tracker holds the place read across a page: the rows laid out stay where they were
/// in the view, however often the lazy stack places them, and a view on the end stays on it.
@MainActor
@Suite("The place read is held across a page")
struct ScrollTrackerRebaseTests {
    /// The scroll views the trackers hold weakly, as SwiftUI holds the real one, and the
    /// rows the trackers asked to bring into view.
    let held = Held()

    final class Held {
        var views: [NSScrollView] = []
        var revealed: [Int] = []
    }

    final class Flipped: NSView {
        override var isFlipped: Bool { true }
    }

    /// The top in the column of a row `at` points below the view's top edge, the view's top
    /// being 3,000 below the content's.
    func top(_ at: Double) -> CGFloat {
        CGFloat(3000 + at) - TranscriptColumn.edge
    }

    /// A tracker with an AppKit scroll view in no window over a document 100,000 high, its
    /// view's top at 3,000, and rows 4, 5 and 6 laid out 84 above the view's top edge, 6
    /// below it and 216 below it.
    func tracker() -> ScrollTracker {
        let tracker = ScrollTracker()
        let scrollView = NSScrollView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        held.views.append(scrollView)
        scrollView.documentView = Flipped(
            frame: NSRect(x: 0, y: 0, width: 800, height: 100_000))
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: 3000))
        tracker.scrollView = scrollView
        tracker.viewport = 600
        tracker.content = CGRect(x: 0, y: -3000, width: 800, height: 100_000)
        tracker.reveal = { [held] id, _ in held.revealed.append(id) }
        tracker.rowMoved(4, top: top(-84))
        tracker.rowMoved(5, top: top(6))
        tracker.rowMoved(6, top: top(216))
        return tracker
    }

    /// Where the scroll view has the view's top.
    func offset(_ tracker: ScrollTracker) -> Double {
        Double(tracker.scrollView?.contentView.bounds.origin.y ?? .nan)
    }

    /// The scroll view moves the view by itself (SwiftUI's anchor, or the user's hand).
    func scroll(_ tracker: ScrollTracker, to y: Double) {
        tracker.scrollView?.contentView.scroll(to: NSPoint(x: 0, y: y))
    }

    @Test("the arithmetic: a row's place in the view, and the offset that puts it there")
    func arithmetic() {
        let edge = Double(TranscriptColumn.edge)
        #expect(ScrollTracker.view(top: 1000, live: 900, inset: 0) == edge + 100)
        #expect(ScrollTracker.offset(top: 1000, at: edge + 100, inset: 0) == 900)
        #expect(ScrollTracker.offset(top: 1000, at: edge + 100, inset: 12) == 912)
        // The row read first: at or below the top edge; else the nearest above it.
        #expect(ScrollTracker.anchor([3: -40, 4: 10, 5: 300]) == 4)
        #expect(ScrollTracker.anchor([3: -40, 7: -300]) == 3)
        #expect(ScrollTracker.anchor([:]) == nil)
    }

    @Test("a rebase remembers where the rows laid out are, and holds by the one read first")
    func remembers() {
        let t = tracker()
        t.beginRebase(following: false)
        #expect(t.rebase?.views == [4: -84, 5: 6, 6: 216])
        #expect(t.rebase?.anchor == 5)
        #expect(t.rebase?.end == false)
    }

    /// The main queue's next turns: the tracker's first look waits for the page's own
    /// layout to be over.
    func later() async throws {
        try await Task.sleep(for: .milliseconds(50))
    }

    @Test("a page the scroll view did not follow moves the view down by its height")
    func applied() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The page is laid out: the row's top is 4,000 lower, the offset is as it was.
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
        // The bottom anchor kept the place: the offset moved with the page.
        scroll(t, to: 7000)
        t.content = CGRect(x: 0, y: -7000, width: 800, height: 104_000)
        t.rowMoved(5, top: top(6) + 4000)
        try await later()
        #expect(offset(t) == 7000)
        #expect(t.rebase?.moves == 0)
    }

    @Test("the first look: the row's move where it agrees with the column's growth")
    func agrees() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // The column grew by the page; the row moved by that and 10 more (rows above it
        // measured anew): within a view of each other, the row's move is the exact one.
        t.content = CGRect(x: 0, y: -3000, width: 800, height: 104_000)
        t.rowMoved(5, top: top(6) + 4010)
        try await later()
        #expect(offset(t) == 7010)
    }

    @Test("rows the stack places twice, near first and then by its estimates: held each time")
    func placedTwice() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        // In the page's own layout the rows near the view stay close to where they were
        // while the column takes the page's whole height: the column's growth is taken.
        t.content = CGRect(x: 0, y: -3000, width: 800, height: 147_042)
        t.rowMoved(5, top: top(6) + 1074.5)
        try await later()
        #expect(offset(t) == 50_042)
        // In the next layout every row goes where the stack's estimates put it, 4 points
        // off the column's sum: the row's report refines it.
        t.rowMoved(5, top: top(6) + 47_046)
        #expect(offset(t) == 50_046)
        #expect(t.rebase?.moves == 2)
    }

    @Test("with no remembered row laid out, the one read first is brought into view, then held")
    func lost() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        t.rowLeft(4)
        t.rowLeft(5)
        t.rowLeft(6)
        try await later()
        #expect(held.revealed == [5])
        #expect(offset(t) == 3000)
        // A row near it is laid out first: the view is held by that one.
        t.rowMoved(6, top: top(216) + 4000)
        #expect(offset(t) == 7000)
        // Then the row read first, where the others say it is: nothing more moves.
        t.rowShown(5)
        t.rowMoved(5, top: top(6) + 4000)
        try await later()
        #expect(offset(t) == 7000)
        #expect(held.revealed == [5])
    }

    @Test("a remembered row laid out again where it was is held by its last top")
    func cameBack() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        t.rowLeft(5)
        #expect(t.tops[5] == top(6) && !t.shown.contains(5))
        // Something moved the view away meanwhile; the row comes back with no new top.
        scroll(t, to: 5000)
        t.rowShown(5)
        try await later()
        #expect(offset(t) == 3000)
    }

    @Test("the user's scrolling while a page goes in is kept")
    func userScrollKept() async throws {
        let t = tracker()
        _ = t.hand(true)
        t.beginRebase(following: false)
        // The user's hand took the view up 40 while the page went in.
        scroll(t, to: 2960)
        t.rowMoved(5, top: top(6) + 4000)
        try await later()
        #expect(offset(t) == 6960)
    }

    @Test("what leaves above, a trim or the sentinel, moves the view up by its height")
    func negative() async throws {
        let t = tracker()
        t.beginRebase(following: false)
        t.content = CGRect(x: 0, y: -3000, width: 800, height: 99_880)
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
        #expect(t.rebase?.end == true && t.rebase?.views == [:])
        // The page went in above and the scroll view kept its offset: off the end.
        t.rebaseSampled(ScrollSample(offset: 3000, distanceFromEnd: 30_000, viewHeight: 600))
        #expect(offset(t) == 100_000 - 600)
        // Rows reporting move nothing; a sample on the end neither.
        t.rowMoved(5, top: top(6) + 1074.5)
        t.rebaseSampled(ScrollSample(offset: 99_400, distanceFromEnd: 0, viewHeight: 600))
        #expect(offset(t) == 100_000 - 600)
        #expect(t.rebase?.moves == 1)
    }

    @Test("a rebase ends once the layout is still, at the latest after its longest time")
    func ends() async throws {
        #expect(ScrollTracker.rebaseQuietTime == .milliseconds(120))
        let t = tracker()
        // Nothing moves: it ends after the quiet time, and the next sample is rebased.
        t.beginRebase(following: false)
        #expect(t.rebase != nil && !t.rebasedNext)
        try await Task.sleep(for: .milliseconds(500))
        #expect(t.rebase == nil && t.rebasedNext)
        #expect(offset(t) == 3000)

        // Each move starts the quiet time again.
        t.rebasedNext = false
        t.rebaseQuiet = .seconds(1)
        t.beginRebase(following: false)
        t.rowMoved(5, top: top(6) + 4000)
        try await Task.sleep(for: .milliseconds(100))
        #expect(t.rebase?.moves == 1)
        try await Task.sleep(for: .milliseconds(1500))
        #expect(t.rebase == nil && t.rebasedNext)

        // One that keeps moving ends at its longest; its timers end no later one.
        t.rebaseQuiet = .seconds(30)
        t.rebaseLongest = .milliseconds(200)
        t.beginRebase(following: false)
        try await Task.sleep(for: .milliseconds(600))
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
    static func paged(total: Int = 1200, held: Int = 400) -> (FakeHost, SessionModel) {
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
        let session = SessionModel(id: "s", client: host, env: .testing())
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: total, cells: Array(all.suffix(held)),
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

    @Test("a page put in while scrolled up moves the row at the top at most 1 pt")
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
