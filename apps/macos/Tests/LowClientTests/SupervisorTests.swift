import Foundation
import LowClient
import Testing

@Suite("Supervisor restart budget")
struct SupervisorTests {
    let t0 = ContinuousClock.now

    func at(_ seconds: Int) -> ContinuousClock.Instant {
        t0 + .seconds(seconds)
    }

    @Test("three restarts a minute: the fourth waits for the oldest to leave the window")
    func threeAMinute() {
        let rules = Supervisor()
        #expect(rules.limit == 3)
        #expect(rules.window == .seconds(60))
        #expect(rules.delay(after: [], now: at(0)) == .zero)
        #expect(rules.delay(after: [at(0)], now: at(1)) == .zero)
        #expect(rules.delay(after: [at(0), at(1)], now: at(2)) == .zero)
        #expect(rules.delay(after: [at(0), at(1), at(2)], now: at(3)) == .seconds(57))
        // Order does not matter, and old restarts are forgotten.
        #expect(rules.delay(after: [at(2), at(0), at(1)], now: at(30)) == .seconds(30))
        #expect(rules.delay(after: [at(0), at(1), at(2)], now: at(60)) == .zero)
        #expect(rules.delay(after: [at(0), at(50), at(55), at(58)], now: at(59)) == .seconds(51))
    }

    @Test("other budgets, and none")
    func otherBudgets() {
        let one = Supervisor(limit: 1, window: .seconds(10))
        #expect(one.delay(after: [at(0)], now: at(4)) == .seconds(6))
        #expect(one.delay(after: [at(0)], now: at(10)) == .zero)
        #expect(Supervisor(limit: 0).delay(after: [], now: at(0)) == nil)
    }
}
