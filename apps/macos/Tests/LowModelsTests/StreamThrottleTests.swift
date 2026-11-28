import Foundation
import LowModels
import Testing

/// Streamed text is drawn at most `stream_fps` times a second (7.6, 10.2).
@Suite("The stream throttle")
struct StreamThrottleTests {
    let t0 = Date(timeIntervalSinceReferenceDate: 1000)

    @Test("text that grows within an interval of the last redraw waits for the next slot")
    func slots() {
        var throttle = StreamThrottle(fps: 30)
        #expect(throttle.decide(t0) == .now)
        throttle.drew(t0)
        let slot = t0.addingTimeInterval(1.0 / 30)
        #expect(throttle.decide(t0.addingTimeInterval(0.010)) == .at(slot))
        #expect(throttle.decide(t0.addingTimeInterval(0.030)) == .at(slot))
        #expect(throttle.decide(slot) == .now)
        throttle.fps = 20
        #expect(throttle.interval == 0.05)
        throttle.fps = 0
        #expect(throttle.fps == 1)
    }

    /// 1,000 deltas over two seconds, one every 2 ms, drawn as the model draws them: at
    /// most 30 redraws a second, and the last delta is always drawn.
    @Test("a burst of deltas is drawn at most 30 times a second")
    func burst() {
        var throttle = StreamThrottle(fps: 30)
        var draws: [Date] = []
        var waitingUntil: Date?
        var lastDelta = t0
        for i in 0..<1000 {
            let now = t0.addingTimeInterval(Double(i) * 0.002)
            lastDelta = now
            if let due = waitingUntil, now >= due {
                draws.append(due)
                throttle.drew(due)
                waitingUntil = nil
            }
            switch throttle.decide(now) {
            case .now:
                draws.append(now)
                throttle.drew(now)
            case .at(let date):
                waitingUntil = waitingUntil ?? date
            }
        }
        if let due = waitingUntil { draws.append(due) }
        #expect(draws.last! >= lastDelta)
        for second in 0..<2 {
            // Slots are added up 1/30 s at a time: allow for their rounding at the boundary.
            let start = t0.addingTimeInterval(Double(second) - 1e-6)
            let inSecond = draws.filter { $0 >= start && $0 < start.addingTimeInterval(1) }
            #expect(inSecond.count <= 30, "second \(second): \(inSecond.count)")
            #expect(inSecond.count >= 29)
        }
        for (a, b) in zip(draws, draws.dropFirst()) {
            #expect(b.timeIntervalSince(a) >= 1.0 / 30 - 1e-9)
        }
    }
}
