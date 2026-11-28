import LowModels
import LowProtocol
import SwiftUI

/// Settings › MCP servers (wave 5 plan 1.10). The seam shows the intro and the empty state;
/// the server cards, Refresh, the Enabled toggle and keys come with the MCP lane.
struct McpPage: View {
    let model: SettingsModel

    static let intro =
        "Tools from Model Context Protocol servers. LOW starts a server only when one of its "
        + "tools is needed."
    static let empty =
        "No MCP servers yet. Add or change servers in config.toml, as `[mcp.servers.<name>]`."

    var body: some View {
        SettingsNote(Self.intro)
        Card(padded: true) {
            SettingsNote(Self.empty)
        }
    }
}
