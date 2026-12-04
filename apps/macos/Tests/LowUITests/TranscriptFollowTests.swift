import AppKit
import LowClient
import LowModels
import LowProtocol
import SwiftUI
import Testing

@testable import LowUI

/// While the view follows, a reply that grows or shrinks a long way leaves it on the end:
/// never short of it and never past it, with no space below the last line (7.6).
@MainActor
@Suite("The transcript keeps to its end")
struct TranscriptFollowTests {
    /// The samples the view took, printed when it ends up off the end.
    let probe = TranscriptProbe()

    @Test("a reply that grows a lot while following leaves the view on the end")
    func grows() async {
        for glides in [true, false] {
            let (session, hosted) = await shown(glides: glides)
            defer { hosted.close() }
            var seq = session.seq
            for lines in [34, 121] {
                seq += 1
                session.apply(reply(lines, seq: seq))
                await settle(hosted, session.transcript, "grown to \(lines), glides \(glides)")
            }
        }
    }

    /// Not on CI (`CI` is set there): on its runner, whose windows never draw, the view at
    /// times stops following while the stack re-estimates the rows of a reply that shrank;
    /// it passes on a Mac, drawing or not (`LOW_TEST_NO_DRAW`), and passed on CI in most
    /// runs.
    @Test(
        "a reply that shrinks a lot while following leaves the view on the end",
        .disabled(if: ProcessInfo.processInfo.environment["CI"] != nil, "runs on a real Mac only")
    )
    func shrinks() async {
        for glides in [true, false] {
            let (session, hosted) = await shown(glides: glides)
            defer { hosted.close() }
            var seq = session.seq
            for lines in [121, 3] {
                seq += 1
                session.apply(reply(lines, seq: seq))
                await settle(hosted, session.transcript, "cut to \(lines), glides \(glides)")
            }
        }
    }

    @Test("a jump lands on the end, never past it, though the rows below were estimates")
    func jumpLands() async {
        let (session, hosted) = await shown(glides: true)
        defer { hosted.close() }
        let t = session.transcript
        for distance: Int32 in [400, 4000] {
            await wheelAway(hosted, t, distance, times: 10)
            #expect(!t.follow.following)
            t.jumpToLatest()
            await settle(hosted, t, "a jump from \(distance)")
            // Up again from there: the view moves and stops following.
            await wheelAway(hosted, t, 300, times: 2)
            #expect(!t.follow.following, "after a jump from \(distance)")
        }
    }

    /// macOS 14's way, which places the view through the AppKit scroll view: the same end
    /// after a reply grows and shrinks, and after jumps from near and far. Not on CI (`CI` is
    /// set there): its runner's windows never draw, and the lazy stack there leaves this view
    /// off the end though it passes on a Mac, drawing or not (`LOW_TEST_NO_DRAW`).
    @Test(
        "on macOS 14's path too, growth, shrinking and a jump leave the view on the end",
        .disabled(if: ProcessInfo.processInfo.environment["CI"] != nil, "runs on a real Mac only")
    )
    func byRow() async {
        let (session, hosted) = await shown(glides: false, byRow: true)
        defer { hosted.close() }
        let t = session.transcript
        var seq = session.seq
        for lines in [34, 121, 3] {
            seq += 1
            session.apply(reply(lines, seq: seq))
            await settle(hosted, t, "by row, \(lines) lines")
        }
        for distance: Int32 in [400, 4000] {
            await wheelAway(hosted, t, distance, times: 10)
            #expect(!t.follow.following)
            t.jumpToLatest()
            await settle(hosted, t, "by row, a jump from \(distance)")
            await wheelAway(hosted, t, 300, times: 2)
            #expect(!t.follow.following, "by row, after a jump from \(distance)")
        }
    }

    /// The user turns the wheel up, `times` notches of `dy`, and again while the view
    /// still follows, at most 12 times, as `TranscriptViewTests` goes up to the top. In a
    /// window that does not draw (a headless runner's), the stack lays out little beyond
    /// the view, so the rows a turn brings in can come out far shorter than it estimated:
    /// the content shrinks under the view by more than the turn moved it, which is no
    /// scroll away from the end, and the scroll view puts the view back on it. The next
    /// turn goes over rows already measured.
    func wheelAway(_ hosted: HostedView, _ t: TranscriptModel, _ dy: Int32, times: Int) async {
        for _ in 0..<12 {
            hosted.wheel(dy, times: times)
            await hosted.turn(1)
            if !t.follow.following { return }
        }
    }

    /// Waits for the view to stop moving, then checks it is on the end, following.
    /// Turns until the view has stood still for 30 of them, at most 4 seconds scaled by
    /// `Slowdown`; then it is on the end, following.
    func settle(_ hosted: HostedView, _ t: TranscriptModel, _ what: String) async {
        var last = hosted.offset
        var still = 0
        let end = Date().addingTimeInterval(Slowdown.seconds(4))
        while still < 30 && Date() < end {
            await hosted.turn(1)
            still = abs(hosted.offset - last) < 0.01 ? still + 1 : 0
            last = hosted.offset
        }
        let onEnd = abs(hosted.distanceFromEnd) <= 0.5
        #expect(onEnd, "\(what): \(hosted.distanceFromEnd) from the end")
        #expect(t.follow.following, "\(what)")
        if !onEnd || !t.follow.following {
            print("[transcript] \(what), the last samples:\n" + probe.trace.joined(separator: "\n"))
        }
    }

    /// 400 rows of very different heights, so the lazy stack's estimates are wrong, and a
    /// reply streaming at the end; shown at its end. `byRow`: macOS 14's way to the end.
    func shown(glides: Bool, byRow: Bool = false) async -> (SessionModel, HostedView) {
        let session = SessionModel(id: "s", client: FakeHost(), env: .testing())
        var cells = (0..<399).map { (i: Int) -> Cell in
            guard i % 3 == 0 else {
                return Cell(index: i, version: 1, kind: .notice, level: .info, text: "notice \(i)")
            }
            let lines: [String] = (0...(i * 7 % 30)).map { "line \($0) of \(i)" }
            return Cell(
                index: i, version: 1, kind: .user, text: lines.joined(separator: "\n"),
                item: ItemID(i))
        }
        cells.append(
            Cell(
                index: 399, version: 1, kind: .assistant, blocks: paragraphs(4), streaming: true))
        session.reset(
            SessionState(
                id: "s", cwd: "/p", totalCells: cells.count, cells: cells,
                status: Status(busy: true, model: "m")))
        let hosted = HostedView(
            TranscriptView(model: session.transcript)
                .environment(\.transcriptGlidesAnyway, glides)
                .environment(\.transcriptScrollsByRow, byRow)
                .environment(\.transcriptProbe, probe),
            height: 600, onScreen: true)
        await hosted.turn(20)
        // A new view starts at its end by the scroll view's initial anchor, which over rows of
        // such different heights lands by the stack's estimates, and those differ between
        // systems: the CI runner's stopped thousands of points short and stopped following.
        // Where a view starts is `TranscriptViewTests`' to check (`windowed`, `glides`); these
        // tests start from the end the way the app always gets there, by a jump.
        print(
            "[transcript] follow test shown \(hosted.distanceFromEnd) from the end, drawing: "
                + "\(hosted.isDrawing), following: \(session.transcript.follow.following)")
        session.transcript.jumpToLatest()
        await settle(hosted, session.transcript, "shown, glides \(glides)")
        return (session, hosted)
    }

    func paragraphs(_ n: Int) -> [Block] {
        (0..<n).map { Block(.paragraph, [Span("streamed line \($0)")]) }
    }

    /// The reply, now `lines` paragraphs long.
    func reply(_ lines: Int, seq: Int) -> SessionUpdate {
        let blocks = paragraphs(lines)
        return SessionUpdate(
            id: "s", seq: seq,
            cells: [
                .blocks(
                    index: 399, version: 10 + seq, from: 0, blocks: blocks,
                    textLen: lines * 16, streaming: true)
            ])
    }
}
