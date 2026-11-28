import Foundation
import LowClient
import LowModels
import LowProtocol
import Testing

// The settings fixture played on a FakeHost, with what the fixture does not record: a theme
// for each name `themes.list` gives, two projects, and jobs that start and wait for the
// test to send their events.

private struct HelloReply: Decodable {
    let result: Hello
}

private struct ThemeReply: Decodable {
    let result: Theme
}

enum SettingsFixture {
    static let parsekit: ProjectID = "5c1e0a9f3b7d"
    static let notes: ProjectID = "9a2f61c04e88"
    static let shared = URL(fileURLWithPath: "/Users/demo/shared", isDirectory: true)

    /// `hello` as hello.jsonl records it: 16 GB, not low-memory, `low-dark`.
    static func hello() throws -> Hello {
        let line = try #require(try Fixture.named("hello").lines.first { $0.method == nil })
        return try line.decode(HelloReply.self).result
    }

    /// The themes by name: `low-dark` from hello.jsonl, `low-light` from settings.jsonl,
    /// and the others drawn in low-dark's colours under their own names.
    static func themes() throws -> [String: Theme] {
        let dark = try hello().theme
        let reply = try #require(
            try Fixture.named("settings").lines.first {
                $0.method == nil && $0.message["result"]?["colors"] != nil
            })
        let light = try reply.decode(ThemeReply.self).result
        var themes = ["low-dark": dark, "low-light": light]
        for name in ["high-contrast", "mono", "sunset"] {
            themes[name] = Theme(name: name, dark: true, colors: dark.colors)
        }
        return themes
    }

    static let projects = [
        Project(
            id: parsekit, path: "/Users/demo/code/parsekit", name: "parsekit",
            lastOpened: 1_795_770_900, pinned: true, trusted: true),
        Project(
            id: notes, path: "/Users/demo/notes", name: "notes", lastOpened: 1_795_684_800),
    ]

    /// A FakeHost playing settings.jsonl, and a loaded model on it.
    @MainActor
    static func playing(
        hello: Hello? = nil, _ configure: (FakeHost) -> Void = { _ in }
    ) async throws -> (FakeHost, SettingsModel) {
        let host = FakeHost()
        FixturePlayer.install(try Fixture.named("settings"), on: host)
        let themes = try themes()
        host.on(RPC.ThemesGet.self) { params in
            guard let theme = themes[params.name] else {
                throw RPCError(.badParams, "unknown theme `\(params.name)`")
            }
            return theme
        }
        host.reply(RPC.ProjectsList.self, with: ProjectList(projects: projects))
        host.on(RPC.ProjectsUpdate.self) { change in
            var project = try #require(projects.first { $0.id == change.id })
            if let name = change.name { project.name = name.isEmpty ? "notes" : name }
            if let pinned = change.pinned { project.pinned = pinned }
            if let trusted = change.trusted { project.trusted = trusted }
            if let path = change.path { project.path = path }
            return project
        }
        host.reply(RPC.ProjectsRemove.self, with: Empty())
        host.reply(RPC.SettingsUnset.self, with: Empty())
        host.reply(RPC.KeymapSet.self, with: Empty())
        host.on(RPC.ProjectsAdd.self) { params in
            Project(
                id: "e04b7c2a91d3", path: params.path,
                name: URL(fileURLWithPath: params.path).lastPathComponent, lastOpened: 0)
        }
        let jobs = JobCounter()
        host.on(RPC.JobsStart.self) { start in
            JobStarted(
                job: Job(
                    id: JobID(jobs.next()), spec: start.spec, title: "", state: .running,
                    started: 0, updated: 0))
        }
        configure(host)
        let model = SettingsModel(
            client: host, env: .testing(hello: try hello ?? Self.hello(), folder: shared))
        model.system = SettingsSystem(isSet: { _ in false }, fileExists: { _ in true })
        host.start { events in
            for event in events { model.apply(event) }
        }
        await model.load()
        host.clearCalls()
        return (host, model)
    }

    /// A finished key check, as the host sends it.
    static func keyCheck(
        _ id: Int, _ provider: String, _ check: KeyCheck, models: [String] = [],
        message: String = "the key works"
    ) -> Job {
        Job(
            id: JobID(id), spec: .validateKey(provider: provider), title: "", state: .done,
            message: message,
            result: .validateKey(KeyCheckResult(provider: provider, check: check, models: models)),
            started: 0, updated: 1)
    }

    /// A finished model list.
    static func modelList(_ id: Int, _ provider: String, _ models: [String]) -> Job {
        Job(
            id: JobID(id), spec: .listModels(provider: provider), title: "", state: .done,
            message: "\(models.count) models",
            result: .listModels(
                ModelList(provider: provider, models: models.map { ListedModel(id: $0) })),
            started: 0, updated: 1)
    }
}

/// Job ids, 1 up.
final class JobCounter: @unchecked Sendable {
    private let lock = NSLock()
    private var last = 0

    func next() -> Int {
        lock.withLock {
            last += 1
            return last
        }
    }
}
