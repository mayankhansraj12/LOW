import Foundation
import LowModels
import Testing

/// The numbers onboarding prints follow `low_view::format` (its tests' vectors) and the
/// rules of `low_core` it mirrors.
@Suite("Onboarding: words and numbers")
struct OnboardingFormatTests {
    typealias F = OnboardingFormat
    typealias Local = OnboardingModel.LocalPath

    @Test("sizes, memory, rates and percentages")
    func numbers() {
        #expect(F.bytes(0) == "0 MB")
        #expect(F.bytes(412_000_000) == "412 MB")
        #expect(F.bytes(999_400_000) == "999 MB")
        #expect(F.bytes(3_400_000_000) == "3.4 GB")
        #expect(F.bytes(2_034_219_520) == "2.0 GB")
        #expect(F.bytes(2_100_000_000, of: 3_400_000_000) == "2.1 of 3.4 GB")
        #expect(F.bytes(412_000_000, of: 3_400_000_000) == "412 MB of 3.4 GB")
        #expect(F.memory(mib: 410) == "410 MB")
        #expect(F.memory(mib: 10_854) == "10.6 GB")
        #expect(F.memory(mib: 4437) == "4.3 GB")
        #expect(F.wholeMemory(mib: 16384) == "16 GB")
        #expect(F.rate(bytesPerSecond: 14_000_000) == "14 MB/s")
        #expect(F.percent(62, of: 100) == 62)
        #expect(F.percent(1, of: 3) == 33)
        #expect(F.percent(5, of: 0) == 0)
        #expect(F.contextK(65536) == "64K")
        #expect(F.contextK(512) == "512")
        #expect(F.count(1, "model") == "1 model")
        #expect(F.count(14, "model") == "14 models")
    }

    @Test("estimates claim no false precision")
    func estimates() {
        for (secs, want) in [
            (0.2, "1 s"), (31, "31 s"), (59.4, "59 s"), (60, "1 min"), (150, "2.5 min"),
            (599, "10 min"), (840, "14 min"), (4200, "1 h 10 min"), (7200, "2 h"),
        ] as [(Double, String)] {
            #expect(F.estimate(seconds: secs) == want, "\(secs)")
        }
    }

    @Test("paths and times")
    func pathsAndTimes() {
        #expect(F.prettyPath("/Users/demo/code/api", home: "/Users/demo") == "~/code/api")
        #expect(F.prettyPath("/Users/demo", home: "/Users/demo/") == "~")
        #expect(F.prettyPath("/Users/demolition/x", home: "/Users/demo") == "/Users/demolition/x")
        let now = Date(timeIntervalSince1970: 1_795_780_800)
        #expect(F.ago(now.addingTimeInterval(-2 * 86_400), now: now) == "2 days ago")
        #expect(F.ago(now.addingTimeInterval(-21 * 86_400), now: now) == "3 weeks ago")
    }

    @Test("the fit guess and the suggestion of low-core")
    func lowCoreRules() {
        // `likely_fits`: the smallest file plus 1.5 GiB of room.
        #expect(Local.likelyFits(gb: 3.0, budgetMb: 4437))
        #expect(!Local.likelyFits(gb: 3.4, budgetMb: 4437))
        #expect(Local.need(gb: 3.4) == 4779)
        // `default_pick`: the largest within 60 % of the budget, else the smallest.
        let sizes = [1.5, 2.0, 3.0]
        #expect(Local.defaultPick(sizes, budgetMb: 4437) == 1)
        #expect(Local.defaultPick([3.0], budgetMb: 4437) == 0)
        #expect(Local.defaultPick([], budgetMb: 4437) == nil)
        #expect(
            Local.tooBig(needMb: 14_950, budgetMb: 10_854)
                == "Needs 14.6 GB; this computer has 10.6 GB for models.")
    }
}
