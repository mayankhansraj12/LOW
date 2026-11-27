import Foundation
import LowClient
import LowProtocol
import Observation

/// Background jobs (downloads, key checks, model lists), kept up to date by `job.event`.
/// (Package S7.)
@MainActor @Observable public final class JobsModel: AppPart {
    public private(set) var jobs: [JobID: Job] = [:]

    @ObservationIgnored private let client: any LowClient
    @ObservationIgnored private let env: AppEnvironment

    public init(client: any LowClient, env: AppEnvironment) {
        self.client = client
        self.env = env
    }

    /// Newest first.
    public var list: [Job] { jobs.values.sorted { $0.id > $1.id } }
    public var running: [Job] { list.filter { !$0.state.isFinished } }

    public func load() async throws {
        for job in try await client.jobs() { jobs[job.id] = job }
    }

    @discardableResult
    public func start(_ spec: JobSpec) async throws -> Job {
        let job = try await client.startJob(spec)
        if jobs[job.id] == nil { jobs[job.id] = job }
        return job
    }

    public func cancel(_ id: JobID) async throws {
        try await client.cancelJob(id)
    }

    public func apply(_ event: HostEvent) {
        if case .job(let job) = event { jobs[job.id] = job }
    }
}
