import Foundation
import LowModels
import Testing

@Suite("Words and numbers")
struct DockFormatTests {
    @Test("numbers, speeds, money and times follow 7.9")
    func formats() {
        for (n, text) in [
            (0, "0"), (412, "412"), (999, "999"), (1000, "1K"), (1049, "1K"), (1432, "1.4K"),
            (8100, "8.1K"), (18_200, "18.2K"), (18_000, "18K"), (57_600, "57.6K"),
            (64_000, "64K"), (99_949, "99.9K"), (99_950, "100K"), (128_000, "128K"),
            (131_072, "131K"),
        ] {
            #expect(StatusFormat.tokens(n) == text, "\(n)")
        }
        for (n, text) in [(0, "0"), (999, "999"), (1240, "1,240"), (1_048_576, "1,048,576")] {
            #expect(StatusFormat.count(n) == text)
        }
        for (v, text) in [
            (118.0, "118 tok/s"), (118.4, "118 tok/s"), (12.4, "12.4 tok/s"),
            (12.0, "12.0 tok/s"), (19.96, "20 tok/s"), (0.0, "0.0 tok/s"),
        ] {
            #expect(StatusFormat.speed(v) == text, "\(v)")
        }
        for (n, text) in [
            (3_400_000_000, "3.4 GB"), (6_000_000_000, "6.0 GB"), (999_600_000, "1.0 GB"),
            (412_000_000, "412 MB"), (14_200_000, "14 MB"),
        ] {
            #expect(StatusFormat.bytes(n) == text)
        }
        #expect(StatusFormat.memory(mib: 10_854) == "10.6 GB")
        #expect(StatusFormat.memory(mib: 512) == "512 MB")
        #expect(StatusFormat.memory(8090, of: 10_854) == "7.9 of 10.6 GB")
        #expect(StatusFormat.memory(412, of: 10_854) == "412 MB of 10.6 GB")
        for (usd, text) in [
            (0.042, "$0.042"), (0.012, "$0.012"), (1.37, "$1.37"), (0.9996, "$1.00"),
            (2.445, "$2.45"),
        ] {
            #expect(StatusFormat.money(usd) == text)
        }
        #expect(StatusFormat.percent(18_200, of: 64_000) == 28)
        #expect(StatusFormat.percent(1, of: 0) == 0)
        for (s, text) in [
            (0.9, "0:00"), (42.0, "0:42"), (725.0, "12:05"), (3725.0, "1 h 2 min"),
            (226_002.0, "62 h 46 min"),
        ] {
            #expect(StatusFormat.elapsed(s) == text)
        }
        for (s, short, spoken) in [
            (0.2, "1 s", "1 second"), (31.0, "31 s", "31 seconds"), (59.6, "1 min", "1 minute"),
            (150.0, "2.5 min", "2.5 minutes"), (754.0, "13 min", "13 minutes"),
            (3590.0, "1 h", "1 hour"), (4200.0, "1 h 10 min", "1 hour 10 minutes"),
            (7380.0, "2 h 5 min", "2 hours 5 minutes"),
        ] {
            #expect(StatusFormat.estimate(s) == short, "\(s)")
            #expect(StatusFormat.estimateSpoken(s) == spoken, "\(s)")
        }
    }

    @Test("where a model runs, by its provider")
    func places() {
        #expect(ModelPlace.of("local/granite-4.2-3b") == .computer)
        #expect(ModelPlace.of("anthropic/claude-sonnet-5") == .cloud)
        #expect(ModelPlace.of("openrouter/vendor/model") == .cloud)
        #expect(ModelPlace.of("ollama/qwen3:8b") == .server)
        #expect(ModelPlace.of("lab/qwen3-32b") == .server)
        #expect(ModelPlace.name("local/granite-4.2-3b") == "granite-4.2-3b")
        #expect(ModelPlace.name("openrouter/vendor/model") == "vendor/model")
    }
}
