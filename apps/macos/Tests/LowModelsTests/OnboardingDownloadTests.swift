import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

/// Every job event maps to a download state of ui-spec 6.5, with its bar, facts and
/// buttons, and the buttons go through the right calls.
@MainActor
@Suite("Onboarding: download states from job events")
struct OnboardingDownloadTests {
    typealias Phase = OnboardingModel.DownloadPhase
    typealias Download = OnboardingModel.Download

    let spec = JobSpec.pull(spec: "granite-4.2-3b")

    private func job(
        _ state: JobState, done: Int = 0, total: Int = 0, note: String? = nil,
        message: String? = nil, result: JobResult? = nil, at: Int = 0
    ) -> Job {
        ScriptedJobs.job(
            1, spec, state, done: done, total: total, note: note, message: message,
            result: result, at: at)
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
        failed.update(
            job(
                .failed, done: 1_700_000_000, total: 3_400_000_000,
                message: "The file did not match its checksum"))
        #expect(failed.facts == "The file did not match its checksum")
        #expect(failed.fraction == 0.5, "the bar shows the part kept")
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

    @Test("Pause, Resume, Cancel, Retry and Remove go through the host")
    func buttons() async throws {
        let h = try OnboardingHarness()
        let jobs = ScriptedJobs(on: h.host)
        h.model.getStarted()
        await h.drain()
        await h.model.local.download("granite-4.2-3b")
        let spec = JobSpec.pull(spec: "granite-4.2-3b")
        let total = 4_600_000_000
        h.host.emit(
            .job(ScriptedJobs.job(1, spec, .running, done: 100_000_000, total: total, at: 5)))
        await h.drain()
        #expect(h.model.local.download?.actions == [.pause, .cancel])

        // Pause: the host cancels the job, and the row reads as paused.
        await h.model.local.perform(.pause)
        #expect(h.host.params(of: "jobs.cancel") == [["job": 1]])
        h.host.emit(
            .job(ScriptedJobs.job(1, spec, .cancelled, done: 1_200_000_000, total: total, at: 9)))
        await h.drain()
        #expect(h.model.local.download?.phase == .paused(done: 1_200_000_000, total: total))
        #expect(h.model.local.download?.facts == "Paused at 1.2 of 4.6 GB")
        #expect(h.model.local.download?.actions == [.resume, .cancel])

        // Resume: the same spec again; the host goes on from the part it kept.
        await h.model.local.perform(.resume)
        #expect(jobs.specs == [spec, spec])
        h.host.emit(
            .job(ScriptedJobs.job(2, spec, .running, done: 1_300_000_000, total: total, at: 12)))
        await h.drain()
        #expect(h.model.local.download?.phase == .downloading(done: 1_300_000_000, total: total))
        // A late event of the paused job changes nothing.
        h.host.emit(.job(ScriptedJobs.job(1, spec, .failed, message: "late", at: 13)))
        await h.drain()
        #expect(h.model.local.download?.phase == .downloading(done: 1_300_000_000, total: total))

        // Fails: Retry starts it again; Remove takes the row away.
        h.host.emit(.job(ScriptedJobs.job(2, spec, .failed, message: "Connection lost", at: 20)))
        await h.drain()
        #expect(h.model.local.download?.phase == .failed(reason: "Connection lost"))
        await h.model.local.perform(.retry)
        #expect(jobs.specs.count == 3)
        h.host.emit(.job(ScriptedJobs.job(3, spec, .failed, message: "Connection lost", at: 30)))
        await h.drain()
        await h.model.local.perform(.remove)
        #expect(h.model.local.download == nil)

        // Cancel while it runs: the row goes away once the host says so.
        await h.model.local.download("granite-4.2-3b")
        h.host.emit(.job(ScriptedJobs.job(4, spec, .running, done: 10, total: 1000, at: 40)))
        await h.drain()
        await h.model.local.perform(.cancel)
        #expect(h.host.params(of: "jobs.cancel").last == ["job": 4])
        #expect(h.model.local.download != nil)
        h.host.emit(.job(ScriptedJobs.job(4, spec, .cancelled, done: 10, total: 1000, at: 41)))
        await h.drain()
        #expect(h.model.local.download == nil)
    }

    @Test("a pull that finishes without adding a model says why")
    func finishedWithoutModel() async throws {
        let h = try OnboardingHarness()
        _ = ScriptedJobs(on: h.host)
        h.model.getStarted()
        await h.drain()
        await h.model.local.download("granite-4.2-3b")
        let pulled = PulledModel(
            model: nil, path: "/m/g.gguf", bytes: 100, fetched: 100,
            source: "https://huggingface.co/x")
        h.host.emit(
            .job(
                ScriptedJobs.job(
                    1, .pull(spec: "granite-4.2-3b"), .done, done: 100, total: 100,
                    message: "Downloaded, but config.toml could not be written",
                    result: .pull(pulled))))
        await h.drain()
        #expect(h.model.local.download?.phase == .finished(bytes: 100, model: nil))
        #expect(h.model.local.error == "Downloaded, but config.toml could not be written")
        #expect(h.model.local.choice == .pull(spec: "granite-4.2-3b", row: "granite-4.2-3b"))
    }

    @Test("events that arrive before jobs.start answers are kept and replayed")
    func early() async throws {
        let h = try OnboardingHarness()
        let spec = JobSpec.pull(spec: "granite-4.2-3b")
        let pulled = PulledModel(
            model: "local/granite-4.2-3b", path: "/m/g.gguf", bytes: 100, fetched: 100,
            source: "https://huggingface.co/x")
        // The host answers late: the job has run and finished by then.
        h.host.on(RPC.JobsStart.self) { [host = h.host] params in
            host.emit(.job(ScriptedJobs.job(9, params.spec, .running, done: 50, total: 100)))
            host.emit(
                .job(
                    ScriptedJobs.job(
                        9, params.spec, .done, done: 100, total: 100, result: .pull(pulled))))
            await host.settle()
            return JobStarted(job: ScriptedJobs.job(9, params.spec, .queued))
        }
        h.model.getStarted()
        await h.drain()
        await h.model.local.download("granite-4.2-3b")
        await h.drain()
        #expect(h.model.local.download?.spec == spec)
        #expect(
            h.model.local.download?.phase == .finished(bytes: 100, model: "local/granite-4.2-3b"))
    }
}
