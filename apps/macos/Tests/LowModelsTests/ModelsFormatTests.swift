import LowModels
import Testing

/// The vectors of `low_view::format`'s own tests, so both apps write the same words.
@Suite("Words and numbers of the model manager")
struct ModelsFormatTests {
    @Test(
        "sizes in bytes: GB with one decimal from 1 GB, else whole MB",
        arguments: [
            (3_400_000_000, "3.4 GB"), (6_000_000_000, "6.0 GB"), (999_600_000, "1.0 GB"),
            (412_000_000, "412 MB"), (14_200_000, "14 MB"), (2_034_219_520, "2.0 GB"),
            (0, "0 MB"),
        ])
    func bytes(n: Int, want: String) {
        #expect(ModelsFormat.bytes(n) == want)
    }

    @Test("memory in MiB, parts of a whole, and rates")
    func memoryAndParts() {
        #expect(ModelsFormat.memory(10_854) == "10.6 GB")
        #expect(ModelsFormat.memory(16_384) == "16.0 GB")
        #expect(ModelsFormat.memory(512) == "512 MB")
        #expect(ModelsFormat.memory(4437) == "4.3 GB")
        #expect(ModelsFormat.memory(8090, of: 10_854) == "7.9 of 10.6 GB")
        #expect(ModelsFormat.bytes(2_100_000_000, of: 3_400_000_000) == "2.1 of 3.4 GB")
        #expect(ModelsFormat.bytes(412_000_000, of: 3_400_000_000) == "412 MB of 3.4 GB")
        #expect(ModelsFormat.bytesPerSecond(14_000_000) == "14 MB/s")
    }

    @Test("percentages are whole, rounded half up; 0 of nothing is 0")
    func percent() {
        #expect(ModelsFormat.percent(18_200, of: 64_000) == "28 %")
        #expect(ModelsFormat.percent(1, of: 0) == "0 %")
        #expect(ModelsFormat.percentValue(62.5, of: 100) == 63)
    }

    @Test(
        "estimates claim no false precision",
        arguments: [
            (0.2, "1 s"), (31.0, "31 s"), (59.6, "1 min"), (150.0, "2.5 min"),
            (754.0, "13 min"), (3590.0, "1 h"), (4200.0, "1 h 10 min"), (7380.0, "2 h 5 min"),
        ])
    func estimate(secs: Double, want: String) {
        #expect(ModelsFormat.estimate(secs) == want)
    }

    @Test("contexts as the fit planner names them; host text in sentence case")
    func contextAndSentence() {
        #expect(ModelsFormat.context(65_536) == "64K")
        #expect(ModelsFormat.context(32_768) == "32K")
        #expect(ModelsFormat.context(512) == "512")
        #expect(ModelsFormat.sentence("finding the file") == "Finding the file")
        #expect(ModelsFormat.sentence("`x` failed") == "`x` failed")
        #expect(ModelsFormat.sentence("") == "")
    }
}
