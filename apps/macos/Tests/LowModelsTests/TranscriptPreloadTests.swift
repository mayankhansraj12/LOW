import Foundation
import LowClient
import LowProtocol
import Testing

@testable import LowModels

/// A shown session that follows its end and runs no turn holds its history by itself: pages
/// of `pageSize` fetched one after another in the background, up to `preloadMax` cells.
@MainActor
@Suite("Earlier history preloaded while the view follows")
struct TranscriptPreloadTests {
    /// A transcript of `host`'s session, preloading with a short gap, reset to its last
    /// `window` cells.
    func transcript(_ host: PagingHost, window: Int = 200, busy: Bool = false) -> TranscriptModel {
        let t = TranscriptModel(session: host.id, client: host.fake, env: .testing(preloads: true))
        t.preloadGap = .milliseconds(1)
        t.preloadDelay = .milliseconds(1)
        var state = host.state(window: window)
        state.status = Status(busy: busy, model: "m")
        t.reset(state)
        return t
    }

    /// A session of `host` attached, preloading with a short gap.
    func session(_ host: PagingHost, window: Int = 200, hello: Hello? = nil) async throws
        -> SessionModel
    {
        host.fake.reply(RPC.SessionAttach.self, with: host.state(window: window))
        let session = SessionModel(
            id: host.id, client: host.fake, env: .testing(hello: hello, preloads: true))
        session.transcript.preloadGap = .milliseconds(1)
        session.transcript.preloadDelay = .milliseconds(1)
        try await session.attach()
        return session
    }

    /// Turns the main actor until `condition` holds, at most twenty seconds: it returns as
    /// soon as it holds, and a loaded machine (other builds, CI) needs more than the ~1 s of
    /// an idle one for the 10,000-cell preload.
    func until(_ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(20)
        while !condition() && Date() < end { try await Task.sleep(for: .milliseconds(2)) }
    }

    /// Turns the main actor for `ms` milliseconds: nothing that is not due happens.
    func idle(_ ms: Int = 60) async throws {
        try await Task.sleep(for: .milliseconds(ms))
    }

    @Test("shown, following and idle: pages of 200 one after another until every cell is held")
    func preloads() async throws {
        let host = PagingHost(total: 1_300)
        let t = transcript(host)
        #expect(t.preloadMax == 10_000)
        try await until { !t.hasEarlier }
        #expect(t.cells.count == 1_300)
        #expect(host.pages.map(\.before) == [1_100, 900, 700, 500, 300, 100])
        #expect(host.pages.map(\.limit) == [200, 200, 200, 200, 200, 200])
        try await idle()
        #expect(host.pages.count == 6)
    }

    @Test("the first page waits for the session to have been shown a while")
    func delay() async throws {
        let host = PagingHost(total: 1_300)
        let t = TranscriptModel(session: host.id, client: host.fake, env: .testing(preloads: true))
        #expect(t.preloadDelay == .seconds(1) && t.preloadGap == .milliseconds(150))
        t.preloadDelay = .milliseconds(300)
        t.reset(host.state())
        try await idle()
        #expect(host.pages.isEmpty)
        try await until { !host.pages.isEmpty }
        #expect(host.pages.count == 1)
    }

    @Test("not while a turn runs; it resumes when the turn ends")
    func busy() async throws {
        let host = PagingHost(total: 1_300)
        let t = transcript(host, busy: true)
        try await idle()
        #expect(host.pages.isEmpty)
        t.apply(SessionUpdate(id: host.id, seq: 1, status: Status(busy: false, model: "m")))
        try await until { !t.hasEarlier }
        #expect(t.cells.count == 1_300)
    }

    @Test("not while the view is scrolled up; it resumes back on the end")
    func scrolledUp() async throws {
        let host = PagingHost(total: 1_300)
        let t = transcript(host)
        t.sampled(ScrollSample(offset: 1_000, distanceFromEnd: 0, viewHeight: 600))
        t.sampled(ScrollSample(offset: 600, distanceFromEnd: 400, viewHeight: 600))
        #expect(!t.follow.following)
        try await idle()
        #expect(host.pages.isEmpty)
        t.sampled(ScrollSample(offset: 1_000, distanceFromEnd: 0, viewHeight: 600))
        #expect(t.follow.following)
        try await until { !t.hasEarlier }
        #expect(t.cells.count == 1_300)
    }

    @Test("at most 10,000 cells held: the last page is what is left of that")
    func cap() async throws {
        let host = PagingHost(total: 12_000)
        let t = transcript(host, window: 300)
        try await until { t.cells.count >= 10_000 }
        #expect(t.cells.count == 10_000 && t.hasEarlier)
        #expect(host.pages.count == 49)
        #expect(host.pages.last?.limit == 100)
        try await idle()
        #expect(host.pages.count == 49)
    }

    @Test("parked: no page more, and one on its way is dropped; shown again, it goes on")
    func parked() async throws {
        let host = PagingHost(total: 1_300)
        host.held = true
        let session = try await session(host)
        let t = session.transcript
        try await until { host.pages.count == 1 }
        t.cutAfter = .seconds(30)
        await session.park()
        host.held = false
        try await idle()
        #expect(t.cells.count == 200 && host.pages.count == 1)
        try await session.unpark()
        try await until { !t.hasEarlier }
        #expect(t.cells.count == 1_300)
    }

    @Test("left at its end it keeps what was preloaded, and fetches nothing while off screen")
    func left() async throws {
        let host = PagingHost(total: 1_300)
        let session = try await session(host, window: 300)
        let t = session.transcript
        try await until { !t.hasEarlier }
        #expect(t.cells.count == 1_300)
        // Left following: the cut keeps up to `preloadMax`, so nothing preloaded is
        // dropped, and shown again nothing is fetched again.
        let pages = host.pages.count
        t.cutAfter = .zero
        await session.park()
        try await idle()
        #expect(t.cells.count == 1_300)
        try await session.unpark()
        try await idle()
        #expect(t.cells.count == 1_300 && host.pages.count == pages)

        // A page on its way while the session leaves: it lands and is kept, and no other
        // is asked for while the session is off screen.
        let other = PagingHost(total: 1_300)
        other.held = true
        let second = try await self.session(other, window: 300)
        let s = second.transcript
        try await until { other.pages.count == 1 }
        s.cutAfter = .zero
        await second.park()
        other.held = false
        try await until { s.cells.count > 200 }
        let landed = s.cells.count
        try await idle(300)
        #expect(landed > 200 && s.cells.count == landed)
        #expect(s.firstIndex == 1_300 - landed)
        #expect(other.pages.count == 1)
    }

    @Test("off in low-memory mode")
    func lowMemory() async throws {
        let host = PagingHost(total: 1_300)
        var hello = Hello.shellTest()
        hello.lowMemory = true
        let session = try await session(host, window: 100, hello: hello)
        #expect(session.transcript.preloadMax == 0)
        try await idle()
        #expect(host.pages.isEmpty)
    }
}
