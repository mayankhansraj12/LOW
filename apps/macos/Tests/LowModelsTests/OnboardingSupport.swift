import Foundation
import LowClient
import LowModels
import LowProtocol

/// An onboarding model on a `FakeHost`, its events delivered as the app delivers them,
/// and every hand-off to the app recorded.
@MainActor
final class OnboardingHarness {
    let host: FakeHost
    let env: AppEnvironment
    let model: OnboardingModel
    private(set) var handoffs: [OnboardingModel.Handoff] = []

    /// 2026-11-27 12:00 UTC.
    static let now = Date(timeIntervalSince1970: 1_795_780_800)

    init(fixture: String? = "jobs_pull", hello: Hello? = nil, folder: URL? = nil) throws {
        host = FakeHost()
        if let fixture { FixturePlayer.install(try Fixture.named(fixture), on: host) }
        env = .testing(hello: hello, folder: folder, now: OnboardingHarness.now)
        let model = OnboardingModel(client: host, env: env)
        self.model = model
        host.start { events in
            for event in events { model.apply(event) }
        }
        model.handoff = { [weak self] handoff in self?.handoffs.append(handoff) }
    }

    /// Wait until the host has delivered everything and onboarding has done what that
    /// started (a model list after a key check, the default model after a download).
    func drain() async {
        for _ in 0..<4 {
            await host.settle()
            await model.settle()
        }
    }

    /// The params of every `settings.set`, as `key: value`.
    var settings: [String: JSONValue] {
        var out: [String: JSONValue] = [:]
        for p in host.params(of: "settings.set") {
            if let key = p["key"]?.stringValue, let value = p["value"] { out[key] = value }
        }
        return out
    }

    /// The specs of every `jobs.start`.
    var jobSpecs: [JSONValue] {
        host.params(of: "jobs.start").compactMap { $0["spec"] }
    }

    /// Answer the calls Start makes: `projects.add` (a project per path) and
    /// `session.open` (a new session).
    func answerStart(session: SessionID = "20261127-1200-first1", model: String) {
        host.on(RPC.ProjectsAdd.self) { params in
            let name = URL(fileURLWithPath: params.path).lastPathComponent
            return Project(
                id: ProjectID(String(name.prefix(12))), path: params.path, name: name,
                lastOpened: 1_795_780_800)
        }
        host.on(RPC.SessionOpen.self) { request in
            SessionOpened(id: session, project: request.project, model: model)
        }
    }
}

/// Jobs answered by hand: `jobs.start` returns a queued job numbered from `first`, and the
/// test sends its events.
final class ScriptedJobs: @unchecked Sendable {
    private let lock = NSLock()
    private var next: Int
    private var started: [JobSpec] = []

    /// Every spec started, in order.
    var specs: [JobSpec] { lock.withLock { started } }

    init(on host: FakeHost, first: Int = 1) {
        next = first
        host.on(RPC.JobsStart.self) { [self] params in
            let id = lock.withLock { () -> Int in
                started.append(params.spec)
                defer { next += 1 }
                return next
            }
            return JobStarted(job: ScriptedJobs.job(id, params.spec, .queued))
        }
        host.on(RPC.JobsCancel.self) { _ in Empty() }
    }

    /// A job as the host sends it: the spec without its key.
    static func job(
        _ id: Int, _ spec: JobSpec, _ state: JobState, done: Int = 0, total: Int = 0,
        note: String? = nil, message: String? = nil, result: JobResult? = nil, at: Int = 0
    ) -> Job {
        var spec = spec
        if case .validateKey(let provider, _) = spec { spec = .validateKey(provider: provider) }
        return Job(
            id: JobID(id), spec: spec, title: "job \(id)", state: state, done: done,
            total: total, note: note, message: message, result: result, started: 0, updated: at)
    }
}

extension Project {
    static func named(_ name: String, daysAgo: Int) -> Project {
        Project(
            id: ProjectID("p-\(name)"), path: "/work/\(name)", name: name,
            lastOpened: 1_795_780_800 - daysAgo * 86_400)
    }
}

/// A folder that exists, for "Choose a folder…" and drops.
func temporaryFolder(_ name: String) throws -> URL {
    let url = FileManager.default.temporaryDirectory
        .appendingPathComponent("low-onboarding-\(getpid())", isDirectory: true)
        .appendingPathComponent(name, isDirectory: true)
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}
