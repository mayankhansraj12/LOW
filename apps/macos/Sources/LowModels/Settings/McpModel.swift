import Foundation
import LowClient
import LowProtocol

/// Settings › MCP servers (wave 5 plan 1.10): the servers the host lists.
///
/// The seam: it lists them (`mcp.list`). Refresh, the Enabled toggle and keys come with the
/// MCP lane.
@MainActor @Observable public final class McpModel {
    /// The servers as last listed, config.toml's first.
    public private(set) var servers: [McpServer] = []
    /// A list has come.
    public private(set) var loaded = false
    /// Why the last list failed.
    public private(set) var error: String?

    @ObservationIgnored let client: any LowClient

    public init(client: any LowClient) {
        self.client = client
    }

    /// List the servers, with `project`'s.
    public func load(project: ProjectID? = nil) async {
        do {
            servers = try await client.mcpServers(project: project)
            loaded = true
            error = nil
        } catch {
            self.error = "\(error)"
        }
    }
}
