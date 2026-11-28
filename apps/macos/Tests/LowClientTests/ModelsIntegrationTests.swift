import Foundation
import LowClient
import LowProtocol
import Testing

/// The models to choose and Stop against the real host, `low host --stdio --mock SCRIPT`,
/// when `LOW_HOST_BIN` names it (see IntegrationTests.swift). It runs in a temporary
/// `LOW_HOME`, so no real config, key or server is touched; nothing starts a llama-server.
@Suite(
    "Integration with low host: models",
    .enabled(
        if: !(ProcessInfo.processInfo.environment["LOW_HOST_BIN"] ?? "").isEmpty,
        "set LOW_HOST_BIN to the low binary to run these"))
@MainActor
struct ModelsIntegrationTests {
    @Test("models.list decodes, and Stop says the model stopped")
    func listAndStop() async throws {
        let binary = URL(
            fileURLWithPath: try #require(ProcessInfo.processInfo.environment["LOW_HOST_BIN"]))
        let home = try temporaryDirectory("models-home")
        defer { try? FileManager.default.removeItem(at: home) }
        let script = home.appendingPathComponent("mock.json")
        try Data(#"{"replies":[{"text":"Hello."}]}"#.utf8).write(to: script)
        let host = HostConnection(
            .init(
                executable: binary, arguments: ["host", "--stdio", "--mock", script.path],
                environment: ["LOW_HOME": home.path, "LOW_KEYCHAIN": "off"],
                supervisor: Supervisor(limit: 0)))
        defer { host.close() }
        let recorder = Recorder()
        host.start(into: recorder)
        _ = try await host.hello(client: ClientInfo(name: "LowClientTests", version: "1"))

        // Every row the host lists decodes, under a heading, from a known source.
        let rows = try await host.modelsList()
        for row in rows {
            #expect(!row.group.isEmpty, "\(row.id)")
            #expect(row.source != .unknown, "\(row.id)")
        }

        // Stopping a model that is not running is not an error; the host says it stopped.
        do {
            try await host.stopModel("granite-4.2-3b")
            try await recorder.wait("the server event", timeout: .seconds(10)) {
                recorder.events.contains {
                    if case .app(.server("granite-4.2-3b", .stopped)) = $0 { return true }
                    return false
                }
            }
        } catch let error as LowError where error.kind == .badParams {
            // A host that checks the id against config.toml, which has no local model here.
        }
        host.close()
        #expect(await host.waitForExit() == HostExit(status: 0))
    }
}
