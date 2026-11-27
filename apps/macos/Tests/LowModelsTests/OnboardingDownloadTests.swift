import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Every job event maps to a download state of ui-spec 6.5, with its bar, facts and
/// buttons.
@Suite("Onboarding: download states from job events")
struct OnboardingDownloadTests {
    typealias Phase = OnboardingModel.DownloadPhase
    typealias Download = OnboardingModel.Download

    let spec = JobSpec.pull(spec: "granite-4.2-3b")

    private func job(
        _ state: JobState, done: Int = 0, total: Int = 0, note: String? = nil,
        message: String? = nil, result: JobResult? = nil, at: Int = 0
    ) -> Job {
        Job(
            id: 1, spec: spec, title: "Download granite-4.2-3b", state: state, done: done,
            total: total, note: note, message: message, result: result, started: 0, updated: at)
    }

    @Test("each job state maps to its download state")
    func table() {
        let pulled = PulledModel(
            model: "local/granite-4.2-3b", path: "/m/g.gguf", bytes: 2_034_219_520,
            fetched: 2_034_219_520, source: "https://huggingface.co/x")
        let cases: [(Job, Bool, Phase?)] = [
            (job(.queued), false, .downloading(done: 0, total: 0)),
            (job(.running, note: "finding the file"), false, .downloading(done: 0, total: 0)),
            (job(.running, done: 5, total: 10), false, .downloading(done: 5, total: 10)),
            (job(.running, done: 10, total: 10), false, .verifying(total: 10)),
            (
                job(.done, done: 10, total: 10, result: .pull(pulled)), false,
                .finished(bytes: 2_034_219_520, model: "local/granite-4.2-3b")
            ),
            (job(.done, done: 10, total: 10), false, .finished(bytes: 10, model: nil)),
            (job(.failed, message: "Connection lost"), false, .failed(reason: "Connection lost")),
            (job(.cancelled, done: 4, total: 10), true, .paused(done: 4, total: 10)),
            (job(.cancelled, done: 4, total: 10), false, .cancelled),
            (job(.unknown), false, nil),
        ]
        for (job, paused, phase) in cases {
            #expect(Phase.of(job, paused: paused) == phase, "\(job.state) paused \(paused)")
        }
    }

    @Test("bars, facts and buttons follow the table of 6.5")
    func rows() {
        var d = Download(spec: spec, row: "granite-4.2-3b", name: "granite-4.2-3b")
        d.update(job(.queued))
        #expect(d.fraction == nil, "no size yet: the spinner and words")
        #expect(d.actions == [.pause, .cancel])
        d.update(job(.running, note: "finding the file that fits this machine", at: 1))
        #expect(d.facts == "finding the file that fits this machine")
        d.update(job(.running, total: 3_400_000_000, note: "granite-4.2-8b-Q4_K_M.gguf", at: 2))
        #expect(d.file == "granite-4.2-8b-Q4_K_M.gguf")
        #expect(d.facts == "0 MB of 3.4 GB")
        d.update(
            job(
                .running, done: 2_100_000_000, total: 3_400_000_000,
                note: "granite-4.2-8b-Q4_K_M.gguf, 14.0 MB/s", at: 152))
        #expect(d.bytesPerSecond == 14_000_000)
        #expect(d.facts == "2.1 of 3.4 GB · 14 MB/s · about 1.5 min left")
        #expect(d.percent == 62)
        #expect(d.fraction == Double(2_100_000_000) / Double(3_400_000_000))
        #expect(d.progressName == "Downloading granite-4.2-3b")

        var cancelled = d
        cancelled.update(job(.cancelled, done: 1_200_000_000, total: 4_600_000_000))
        #expect(cancelled.phase == .cancelled, "cancelled without Pause")

        d.update(job(.running, done: 3_400_000_000, total: 3_400_000_000, at: 300))
        #expect(d.phase == .verifying(total: 3_400_000_000))
        #expect(d.facts == "Checking SHA-256")
        #expect(d.actions.isEmpty)

        var failed = d
        failed.update(job(.failed, message: "The file did not match its checksum"))
        #expect(failed.facts == "The file did not match its checksum")
        #expect(failed.detail == "The part already downloaded is kept.")
        #expect(failed.actions == [.retry, .remove])

        let pulled = PulledModel(
            model: "local/granite-4.2-8b", path: "/m/granite-4.2-8b-Q4_K_M.gguf",
            bytes: 3_400_000_000, fetched: 3_400_000_000, source: "https://huggingface.co/x")
        d.update(job(.done, done: 3_400_000_000, total: 3_400_000_000, result: .pull(pulled)))
        #expect(d.facts == "Finished · 3.4 GB · added as local/granite-4.2-8b")
        #expect(d.actions.isEmpty)
        #expect(d.detail == nil)
        #expect(
            OnboardingModel.DownloadAction.allCases.map(\.title) == [
                "Pause", "Resume", "Cancel", "Retry", "Remove",
            ])
    }

    @Test("the fixture's events, in order")
    func fixture() throws {
        let events = try Fixture.named("jobs_pull").events().compactMap { event -> Job? in
            if case .job(let job) = event, job.id == 1 { return job }
            return nil
        }
        #expect(events.count == 5)
        var d = Download(spec: spec, row: "granite-4.2-3b", name: "granite-4.2-3b")
        var facts: [String] = []
        for event in events {
            d.update(event)
            facts.append(d.facts)
        }
        #expect(
            facts == [
                "finding the file that fits this machine",
                "0 MB of 2.0 GB",
                "537 MB of 2.0 GB · 19 MB/s · about 1.3 min left",
                "1.6 of 2.0 GB · 18 MB/s · about 23 s left",
                "Finished · 2.0 GB · added as local/granite-4.2-3b",
            ])
    }
}
