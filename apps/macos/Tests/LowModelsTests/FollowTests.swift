import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Following the end and the "Jump to latest" pill (7.6, 5.25; plan-frontier 4.2), as a
/// state machine, and the vectors both apps replay (`tests/fixtures/ui/follow.json`).
@Suite("Following the end of the transcript (7.6)")
struct FollowTests {
    let approval = PendingView.approval(
        .init(id: 1, title: "edit src/parse.rs", kind: .edit, previewKind: .diff))
    let ask = PendingView.ask(.init(id: 2, question: "All tests?", options: ["Yes"]))

    // MARK: The shared vectors

    /// The scroll view of a case: its geometry, moved as `follow.json`'s `model` says, and
    /// measured after each change the way the transcript view measures itself.
    struct Geometry {
        var view: Double
        var content: Double
        var offset: Double

        var fromEnd: Double { content - offset - view }
        var maxOffset: Double { max(0, content - view) }

        func sample(past: Double = 0) -> ScrollSample {
            ScrollSample(
                offset: offset + past, distanceFromEnd: fromEnd - past, viewHeight: view)
        }
    }

    static func vectors() throws -> [String: Any] {
        let url = Fixture.directory.deletingLastPathComponent()
            .appendingPathComponent("ui/follow.json")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: url))
        return try #require(json as? [String: Any])
    }

    static func number(_ value: Any?) -> Double { (value as? NSNumber)?.doubleValue ?? 0 }

    @Test("the vectors' limits are the machine's")
    func limits() throws {
        let v = try Self.vectors()
        #expect(Self.number(v["follow_threshold"]) == FollowState.threshold)
        #expect(Self.number(v["pill_distance"]) == FollowState.pillDistance)
        #expect(abs(Self.number(v["pill_view_frac"]) - FollowState.pillViewFraction) < 1e-9)
    }

    @Test("every case of follow.json: following, the pill and the distance after each event")
    func vectors() throws {
        let v = try Self.vectors()
        let cases = try #require(v["cases"] as? [[String: Any]])
        #expect(cases.count >= 10)
        for c in cases {
            let name = c["name"] as? String ?? "?"
            let view = Self.number(c["view"])
            let content = Self.number(c["content"])
            var g = Geometry(
                view: view, content: content,
                offset: c["offset"].map(Self.number) ?? max(0, content - view))
            var f = FollowState()
            // A view opened away from the end (`offset` given) has left it.
            if g.fromEnd > FollowState.threshold { f.handle(.leftEnd) }
            f.handle(.sampled(g.sample()))
            try check(f, g, c["start"], "\(name) start")
            let steps = try #require(c["steps"] as? [[String: Any]])
            for (i, step) in steps.enumerated() {
                let event = try #require(step["event"] as? [String: Any])
                try apply(event, &f, &g)
                try check(f, g, step, "\(name) step \(i)")
            }
        }
    }

    /// `rebased` beside the shared vectors, in their shape: a page put in above the view, or
    /// a trim taken out, with the place read kept (`rebase` points), is neither a scroll nor
    /// growth (3.3).
    static var rebasedCases: [[String: Any]] {
        [
            [
                "name": "page_while_following", "view": 600, "content": 2_000,
                "start": ["following": true, "pill": false, "from_end": 0],
                "steps": [
                    ["event": ["rebase": 9_000], "following": true, "pill": false, "from_end": 0],
                    ["event": ["grow": 200], "following": true, "pill": false, "from_end": 0],
                    ["event": ["rebase": -4_000], "following": true, "pill": false, "from_end": 0],
                ],
            ],
            [
                "name": "page_while_scrolled_up", "view": 600, "content": 2_000,
                "start": ["following": true, "pill": false, "from_end": 0],
                "steps": [
                    [
                        "event": ["scroll": -100], "following": false, "pill": false,
                        "from_end": 100,
                    ],
                    [
                        "event": ["rebase": 9_000], "following": false, "pill": false,
                        "from_end": 100,
                    ],
                    ["event": ["scroll": -400], "following": false, "pill": true, "from_end": 500],
                    [
                        "event": ["rebase": 9_000], "following": false, "pill": true,
                        "from_end": 500,
                    ],
                    ["event": ["scroll": 480], "following": true, "pill": false, "from_end": 20],
                ],
            ],
            [
                "name": "page_is_not_new_content", "view": 600, "content": 2_000,
                "start": ["following": true, "pill": false, "from_end": 0],
                "steps": [
                    [
                        "event": ["scroll": -100], "following": false, "pill": false,
                        "from_end": 100,
                    ],
                    ["event": ["grow": 100], "following": false, "pill": false, "from_end": 200],
                    // As growth, 9,000 points would be more than a view of new content.
                    [
                        "event": ["rebase": 9_000], "following": false, "pill": false,
                        "from_end": 200,
                    ],
                    [
                        "event": ["rebase": -3_000], "following": false, "pill": false,
                        "from_end": 200,
                    ],
                ],
            ],
            [
                "name": "page_during_a_glide", "view": 600, "content": 2_000,
                "start": ["following": true, "pill": false, "from_end": 0],
                "steps": [
                    ["event": ["scroll": -900], "following": false, "pill": true, "from_end": 900],
                    ["event": ["jump": true], "following": true, "pill": false, "from_end": 900],
                    [
                        "event": ["rebase": 9_000], "following": true, "pill": false,
                        "from_end": 900,
                    ],
                    [
                        "event": ["glide_end": true], "following": true, "pill": false,
                        "from_end": 0,
                    ],
                ],
            ],
        ]
    }

    @Test("rebased vectors beside follow.json's: a page never stops, resumes or counts")
    func rebasedVectors() throws {
        for c in Self.rebasedCases {
            let name = c["name"] as? String ?? "?"
            let view = Self.number(c["view"])
            let content = Self.number(c["content"])
            var g = Geometry(view: view, content: content, offset: max(0, content - view))
            var f = FollowState()
            f.handle(.sampled(g.sample()))
            try check(f, g, c["start"], "\(name) start")
            let steps = try #require(c["steps"] as? [[String: Any]])
            for (i, step) in steps.enumerated() {
                let event = try #require(step["event"] as? [String: Any])
                try apply(event, &f, &g)
                try check(f, g, step, "\(name) step \(i)")
            }
        }
    }

    private func apply(_ event: [String: Any], _ f: inout FollowState, _ g: inout Geometry)
        throws
    {
        let (kind, value) = try #require(event.first)
        let n = Self.number(value)
        switch kind {
        case "rebase":
            // Cells put in above (or taken out), the place read kept where it was.
            g.content += n
            g.offset = min(max(g.offset + n, 0), g.maxOffset)
            f.handle(.rebased(g.sample()))
        case "grow":
            f.handle(.contentArrived)
            g.content += n
            // The view keeps the end in view while it follows and no glide runs.
            if f.following && !f.gliding { g.offset = g.maxOffset }
            f.handle(.sampled(g.sample()))
        case "scroll":
            g.offset = min(max(g.offset + n, 0), g.maxOffset)
            f.handle(.sampled(g.sample()))
        case "bounce":
            // Past the end and back: two offset changes, neither a scroll.
            f.handle(.sampled(g.sample(past: n)))
            f.handle(.sampled(g.sample()))
        case "pending":
            let p = try #require(value as? [String: Bool])
            f.handle(.waiting(p["below"] == true && p["in_view"] != true))
        case "jump":
            f.handle(.jumped)
        case "glide":
            g.offset = min(max(g.offset + n, 0), g.maxOffset)
            f.handle(.sampled(g.sample()))
        case "glide_end":
            g.offset = g.maxOffset
            f.handle(.sampled(g.sample()))
            f.handle(.glideEnded)
        default:
            Issue.record("unknown event \(kind)")
        }
    }

    private func check(_ f: FollowState, _ g: Geometry, _ want: Any?, _ at: String) throws {
        let want = try #require(want as? [String: Any])
        #expect((want["following"] as? Bool) == f.following, "\(at): following")
        #expect((want["pill"] as? Bool) == f.showsPill, "\(at): pill")
        #expect(Self.number(want["from_end"]) == g.fromEnd, "\(at): from_end")
        #expect(f.distanceFromEnd == g.fromEnd, "\(at): measured distance")
    }

    // MARK: The machine

    @Test("it starts following; an upward scroll stops it at once; far away the pill appears")
    func scrollUp() {
        var f = FollowState()
        #expect(f.following)
        #expect(f.pill(firstPending: nil) == nil)
        f.handle(.scrolled(.up, distanceFromEnd: 2))
        #expect(!f.following)
        // Near the end: paused, no pill.
        #expect(f.pill(firstPending: nil) == nil)
        f.handle(.scrolled(.up, distanceFromEnd: 241))
        #expect(f.pill(firstPending: nil) == .scrolledUp)
        #expect(JumpPill.scrolledUp.label == "Jump to latest")
    }

    @Test("following resumes within 24 of the end, by a jump, or by sending")
    func resume() {
        var f = FollowState()
        f.handle(.scrolled(.up, distanceFromEnd: 400))
        f.handle(.scrolled(.down, distanceFromEnd: 25))
        #expect(!f.following)
        f.handle(.scrolled(.down, distanceFromEnd: 24))
        #expect(f.following)

        f.handle(.scrolled(.up, distanceFromEnd: 400))
        f.handle(.jumped)
        #expect(f.following)
        #expect(f.gliding)
        f.handle(.glideEnded)
        #expect(!f.gliding)

        f.handle(.scrolled(.up, distanceFromEnd: 400))
        f.handle(.sent)
        #expect(f.following)
        #expect(f.pill(firstPending: nil) == nil)
    }

    @Test("the user's scroll takes over from a glide the app started")
    func glideInterrupted() {
        var f = FollowState()
        f.handle(.scrolled(.up, distanceFromEnd: 900))
        f.handle(.jumped)
        #expect(f.pill(firstPending: nil) == nil)
        f.handle(.scrolled(.up, distanceFromEnd: 800))
        #expect(!f.gliding)
        #expect(!f.following)
        #expect(f.pill(firstPending: nil) == .scrolledUp)
    }

    @Test("content that shrinks under a view scrolled up does not follow again; one that fits does")
    func settled() {
        var f = FollowState()
        f.handle(.sampled(ScrollSample(offset: 1000, distanceFromEnd: 0, viewHeight: 600)))
        f.handle(.sampled(ScrollSample(offset: 700, distanceFromEnd: 300, viewHeight: 600)))
        #expect(!f.following)
        f.handle(.contentArrived)
        // Shown at 300, the pill stays until the end is within 24.
        #expect(f.pill(firstPending: nil) == .newContent)
        // The rows below came out shorter (the lazy stack's estimate after a small scroll
        // up, or reasoning folded): the end is in view, but the reader's place is theirs.
        f.handle(.sampled(ScrollSample(offset: 700, distanceFromEnd: 0, viewHeight: 600)))
        #expect(!f.following)
        #expect(f.pill(firstPending: nil) == nil)
        // The user scrolls back down to the end: following again.
        f.handle(.sampled(ScrollSample(offset: 700, distanceFromEnd: 20, viewHeight: 600)))
        f.handle(.sampled(ScrollSample(offset: 720, distanceFromEnd: 0, viewHeight: 600)))
        #expect(f.following)
        // While it follows, a sample changes nothing.
        f.handle(.settled(distanceFromEnd: 900))
        #expect(f.following)

        // Back at the end by itself a while after the scroll up (the app's own moves, a
        // layout that settled): following again.
        var h = FollowState()
        h.handle(.sampled(ScrollSample(offset: 1000, distanceFromEnd: 0, viewHeight: 600)))
        h.handle(.sampled(ScrollSample(offset: 700, distanceFromEnd: 300, viewHeight: 600)))
        #expect(!h.following)
        for k in 1..<FollowState.settleAfterUp {
            let away = 300 - Double(k)
            h.handle(.sampled(ScrollSample(offset: 700, distanceFromEnd: away, viewHeight: 600)))
        }
        #expect(!h.following)
        h.handle(.sampled(ScrollSample(offset: 700, distanceFromEnd: 0, viewHeight: 600)))
        #expect(h.following)

        // A transcript that now fits in the view follows again by itself.
        var g = FollowState()
        g.handle(.sampled(ScrollSample(offset: 400, distanceFromEnd: 0, viewHeight: 600)))
        g.handle(.sampled(ScrollSample(offset: 100, distanceFromEnd: 300, viewHeight: 600)))
        #expect(!g.following)
        g.handle(.sampled(ScrollSample(offset: 0, distanceFromEnd: 0, viewHeight: 600)))
        #expect(g.following)
    }

    @Test("new content marks the pill only while not following")
    func newContent() {
        var f = FollowState()
        f.handle(.contentArrived)
        #expect(!f.unseen)
        f.handle(.scrolled(.up, distanceFromEnd: 300))
        f.handle(.contentArrived)
        #expect(f.pill(firstPending: nil) == .newContent)
        #expect(JumpPill.newContent.label == "Jump to latest")
        f.handle(.scrolled(.down, distanceFromEnd: 0))
        #expect(f.pill(firstPending: nil) == nil)
        f.handle(.scrolled(.up, distanceFromEnd: 300))
        #expect(f.pill(firstPending: nil) == .scrolledUp)
    }

    @Test("growth counts as new content only after content arrived, not a lazy re-estimate")
    func growth() {
        var f = FollowState()
        f.handle(.sampled(ScrollSample(offset: 1400, distanceFromEnd: 0, viewHeight: 600)))
        f.handle(.sampled(ScrollSample(offset: 1350, distanceFromEnd: 50, viewHeight: 600)))
        #expect(!f.following)
        // The stack re-estimated rows below: taller, but nothing arrived.
        f.handle(.sampled(ScrollSample(offset: 1350, distanceFromEnd: 750, viewHeight: 600)))
        #expect(f.arrived == 0)
        f.handle(.contentArrived)
        f.handle(.sampled(ScrollSample(offset: 1350, distanceFromEnd: 850, viewHeight: 600)))
        #expect(f.arrived == 100)
    }

    @Test("an approval or question that waits below shows the pill; the pill says which")
    func requestsWaiting() {
        var f = FollowState()
        f.handle(.scrolled(.up, distanceFromEnd: 100))
        #expect(f.pill(firstPending: approval) == nil)
        f.handle(.waiting(true))
        #expect(!f.following)
        #expect(f.pill(firstPending: approval) == .approval)
        #expect(JumpPill.approval.label == "Approval needed")
        #expect(f.pill(firstPending: ask) == .question)
        #expect(JumpPill.question.label == "Question waiting")
        // While following, nothing shows.
        f.handle(.jumped)
        #expect(f.pill(firstPending: approval) == nil)
    }

    @Test("the pill's distance is 240, or 40 % of a tall view")
    func distance() {
        var f = FollowState()
        #expect(f.pillDistance == 240)
        f.handle(.sampled(ScrollSample(offset: 0, distanceFromEnd: 0, viewHeight: 1000)))
        #expect(f.pillDistance == 400)
    }

    @Test("the app's own move that lands after the rows were re-estimated is no scroll up")
    func placed() {
        let at = { (offset: Double, distance: Double) in
            ScrollSample(offset: offset, distanceFromEnd: distance, viewHeight: 600)
        }
        // A reply shrank under a view at its end; the app puts the view back on the new
        // end, worked out from that sample, but before the move lands the stack re-estimates
        // the rows and the end goes far down. By the samples alone, the move looks like the
        // user's scroll up (a CI runner's numbers).
        var f = FollowState()
        f.handle(.sampled(at(35_400, 0)))
        f.handle(.sampled(at(35_400, -2_974)))
        f.handle(.sampled(at(35_400, 38_179)))
        #expect(f.following)
        var bySamples = f
        bySamples.handle(.sampled(at(32_426, 41_153)))
        #expect(!bySamples.following)
        f.handle(.placed(at(32_426, 41_153)))
        #expect(f.following)
        #expect(!f.showsPill)
        #expect(f.distanceFromEnd == 41_153)
        // From there the user's scroll up stops it, as ever.
        f.handle(.sampled(at(32_000, 41_579)))
        #expect(!f.following)
    }

    @Test("a page kept in place above a view that follows: it still follows, no pill")
    func rebasedWhileFollowing() {
        let at = { (offset: Double, distance: Double) in
            ScrollSample(offset: offset, distanceFromEnd: distance, viewHeight: 600)
        }
        var f = FollowState()
        f.handle(.sampled(at(1_400, 0)))
        let before = f.outward
        // 9,000 points of earlier cells went in above; the view stayed on the end.
        f.handle(.rebased(at(10_400, 0)))
        #expect(f.outward == before)
        #expect(f.following && !f.gliding && !f.showsPill && f.arrived == 0)
        // A trim above, the same.
        f.handle(.rebased(at(400, 0)))
        #expect(f.outward == before)
        // During a glide the app started, it stays a glide and the pill stays away.
        f.handle(.scrolled(.up, distanceFromEnd: 900))
        f.handle(.jumped)
        let gliding = f.outward
        f.handle(.rebased(at(9_400, 900)))
        #expect(f.outward == gliding)
        #expect(f.gliding && f.following)
    }

    @Test("a page kept in place above a view scrolled up is no scroll and no new content")
    func rebasedWhileScrolledUp() {
        let at = { (offset: Double, distance: Double) in
            ScrollSample(offset: offset, distanceFromEnd: distance, viewHeight: 600)
        }
        var f = FollowState()
        f.handle(.sampled(at(5_000, 0)))
        f.handle(.sampled(at(4_900, 100)))
        #expect(!f.following && !f.showsPill)
        // A reply streams below: its growth is due.
        f.handle(.contentArrived)
        let before = f.outward
        // A page of 9,000 points goes in above and the view keeps what is read in place.
        // As an ordinary sample, the content's growth would count as new content.
        var bySamples = f
        bySamples.handle(.sampled(at(13_900, 100)))
        #expect(bySamples.arrived == 9_000 && bySamples.showsPill)
        f.handle(.rebased(at(13_900, 100)))
        #expect(f.outward == before)
        #expect(f.arrived == 0 && f.unseen && !f.showsPill)
        #expect(f.distanceFromEnd == 100 && f.viewHeight == 600)
        // The next sample is measured against the rebased one: the reply's 100 points.
        f.handle(.sampled(at(13_900, 200)))
        #expect(f.arrived == 100 && !f.following && !f.showsPill)
        // A user's scroll up from there is still a scroll up.
        f.handle(.sampled(at(13_400, 700)))
        #expect(!f.following && f.showsPill)
    }

    @Test("a rebased sample at the end does not resume following, nor a shrink; a scroll down does")
    func rebasedNeverResumes() {
        let at = { (offset: Double, distance: Double) in
            ScrollSample(offset: offset, distanceFromEnd: distance, viewHeight: 600)
        }
        var f = FollowState()
        f.handle(.sampled(at(5_000, 0)))
        f.handle(.sampled(at(4_600, 400)))
        #expect(!f.following)
        // The content below shrank in the same layout as a page went in above.
        f.handle(.rebased(at(4_600, 10)))
        #expect(!f.following)
        #expect(f.distanceFromEnd == 10)
        // Still there: the content shrank under the view; the reader did not scroll.
        f.handle(.sampled(at(4_600, 10)))
        #expect(!f.following)
        // The reader scrolls the last points down: following again.
        f.handle(.sampled(at(4_610, 0)))
        #expect(f.following)
    }

    @MainActor @Test("the transcript passes a rebased sample to the machine as rebased")
    func transcriptRebased() {
        let model = TranscriptModel(session: "s1", client: FakeHost(), env: .testing())
        let at = { (offset: Double, distance: Double) in
            ScrollSample(offset: offset, distanceFromEnd: distance, viewHeight: 600)
        }
        model.sampled(at(5_000, 0))
        model.sampled(at(4_900, 100))
        model.apply(
            SessionUpdate(
                id: "s1", seq: 1, cells: [.put(Cell(index: 0, version: 1, kind: .assistant))]))
        model.sampled(at(13_900, 100), rebased: true)
        #expect(!model.follow.following)
        #expect(model.pill == nil)
        model.sampled(at(13_900, 200))
        #expect(model.pill == nil)
    }

    @Test("the user's scrolling is told apart from the scroll view's own adjustments")
    func samples() {
        let at = { (offset: Double, distance: Double) in
            ScrollSample(offset: offset, distanceFromEnd: distance)
        }
        // Scrolling up: the top moves up the content and away from the end.
        #expect(at(990, 10).scroll(since: at(1000, 0)) == .up)
        // A lazy stack re-estimating rows below in the same frame.
        #expect(at(990, 38).scroll(since: at(1000, 0)) == .up)
        // Scrolling down, towards the end.
        #expect(at(1000, 0).scroll(since: at(600, 400)) == .down)
        // The view kept pinned at the end while the content grew or shrank.
        #expect(at(1230, 0).scroll(since: at(1200, 0)) == nil)
        #expect(at(1100, 0).scroll(since: at(1200, 0)) == nil)
        // Content grew below while the view stayed: not a scroll.
        #expect(at(1200, 66).scroll(since: at(1200, 10)) == nil)
        // A row added above, and the view kept what is read in place.
        #expect(at(1230, 300).scroll(since: at(1200, 300)) == nil)
        // Less than half a point is noise.
        #expect(at(999.8, 0.2).scroll(since: at(1000, 0)) == nil)
        // An overscroll bounce at the end, out and back, and at the top.
        #expect(at(1060, -60).scroll(since: at(1000, 0)) == nil)
        #expect(at(1000, 0).scroll(since: at(1060, -60)) == nil)
        #expect(at(-40, 1040).scroll(since: at(0, 1000)) == nil)
        #expect(at(0, 1000).scroll(since: at(-40, 1040)) == nil)
    }
}
