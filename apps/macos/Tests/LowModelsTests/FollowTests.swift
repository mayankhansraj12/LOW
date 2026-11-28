import Foundation
import LowModels
import LowProtocol
import Testing

/// Following the end and the "Jump to latest" pill (7.6, 5.25), as a state machine.
@Suite("Following the end of the transcript (7.6)")
struct FollowTests {
    let approval = PendingView.approval(
        .init(id: 1, title: "edit src/parse.rs", kind: .edit, previewKind: .diff))
    let ask = PendingView.ask(.init(id: 2, question: "All tests?", options: ["Yes"]))

    @Test("it starts following; an upward scroll stops it at once; the pill appears")
    func scrollUp() {
        var f = FollowState()
        #expect(f.following)
        #expect(f.pill(firstPending: nil) == nil)
        f.handle(.scrolled(.up, distanceFromEnd: 2))
        #expect(!f.following)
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

        f.handle(.scrolled(.up, distanceFromEnd: 400))
        f.handle(.sent)
        #expect(f.following)
        #expect(f.pill(firstPending: nil) == nil)
    }

    @Test("near the end it follows again without a downward scroll; farther it does not")
    func settled() {
        var f = FollowState()
        f.handle(.scrolled(.up, distanceFromEnd: 300))
        f.handle(.contentArrived)
        f.handle(.settled(distanceFromEnd: 25))
        #expect(!f.following)
        #expect(f.pill(firstPending: nil) == .newContent)
        // The content shrank under the view (an approval answered, reasoning folded).
        f.handle(.settled(distanceFromEnd: 0))
        #expect(f.following)
        #expect(f.pill(firstPending: nil) == nil)
        // While it follows, a sample changes nothing.
        f.handle(.settled(distanceFromEnd: 900))
        #expect(f.following)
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

    @Test("an approval or question that arrives does not scroll the view; the pill says so")
    func requestsWaiting() {
        var f = FollowState()
        f.handle(.scrolled(.up, distanceFromEnd: 300))
        f.handle(.contentArrived)
        #expect(!f.following)
        #expect(f.pill(firstPending: approval) == .approval)
        #expect(JumpPill.approval.label == "Approval needed")
        #expect(f.pill(firstPending: ask) == .question)
        #expect(JumpPill.question.label == "Question waiting")
        // While following, nothing shows.
        f.handle(.jumped)
        #expect(f.pill(firstPending: approval) == nil)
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
    }
}
