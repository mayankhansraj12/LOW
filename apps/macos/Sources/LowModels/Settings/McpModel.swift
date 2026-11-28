import Foundation
import LowClient
import LowProtocol

/// Settings › MCP servers (wave 5 plan 1.10): the servers the host lists, and what the page
/// does with them: Refresh tools, the Enabled toggle, Set key… and Remove key, and the Tools
/// and log disclosures. The words of a card are the egui page's
/// (`low_view::app::mcp`): `stateWords`, `detailLine`, `chips`, `toolStatus`.
///
/// It lists with `project` (the project whose servers the page shows, `nil` for config.toml's
/// only), and again after each of its own calls; `apply(.mcpChanged)` lists again too.
@MainActor @Observable public final class McpModel {
    /// The servers as last listed, config.toml's first.
    public private(set) var servers: [McpServer] = []
    /// A list has come.
    public private(set) var loaded = false
    /// Why the last list failed.
    public private(set) var error: String?
    /// The project whose servers are listed too.
    public var project: ProjectID?
    /// Servers whose Refresh is under way.
    public private(set) var refreshing: Set<String> = []
    public var openTools: Set<String> = []
    public var openLog: Set<String> = []
    /// The server whose key is being typed, and the key.
    public private(set) var keyEdit: String?
    public var keyDraft = ""
    /// The last thing the page did for a server went wrong.
    public private(set) var failed: Failure?

    public struct Failure: Equatable, Sendable {
        public let server: String
        public let message: String

        public init(server: String, message: String) {
            self.server = server
            self.message = message
        }
    }

    @ObservationIgnored let client: any LowClient

    public init(client: any LowClient) {
        self.client = client
    }

    public static let intro =
        "Tools from Model Context Protocol servers. LOW starts a server only when one of its "
        + "tools is needed."
    public static let foot = "Add or change servers in config.toml."
    public static let empty = "No MCP servers yet. Add one to config.toml, for example:"
    public static let example =
        "[mcp.servers.files]\ncommand = \"npx\"\nargs = [\"-y\", "
        + "\"@modelcontextprotocol/server-filesystem\", \".\"]"
    public static let keyHelp =
        "Kept in the keychain (or credentials.toml), and sent only to this server's address."

    public func server(_ name: String) -> McpServer? {
        servers.first { $0.name == name }
    }

    /// List the servers, with `project`'s.
    public func load() async {
        do {
            servers = try await client.mcpServers(project: project)
            loaded = true
            error = nil
        } catch {
            self.error = "\(error)"
        }
    }

    /// `AppEvent.mcpChanged`: list again, when the page has listed before.
    public func apply(_ event: HostEvent) async {
        if case .app(.mcpChanged) = event, loaded {
            await load()
        }
    }

    public func refresh(_ name: String) async {
        guard refreshing.insert(name).inserted else { return }
        failed = nil
        defer { refreshing.remove(name) }
        do {
            let info = try await client.refreshMcp(name, project: project)
            if let i = servers.firstIndex(where: { $0.name == info.name }) {
                servers[i] = info
            } else {
                servers.append(info)
            }
        } catch {
            failed = Failure(server: name, message: Self.words(error))
        }
    }

    /// The Enabled toggle: shown at once, and listed again from the host after.
    public func setEnabled(_ name: String, _ on: Bool) async {
        if let i = servers.firstIndex(where: { $0.name == name }) {
            servers[i].enabled = on
        }
        failed = nil
        do {
            try await client.setMcpEnabled(name, project: project, on: on)
        } catch {
            failed = Failure(server: name, message: Self.words(error))
        }
        await load()
    }

    public func editKey(_ name: String) {
        keyEdit = name
        keyDraft = ""
    }

    public func cancelKey() {
        keyEdit = nil
        keyDraft = ""
    }

    /// Save the key typed; a blank one is not sent.
    public func saveKey() async {
        let key = keyDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let name = keyEdit, !key.isEmpty else { return }
        cancelKey()
        do {
            try await client.setMcpKey(name, project: project, key: key)
        } catch {
            failed = Failure(server: name, message: Self.words(error))
        }
        await load()
    }

    public func removeKey(_ name: String) async {
        do {
            try await client.removeMcpKey(name, project: project)
        } catch {
            failed = Failure(server: name, message: Self.words(error))
        }
        await load()
    }

    public func toggleTools(_ name: String) {
        if openTools.remove(name) == nil { openTools.insert(name) }
    }

    public func toggleLog(_ name: String) {
        if openLog.remove(name) == nil { openLog.insert(name) }
    }

    static func words(_ error: Error) -> String {
        if let e = error as? RPCError { return e.message }
        return "\(error)"
    }

    // MARK: What a card says

    /// The state's words beside its dot.
    public static func stateWords(_ state: McpState) -> String {
        switch state {
        case .neverListed: "Not listed yet"
        case .listed: "Ready"
        case .starting: "Starting"
        case .running: "Running"
        case .failed: "Failed"
        case .needsKey: "Needs a key"
        case .needsOauth: "Needs sign-in"
        case .disabled: "Off"
        case .shadowed: "Hidden"
        case .needsTrust: "Needs trust"
        case .unknown: "Unknown"
        }
    }

    public enum Dot: Sendable {
        case ok, busy, warn, error, off
    }

    public static func dot(_ state: McpState) -> Dot {
        switch state {
        case .listed, .running: .ok
        case .starting: .busy
        case .needsKey, .needsOauth, .needsTrust: .warn
        case .failed: .error
        case .neverListed, .disabled, .shadowed, .unknown: .off
        }
    }

    /// Where it is configured, and how LOW reaches it.
    public static func chips(_ s: McpServer) -> [String] {
        [s.scope == .project ? "this project" : "yours", s.transport == .http ? "http" : "stdio"]
    }

    /// `960`, `4.2K`, `31K`.
    public static func tokens(_ n: Int) -> String {
        switch n {
        case ..<1000: "\(n)"
        case ..<10000: String(format: "%.1fK", Double(n) / 1000)
        default: "\((n + 500) / 1000)K"
        }
    }

    /// The card's third line, by state.
    public static func detailLine(_ s: McpServer) -> String {
        switch s.state {
        case .listed, .running:
            "\(s.toolsTotal) tool\(s.toolsTotal == 1 ? "" : "s") · \(s.offered.lean) offered to "
                + "local models · about \(tokens(s.specTokens.full)) tokens in every prompt"
        case .neverListed: "Not listed yet"
        case .starting: "Starting…"
        case .failed, .needsTrust, .unknown: s.error ?? ""
        case .needsKey: s.error.map { "Needs a key: \($0)" } ?? "Needs a key"
        case .needsOauth: "Asks for OAuth sign-in, which LOW does not do yet"
        case .disabled: "Turned off"
        case .shadowed: "Hidden by your server of the same name"
        }
    }

    /// A long command line or URL cut in the middle.
    public static func cutMiddle(_ text: String, _ max: Int) -> String {
        let chars = Array(text)
        guard chars.count > max, max >= 5 else { return text }
        let keep = max - 1
        return String(chars.prefix((keep + 1) / 2)) + "…" + String(chars.suffix(keep / 2))
    }

    /// Whether a tool is offered, and to which models.
    public static func toolStatus(_ t: McpTool) -> String {
        if let why = t.rejected { return "rejected: \(why)" }
        switch (t.offered.contains(.full), t.offered.contains(.lean)) {
        case (true, true): return "offered"
        case (true, false): return "offered to cloud models; not to local ones (cap)"
        case (false, true): return "offered to local models; not to cloud ones (cap)"
        case (false, false): return "not offered (cap)"
        }
    }

    /// What the server says of a tool, as muted chips.
    public static func hintWords(_ t: McpTool) -> [String] {
        t.hints.map { "says " + $0.replacingOccurrences(of: "_", with: "-") }
    }

    /// Remove key, rather than Set key….
    public static func hasSavedKey(_ s: McpServer) -> Bool {
        s.key == .keychain || s.key == .file
    }

    /// Refresh is offered.
    public static func canRefresh(_ s: McpServer) -> Bool {
        ![.shadowed, .needsTrust, .disabled].contains(s.state)
    }

    /// The toggle can be used.
    public static func canToggle(_ s: McpServer) -> Bool {
        ![.shadowed, .needsTrust].contains(s.state)
    }
}

extension SettingsModel {
    /// The MCP servers page's model, on this model's host, showing the servers of the
    /// session on screen's project. Host events reach the last one made.
    public func makeMcpModel() -> McpModel {
        let m = McpModel(client: client)
        m.project = activeProject()
        mcp = m
        return m
    }
}
