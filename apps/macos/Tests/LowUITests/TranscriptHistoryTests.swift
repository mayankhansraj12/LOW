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

/// The tracker keeps the place read across a page: it measures one remembered row's shift
/// and moves the view by what the scroll view did not.
@MainActor
@Suite("The place read is kept across a page")
struct ScrollTrackerRebaseTests {
    /// The scroll views the trackers hold weakly, as SwiftUI holds the real one.
    let held = Held()

    final class Held {
        var views: [NSScrollView] = []
    }

    /// A tracker with an AppKit scroll view in no window, its view's top at `offset`, a
    /// column `height` high, and rows 5 and 6 laid out with tops 100 and 300.
    func tracker(offset: Double = 3000, height: CGFloat = 8000) -> ScrollTracker {
        let tracker = ScrollTracker()
        let scrollView = NSScrollView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        held.views.append(scrollView)
        scrollView.documentView = Flipped(frame: NSRect(x: 0, y: 0, width: 800, height: 40_000))
        scrollView.contentView.scroll(to: NSPoint(x: 0, y: offset))
        tracker.scrollView = scrollView
        tracker.viewport = 600
        tracker.content = CGRect(x: 0, y: -offset, width: 800, height: height)
        tracker.rowMoved(5, top: 100)
        tracker.rowMoved(6, top: 300)
        return tracker
    }

    final class Flipped: NSView {
        override var isFlipped: Bool { true }
    }

    /// Where the scroll view has the view's top.
    func offset(_ tracker: ScrollTracker) -> Double {
        Double(tracker.scrollView?.contentView.bounds.origin.y ?? .nan)
    }

    /// The scroll view moves the view by itself (SwiftUI's anchor, or the user's hand).
    func scroll(_ tracker: ScrollTracker, to y: Double) {
        tracker.scrollView?.contentView.scroll(to: NSPoint(x: 0, y: y))
    }

    /// A sample of the view where the scroll view has it now.
    func sample(_ tracker: ScrollTracker) -> ScrollSample {
        ScrollSample(offset: offset(tracker), distanceFromEnd: 1000, viewHeight: 600)
    }

    @Test("the arithmetic: the height that arrived, unless the view already moved by it")
    func correction() {
        // Nobody moved the view: all of it.
        #expect(ScrollTracker.correction(delta: 4000, moved: 0, applied: 0) == 4000)
        // The scroll view kept the place itself, to within 1 % of a page.
        #expect(ScrollTracker.correction(delta: 4000, moved: 4000, applied: 0) == nil)
        #expect(ScrollTracker.correction(delta: 4000, moved: 3970, applied: 0) == nil)
        // A small move is kept only to within a point.
        #expect(ScrollTracker.correction(delta: 60, moved: 59.5, applied: 0) == nil)
        #expect(ScrollTracker.correction(delta: 60, moved: 30, applied: 0) == 60)
        // What the tracker already moved is not moved again; the rest is.
        #expect(ScrollTracker.correction(delta: 4000, moved: 3900, applied: 3900) == 100)
        #expect(ScrollTracker.correction(delta: 4000, moved: 4000, applied: 4000) == nil)
        // A trim, or the sentinel leaving: the same, the other way.
        #expect(ScrollTracker.correction(delta: -120, moved: 0, applied: 0) == -120)
        #expect(ScrollTracker.correction(delta: -120, moved: -120, applied: 0) == nil)
        // Nothing arrived above it.
        #expect(ScrollTracker.correction(delta: 0, moved: 0, applied: 0) == nil)
    }

    @Test("a page the scroll view did not follow moves the view down by its height")
    func applied() {
        let t = tracker()
        t.beginRebase()
        #expect(t.rebase?.tops == [5: 100, 6: 300])
        // The page is laid out: the row's top is 4,000 lower, the offset is as it was.
        t.rowMoved(5, top: 4100)
        #expect(offset(t) == 7000)
        #expect(t.placements == [7000])
        // Samples are stored until one finds the view where it was put.
        #expect(
            !t.rebaseSampled(ScrollSample(offset: 3000, distanceFromEnd: 1000, viewHeight: 600)))
        #expect(t.rebase != nil)
        #expect(t.rebaseSampled(sample(t)))
        #expect(t.rebase == nil)
        #expect(t.rebasedNext)
    }

    @Test("a page the scroll view kept the place across moves nothing")
    func kept() {
        let t = tracker()
        t.beginRebase()
        // The bottom anchor kept the end pinned: the offset moved with the page.
        scroll(t, to: 7000)
        t.rowMoved(5, top: 4100)
        #expect(offset(t) == 7000)
        #expect(t.placements.isEmpty)
        #expect(t.rebase == nil)
        #expect(t.rebasedNext)
        // Another remembered row reporting afterwards moves nothing either.
        t.rowMoved(6, top: 4300)
        #expect(offset(t) == 7000)
    }

    @Test("the user's scrolling in the frame of the page is kept")
    func userScrollKept() {
        let t = tracker()
        t.beginRebase()
        // The wheel took the view up 40 while the page went in.
        scroll(t, to: 2960)
        t.rowMoved(6, top: 4300)
        #expect(offset(t) == 6960)
        // And down 40, with the scroll view keeping the place itself.
        let u = tracker()
        u.beginRebase()
        scroll(u, to: 7040)
        u.rowMoved(5, top: 4100)
        #expect(offset(u) == 7040)
    }

    @Test("what leaves above, a trim or the sentinel, moves the view up by its height")
    func negative() {
        let t = tracker()
        t.beginRebase()
        t.rowMoved(5, top: -20)
        #expect(offset(t) == 2880)
    }

    @Test("rows that all left the layout: the column's growth, then the first row back")
    func lost() {
        let t = tracker()
        t.beginRebase()
        // The scroll view kept its offset, so the remembered rows went below the view and
        // out of the layout; the column grew by the page as the stack estimated it.
        t.content = CGRect(x: 0, y: -3000, width: 800, height: 11_900)
        t.rowLeft(5)
        #expect(offset(t) == 3000)
        t.rowLeft(6)
        #expect(offset(t) == 6900)
        #expect(t.rebase?.lost == true)
        // The view lands there; the rebase waits for a remembered row to tell the rest.
        #expect(!t.rebaseSampled(sample(t)))
        #expect(t.rebase?.landing == nil)
        t.rowMoved(6, top: 4300)
        #expect(offset(t) == 7000)
        #expect(t.rebaseSampled(sample(t)))
        #expect(t.rebasedNext)
    }

    @Test("with no row reporting, the rebase ends after 120 ms; a stale timer ends nothing")
    func fallback() async throws {
        #expect(ScrollTracker.rebaseTimeout == .milliseconds(120))
        let t = tracker()
        t.beginRebase()
        // Nothing was laid out: no row reports, and nothing moves.
        #expect(t.rebase != nil && !t.rebasedNext)
        try await Task.sleep(for: .milliseconds(400))
        #expect(t.rebase == nil)
        #expect(t.rebasedNext)
        #expect(offset(t) == 3000)

        // A rebase that ended early leaves its timer nothing to end in the next one.
        t.rebasedNext = false
        t.beginRebase()
        t.rowMoved(5, top: 100)
        #expect(t.rebase == nil)
        t.rebaseWait = .seconds(30)
        t.beginRebase()
        let serial = t.rebaseSerial
        try await Task.sleep(for: .milliseconds(400))
        #expect(t.rebase?.serial == serial)
        t.cancelRebase()
    }

    @Test("rows report their tops as they are laid out and are forgotten when they go")
    func tops() {
        let t = tracker()
        #expect(t.tops == [5: 100, 6: 300])
        t.rowLeft(5)
        #expect(t.tops == [6: 300])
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
    let probe = TranscriptProbe()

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
    /// not, at its end.
    func shown(_ t: TranscriptModel, byRow: Bool, glides: Bool) async -> HostedView {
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

    static let ways: [(byRow: Bool, glides: Bool)] = [
        (false, false), (false, true), (true, false), (true, true),
    ]

    @Test("a page put in while scrolled up moves the row at the top at most 1 pt")
    func scrolledUp() async throws {
        for way in Self.ways {
            let (_, session) = Self.paged()
            let t = session.transcript
            let hosted = await shown(t, byRow: way.byRow, glides: way.glides)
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

            t.topReached()
            #expect(
                await hosted.until(3) { t.firstIndex < first && probe.rebases > rebases },
                "\(what): the page went in")
            // Every turn after it, wherever the row is laid out (U1, U2: the probe's trace).
            var worst = 0.0
            for _ in 0..<40 {
                await hosted.turn(1)
                if let y = probe.viewTop(of: row) { worst = max(worst, abs(y - before)) }
            }
            await settle(hosted, t)
            let after = probe.viewTop(of: row)
            #expect(after != nil, "\(what): row \(row) is no longer laid out")
            if let after {
                #expect(abs(after - before) <= 1, "\(what): row \(row) \(before) → \(after)")
            }
            #expect(!t.follow.following, "\(what)")
            print(
                "[history] \(what): a page while scrolled up moved row \(row) by "
                    + "\((after ?? .nan) - before) pt, at most \(worst) pt on any turn")
            if after.map({ abs($0 - before) > 1 }) ?? true || worst > 1 {
                print("[history] the last samples:\n" + probe.trace.joined(separator: "\n"))
            }
        }
    }

    @Test("a page put in while following leaves the view on the end, following, no pill")
    func following() async {
        for way in Self.ways {
            let (_, session) = Self.paged()
            let t = session.transcript
            let hosted = await shown(t, byRow: way.byRow, glides: way.glides)
            defer { hosted.close() }
            let what = "by row \(way.byRow), glides \(way.glides)"
            await settle(hosted, t)
            #expect(t.follow.following, "\(what)")
            let first = t.firstIndex
            let rebases = probe.rebases

            t.topReached()
            var pill = false
            let end = Date().addingTimeInterval(Slowdown.seconds(3))
            while !(t.firstIndex < first && probe.rebases > rebases) && Date() < end {
                await hosted.turn(1)
                pill = pill || t.pill != nil
            }
            #expect(t.firstIndex < first, "\(what): the page went in")
            for _ in 0..<40 {
                await hosted.turn(1)
                pill = pill || t.pill != nil
            }
            await settle(hosted, t)
            #expect(abs(hosted.distanceFromEnd) <= 1, "\(what): \(hosted.distanceFromEnd)")
            #expect(t.follow.following, "\(what)")
            #expect(!pill && t.pill == nil, "\(what)")
            if abs(hosted.distanceFromEnd) > 1 || !t.follow.following || pill {
                print(
                    "[history] \(what), the last samples:\n" + probe.trace.joined(separator: "\n"))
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
            TranscriptView(model: small.transcript).environment(\.transcriptProbe, probe),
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
        let hosted = HostedView(TranscriptView(model: t), height: 600)
        defer { hosted.close() }
        await hosted.turn(20)
        let names = Self.names(hosted.host)
        #expect(!names.isEmpty)
        let earlier = names.filter { $0.hasPrefix("Show ") && $0.contains("earlier message") }
        #expect(earlier.isEmpty, "\(earlier)")
        // Nor in the outlines.
        #expect(!TranscriptA11y.outline(t, now: Date()).contains { $0.contains("earlier message") })
        #expect(
            !ParityOutline.transcript(session, now: Date()).contains {
                $0.name.contains("earlier message")
            })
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
