import Foundation
import LowClient
import LowProtocol
import Testing

/// The real host, `low host --stdio --mock SCRIPT`, when `LOW_HOST_BIN` names it:
///
///   cargo build -p low
///   LOW_HOST_BIN=$PWD/target/debug/low scripts/swift.sh test --filter Integration
///
/// Skipped otherwise. It runs in a temporary `LOW_HOME`, so no real config, key or session
/// is read or written.
private enum Integration {
    static let binary: URL? = ProcessInfo.processInfo.environment["LOW_HOST_BIN"]
        .flatMap { $0.isEmpty ? nil : URL(fileURLWithPath: $0) }

    /// What the scripted model answers.
    static let answer = "Hello from the mock model."

    /// The `--mock` script: the model's replies in order (crates/low-bridge/src/mock.rs).
    /// `LOW_HOST_MOCK` names another script file to use instead.
    static let script = #"{"replies":[{"text":"Hello from the mock model."}]}"#
}

@Suite(
    "Integration with low host",
    .enabled(if: Integration.binary != nil, "set LOW_HOST_BIN to the low binary to run these"))
@MainActor
struct IntegrationTests {
    @Test("hello, a project, a session the mock model answers, and a clean exit")
    func chat() async throws {
        let binary = try #require(Integration.binary)
        let home = try temporaryDirectory("home")
        let folder = try temporaryDirectory("project")
        defer {
            try? FileManager.default.removeItem(at: home)
            try? FileManager.default.removeItem(at: folder)
        }
        let script: URL
        if let path = ProcessInfo.processInfo.environment["LOW_HOST_MOCK"], !path.isEmpty {
            script = URL(fileURLWithPath: path)
        } else {
            script = home.appendingPathComponent("mock.json")
            try Data(Integration.script.utf8).write(to: script)
        }
        let host = HostConnection(
            .init(
                executable: binary, arguments: ["host", "--stdio", "--mock", script.path],
                environment: ["LOW_HOME": home.path], supervisor: Supervisor(limit: 0)))
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)

        let hello = try await host.hello(client: ClientInfo(name: "LowClientTests", version: "1"))
        #expect(hello.protocol == protocolVersion)
        let project = try await host.addProject(path: folder.path)
        let opened = try await host.openSession(.new(project: project.id))
        let state = try await host.attach(opened.id, window: 200)
        #expect(state.id == opened.id)
        let sent = try await host.send(opened.id, text: "Say hello.")
        #expect(sent.action == .sent)

        var transcript = Transcript(state)
        try await recorder.wait("the mock model's answer", timeout: .seconds(30)) {
            transcript.apply(recorder.events)
            return transcript.text(of: .assistant).contains(Integration.answer) && !transcript.busy
        }

        try await host.detach(opened.id)
        try await host.closeSession(opened.id)
        host.close()
        #expect(await host.waitForExit() == HostExit(status: 0))
        #expect(!recorder.events.contains { $0.isDisconnection })
    }

    @Test("config.reload, a local and a server model's settings, diagnostics, a moved project")
    func repairs() async throws {
        let binary = try #require(Integration.binary)
        let home = try temporaryDirectory("home")
        let folder = try temporaryDirectory("project")
        let moved = folder.deletingLastPathComponent()
            .appendingPathComponent(folder.lastPathComponent + "-moved")
        defer {
            for url in [home, folder, moved] { try? FileManager.default.removeItem(at: url) }
        }
        let script = home.appendingPathComponent("mock.json")
        try Data(Integration.script.utf8).write(to: script)
        let host = HostConnection(
            .init(
                executable: binary, arguments: ["host", "--stdio", "--mock", script.path],
                environment: ["LOW_HOME": home.path], supervisor: Supervisor(limit: 0)))
        defer { host.close() }
        host.start(into: Recorder())
        let hello = try await host.hello(client: ClientInfo(name: "LowClientTests", version: "1"))
        let config = URL(fileURLWithPath: hello.paths.config)
            .appendingPathComponent("config.toml")
        try FileManager.default.createDirectory(
            at: config.deletingLastPathComponent(), withIntermediateDirectories: true)

        try Data("[ui]\ntheme = low-dark\n".utf8).write(to: config)
        let problem = try await host.reloadConfig()
        #expect(problem?.line == 2)
        let entry = "# mine\n[[local.models]]\nid = \"tiny\"\npath = \"/m/tiny.gguf\"\n"
        try Data(entry.utf8).write(to: config)
        #expect(try await host.reloadConfig() == nil)
        try await host.setLocalModel("tiny", .ctx, .number(32768))
        try await host.setLocalModel("tiny", .kv, .string("q8_0"))
        var text = try String(contentsOf: config, encoding: .utf8)
        #expect(text.hasPrefix("# mine\n"))
        #expect(text.contains("ctx = 32768\nkv = \"q8_0\"\n"))
        try await host.setLocalModel("tiny", .ctx, nil)
        text = try String(contentsOf: config, encoding: .utf8)
        #expect(!text.contains("ctx ="))

        let lab =
            "[providers.lab]\ntype = \"openai-compatible\"\nbase_url = \"http://127.0.0.1:9/v1\"\n"
        try Data((entry + lab).utf8).write(to: config)
        #expect(try await host.reloadConfig() == nil)
        try await host.setModelWindow(provider: "lab", model: "qwen", tokens: 32768)
        text = try String(contentsOf: config, encoding: .utf8)
        #expect(text.contains("models = [{ context_window = 32768, id = \"qwen\" }]"))
        // The mock host looks for no llama-server; without `[providers]` no server is asked.
        try Data(entry.utf8).write(to: config)
        #expect(try await host.reloadConfig() == nil)
        let report = try await host.diagnostics()
        #expect(report.hasPrefix("low "))
        #expect(report.contains("llama-server  not found"))

        let project = try await host.addProject(path: folder.path)
        try FileManager.default.moveItem(at: folder, to: moved)
        let located = try await host.relocateProject(project.id, to: moved.path)
        #expect(located.id == project.id)
        #expect(located.path.hasSuffix("/" + moved.lastPathComponent))
        #expect(!located.missing)
        host.close()
        #expect(await host.waitForExit() == HostExit(status: 0))
    }
}

/// Just enough of a session view to find the answer in the updates.
private struct Transcript {
    let id: SessionID
    var cells: [Int: Cell] = [:]
    var busy: Bool
    /// Events already applied.
    var seen = 0

    init(_ state: SessionState) {
        id = state.id
        busy = state.status.busy
        for cell in state.cells { cells[cell.index] = cell }
    }

    mutating func apply(_ events: [HostEvent]) {
        for event in events.dropFirst(seen) {
            guard case .session(let update) = event, update.id == id else { continue }
            if let cut = update.truncate { cells = cells.filter { $0.key < cut } }
            for patch in update.cells {
                apply(patch)
            }
            if let status = update.status { busy = status.busy }
        }
        seen = events.count
    }

    private mutating func apply(_ patch: CellPatch) {
        switch patch {
        case .put(let cell):
            cells[cell.index] = cell
        case .append(let index, _, let text):
            cells[index]?.text += text
        case .blocks(let index, _, let from, let blocks, _, let streaming):
            guard var cell = cells[index] else { return }
            cell.blocks = Array(cell.blocks.prefix(from)) + blocks
            cell.streaming = streaming
            cells[index] = cell
        case .meta(let index, _, let streaming, _, _, _):
            cells[index]?.streaming = streaming
        case .unknown:
            break
        }
    }

    func text(of kind: CellKind) -> String {
        cells.values.filter { $0.kind == kind }
            .map { $0.blocks.map(\.plainText).joined(separator: "\n") + $0.text }
            .joined(separator: "\n")
    }
}
