import Foundation
import LowClient
import LowProtocol

/// What the parts of onboarding share: the client, the environment, the jobs they started
/// and the work they started on their own (a model list after a key check, the default
/// model after a download), which `settle()` waits for.
@MainActor final class OnboardingContext {
    let client: any LowClient
    let env: AppEnvironment
    let jobs: OnboardingJobs
    private var tasks: [Int: Task<Void, Never>] = [:]
    private var nextTask = 0

    init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
        jobs = OnboardingJobs(client: client)
    }

    /// Run work started by an event rather than by the user.
    func spawn(_ work: @escaping @MainActor () async -> Void) {
        let id = nextTask
        nextTask += 1
        tasks[id] = Task { [weak self] in
            await work()
            self?.tasks[id] = nil
        }
    }

    /// Wait until the work started by events has finished, including work it started.
    func settle() async {
        while let task = tasks.values.first {
            await task.value
        }
    }

    var isBusy: Bool { !tasks.isEmpty }

    /// Why something onboarding did failed, in the host's words.
    nonisolated static func describe(_ error: any Error) -> String {
        if let e = error as? LowError { return e.description }
        return "\(error)"
    }
}

/// The host jobs onboarding started, each with the part that reads its events. A job can
/// change before `jobs.start` answers (the host sends `job.event` as soon as it runs), so
/// events for jobs not known yet are kept while a start is under way, and replayed once
/// it answers. Mirrors the `early` map of `low_view::app::reduce`.
@MainActor final class OnboardingJobs {
    /// Jobs whose events are kept before their start answers, at most.
    static let earlyLimit = 16

    typealias Owner = @MainActor (Job) -> Void

    private let client: any LowClient
    private var owners: [JobID: Owner] = [:]
    private var early: [JobID: [Job]] = [:]
    private var starting = 0

    init(client: any LowClient) {
        self.client = client
    }

    /// Start a job; `owner` gets the job as `jobs.start` returns it and every event after,
    /// in order. Returns the job's id.
    @discardableResult
    func start(_ spec: JobSpec, owner: @escaping Owner) async throws -> JobID {
        starting += 1
        defer {
            starting -= 1
            if starting == 0 { early.removeAll() }
        }
        let job = try await client.startJob(spec)
        owners[job.id] = owner
        if let waiting = early.removeValue(forKey: job.id), !waiting.isEmpty {
            for event in waiting { apply(event) }
        } else {
            apply(job)
        }
        return job.id
    }

    func cancel(_ id: JobID) async throws {
        try await client.cancelJob(id)
    }

    /// Stop passing a job's events on.
    func forget(_ id: JobID) {
        owners[id] = nil
    }

    func apply(_ job: Job) {
        if let owner = owners[job.id] {
            // A finished job sends nothing more.
            if job.state.isFinished { owners[job.id] = nil }
            owner(job)
        } else if starting > 0, early[job.id] != nil || early.count < Self.earlyLimit {
            early[job.id, default: []].append(job)
        }
    }
}
