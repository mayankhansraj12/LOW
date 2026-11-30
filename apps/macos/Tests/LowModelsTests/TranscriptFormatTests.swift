import Foundation
import LowModels
import LowProtocol
import Testing

/// The same vectors as `low-view`'s `format.rs` tests, so both apps print the same words.
@Suite("Transcript words and numbers (7.9)")
struct TranscriptFormatTests {
    typealias F = TranscriptFormat

    @Test("tokens and counts")
    func numbers() {
        let tokens: [(Int, String)] = [
            (0, "0"), (412, "412"), (999, "999"), (1000, "1K"), (1049, "1K"), (1432, "1.4K"),
            (8100, "8.1K"), (18_200, "18.2K"), (18_000, "18K"), (57_600, "57.6K"),
            (64_000, "64K"), (99_949, "99.9K"), (99_950, "100K"), (128_000, "128K"),
            (131_072, "131K"),
        ]
        for (n, want) in tokens { #expect(F.tokens(n) == want, "\(n)") }
        let counts: [(Int, String)] = [
            (0, "0"), (999, "999"), (1240, "1,240"), (1_048_576, "1,048,576"),
        ]
        for (n, want) in counts { #expect(F.count(n) == want) }
        let money: [(Double, String)] = [
            (0.042, "$0.042"), (0.012, "$0.012"), (1.37, "$1.37"), (0.9996, "$1.00"),
        ]
        for (usd, want) in money { #expect(F.money(usd) == want) }
        let speeds: [(Double, String)] = [
            (118, "118 tok/s"), (118.4, "118 tok/s"), (12.4, "12.4 tok/s"), (12, "12.0 tok/s"),
            (19.96, "20 tok/s"), (0, "0.0 tok/s"),
        ]
        for (v, want) in speeds { #expect(F.speed(v) == want, "\(v)") }
        #expect(F.words(1) == "1 word")
        #expect(F.words(96) == "96 words")
    }

    @Test("times and estimates")
    func times() {
        let elapsed: [(Double, String)] = [
            (0.9, "0:00"), (42, "0:42"), (725, "12:05"), (3725, "1 h 2 min"), (3600, "1 h"),
        ]
        for (s, want) in elapsed { #expect(F.elapsed(s) == want) }
        let took: [(Int, String)] = [
            (3200, "3.2 s"), (1000, "1.0 s"), (59_960, "1:00"), (65_000, "1:05"),
        ]
        for (ms, want) in took { #expect(F.took(ms) == want) }
        let estimates: [(Double, String)] = [
            (0.2, "1 s"), (31, "31 s"), (59.6, "1 min"), (150, "2.5 min"), (754, "13 min"),
            (3590, "1 h"), (4200, "1 h 10 min"), (7380, "2 h 5 min"),
        ]
        for (s, want) in estimates { #expect(F.estimate(s) == want, "\(s)") }
    }

    @Test("a turn's totals and a tool's details")
    func summaries() {
        var stats = TurnStats()
        stats.wallMs = 42_000
        stats.usage.input = 200
        stats.usage.cacheRead = 7900
        stats.usage.output = 412
        #expect(StatusFormat.turnSummary(stats) == "0:42 · input 8.1K · output 412 · 97 % cached")
        stats.usage.cacheRead = 0
        #expect(StatusFormat.turnSummary(stats) == "0:42 · input 200 · output 412")

        func s(_ detail: String?, _ tokens: Int, _ ms: Int, _ spilled: String?) -> ToolSummary {
            ToolSummary(
                ok: true, title: "", detail: detail, tokens: tokens, elapsedMs: ms,
                spilled: spilled)
        }
        let cases: [(ToolSummary, String)] = [
            (s("150 of 212 lines", 1432, 40, nil), "150 of 212 lines · 1.4K tok"),
            (s("exit 101", 0, 3200, nil), "exit 101 · 3.2 s"),
            (
                s("exit 0", 2100, 3000, "spill/0003-bash.txt"),
                "exit 0 · 2.1K tok · 3.0 s · capped"
            ),
            (s(nil, 0, 999, nil), ""),
        ]
        for (summary, want) in cases { #expect(F.toolDetails(summary) == want) }
        // Allow everything let it through: said last, in the same quiet details.
        var byMode = s("exit 0", 0, 0, nil)
        byMode.allowedByMode = true
        #expect(F.toolDetails(byMode) == "exit 0 · allowed by mode")
        byMode.detail = nil
        #expect(F.toolDetails(byMode) == F.allowedByMode)
        #expect(ToolDetails.taskDetails(byMode) == F.allowedByMode)
    }
}
