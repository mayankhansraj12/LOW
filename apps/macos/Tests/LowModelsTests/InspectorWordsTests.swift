import Foundation
import LowModels
import Testing

/// The tables of `low_view::format`'s tests (crates/low-view/src/format.rs), so the Mac
/// app writes numbers and times as the egui app and the bridge do (ui-spec 7.9).
@Suite("Inspector words and numbers")
struct InspectorWordsTests {
    @Test("tokens, counts, speeds, money and percentages")
    func numbers() {
        let tokens: [(Int, String)] = [
            (0, "0"), (412, "412"), (999, "999"), (1000, "1K"), (1049, "1K"), (1432, "1.4K"),
            (8100, "8.1K"), (18_200, "18.2K"), (18_000, "18K"), (57_600, "57.6K"),
            (64_000, "64K"), (99_949, "99.9K"), (99_950, "100K"), (128_000, "128K"),
            (131_072, "131K"),
        ]
        for (n, want) in tokens {
            #expect(InspectorWords.tokens(n) == want, "\(n)")
        }
        for (n, want) in [(0, "0"), (999, "999"), (1240, "1,240"), (1_048_576, "1,048,576")] {
            #expect(InspectorWords.count(n) == want)
        }
        let speeds: [(Double, String)] = [
            (118.0, "118 tok/s"), (118.4, "118 tok/s"), (12.4, "12.4 tok/s"),
            (12.0, "12.0 tok/s"), (19.96, "20 tok/s"), (0.0, "0.0 tok/s"),
        ]
        for (v, want) in speeds {
            #expect(InspectorWords.speed(v) == want, "\(v)")
        }
        let money: [(Double, String)] = [
            (0.042, "$0.042"), (0.012, "$0.012"), (1.37, "$1.37"), (0.9996, "$1.00"),
        ]
        for (usd, want) in money {
            #expect(InspectorWords.money(usd) == want, "\(usd)")
        }
        #expect(InspectorWords.percent(18_200, of: 64_000) == 28)
        #expect(InspectorWords.percent(1, of: 0) == 0)
        #expect(InspectorWords.percent(62.5, of: 100) == 63)
    }

    @Test("elapsed times, durations and estimates, short and spoken")
    func times() {
        for (s, want) in [
            (0.9, "0:00"), (42.0, "0:42"), (725.0, "12:05"), (3725.0, "1 h 2 min"),
            (226_002.0, "62 h 46 min"),
        ] {
            #expect(InspectorWords.elapsed(s) == want)
        }
        for (ms, want) in [(3200, "3.2 s"), (1000, "1.0 s"), (59_960, "1:00"), (65_000, "1:05")] {
            #expect(InspectorWords.took(ms: ms) == want)
        }
        let estimates: [(Double, String, String)] = [
            (0.2, "1 s", "1 second"), (31.0, "31 s", "31 seconds"),
            (59.6, "1 min", "1 minute"), (150.0, "2.5 min", "2.5 minutes"),
            (754.0, "13 min", "13 minutes"), (3590.0, "1 h", "1 hour"),
            (4200.0, "1 h 10 min", "1 hour 10 minutes"),
            (7380.0, "2 h 5 min", "2 hours 5 minutes"),
        ]
        for (s, short, spoken) in estimates {
            #expect(InspectorWords.estimate(s) == short, "\(s)")
            #expect(InspectorWords.estimateSpoken(s) == spoken, "\(s)")
        }
    }
}
