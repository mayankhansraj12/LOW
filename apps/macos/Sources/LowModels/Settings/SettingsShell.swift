import Foundation
import LowProtocol

// The settings of LOW's shell and sandbox work (plan-windows-shell): the network's three
// states and the allowlist's sets, the lines under the sandbox's status, the rows only
// Windows shows, and rewind's bounds. The words are `low_view`'s (`app::settings`).

/// One of LOW's named sets of domains for the allowlist (`[sandbox] allow_sets`), as the
/// page offers it: a switch with its domains. The same as `low_view`'s `ALLOW_SETS`.
public struct AllowSet: Hashable, Sendable, Identifiable {
    /// As config.toml writes it: `rust`.
    public var name: String
    public var label: String
    /// Each covers its subdomains.
    public var domains: [String]
    /// A line beside the switch, when the set needs one.
    public var note: String?

    public var id: String { name }

    /// What its switch says under the label: the domains, then its note.
    public var line: String {
        let list = domains.joined(separator: ", ")
        return note.map { "\(list). \($0)." } ?? list
    }
}

extension SettingRow {
    /// Shown on Windows only: the shell commands run in, and where it is. The Mac lists
    /// them (the shared table has them) and never draws or searches them.
    public var windowsOnly: Bool {
        ["shell.windows", "shell.path"].contains(id)
    }
}

extension SettingsCatalog {
    /// The allowlist's sets, in the page's order; all off until chosen.
    public static let allowSets: [AllowSet] = [
        AllowSet(
            name: "rust", label: "Rust",
            domains: ["crates.io", "static.crates.io", "index.crates.io", "static.rust-lang.org"]
        ),
        AllowSet(name: "npm", label: "npm", domains: ["registry.npmjs.org"]),
        AllowSet(name: "python", label: "Python", domains: ["pypi.org", "files.pythonhosted.org"]),
        AllowSet(name: "go", label: "Go", domains: ["proxy.golang.org", "sum.golang.org"]),
        AllowSet(
            name: "maven", label: "Maven", domains: ["repo.maven.apache.org", "repo1.maven.org"]),
        AllowSet(name: "rubygems", label: "RubyGems", domains: ["rubygems.org"]),
        AllowSet(name: "nuget", label: "NuGet", domains: ["api.nuget.org", "globalcdn.nuget.org"]),
        AllowSet(
            name: "github", label: "GitHub", domains: ["github.com", "githubusercontent.com"],
            note: "GitHub can also receive data"),
    ]

    /// Why the network's Allowlist cannot be chosen: the sandbox cannot hold commands to
    /// LOW's proxy. Seatbelt can, so on the Mac it always can be.
    public static let allowlistNeedsBwrap = "The allowlist needs bubblewrap."
    public static let allowlistNotOnWindows =
        "The allowlist is not available on Windows yet: this sandbox cannot hold commands to "
        + "the proxy."

    /// The status's line for the allowlist: `network allowlist (2 sets, 3 domains)`.
    public static func networkAllowlist(sets: Int, domains: Int) -> String {
        "network allowlist (\(sets) sets, \(domains) domains)"
    }

    /// The name of the readers' line.
    public static let readers = "Attached-file readers"

    /// `[rewind]`'s bounds, filled by `SettingsModel.rewindBounds`.
    static func rewindBounds(files: String, secs: String, mb: Int) -> String {
        "Not tracked in a project with more than \(files) files that are not ignored, or for a "
            + "command whose scan takes over \(secs) s. A file over \(mb) MB is noted as changed "
            + "but not kept. Set in config.toml's [rewind]."
    }

    /// `allow_sets` with `name` turned on or off, in the sets' order; a name LOW does not
    /// know is kept at the end.
    public static func sets(_ list: [String], with name: String, on: Bool) -> [String] {
        func has(_ n: String) -> Bool { list.contains { $0.lowercased() == n } }
        let known = allowSets.filter { $0.name == name ? on : has($0.name) }.map(\.name)
        let unknown = list.filter { l in !allowSets.contains { $0.name == l.lowercased() } }
        return known + unknown
    }
}

extension SettingsModel {
    /// Whether the allowlist's set `name` is on.
    public func setIsOn(_ name: String) -> Bool {
        list("sandbox.allow_sets").contains { $0.lowercased() == name }
    }

    /// Turn a set on or off: the whole list is written, in the sets' order.
    public func setAllowSet(_ name: String, on: Bool) async {
        let sets = SettingsCatalog.sets(list("sandbox.allow_sets"), with: name, on: on)
        await set("sandbox.allow_sets", .array(sets.map(JSONValue.string)))
    }

    /// Why the Allowlist cannot be chosen with the sandbox as last checked.
    public static func allowlistReason(_ status: SandboxStatus?) -> String? {
        switch status?.kind {
        case .landlock?: SettingsCatalog.allowlistNeedsBwrap
        case .restricted?: SettingsCatalog.allowlistNotOnWindows
        default: nil
        }
    }

    /// The lines under the sandbox's status: the allowlist as the sandbox holds it, with
    /// the sets and domains chosen, and how the attached-file readers are held.
    public func sandboxLines(_ status: SandboxStatus?) -> [String] {
        guard let s = status else { return [] }
        var out: [String] = []
        if s.net == .allowlist {
            out.append(
                SettingsCatalog.networkAllowlist(
                    sets: list("sandbox.allow_sets").count,
                    domains: list("sandbox.allow_domains").count))
        }
        if let r = s.readers { out.append("\(SettingsCatalog.readers): \(r)") }
        return out
    }

    /// `[rewind]`'s bounds in words, from config.toml or LOW's defaults.
    public var rewindBounds: String {
        let files = max(int("rewind.max_files") ?? 20_000, 0)
        let ms = max(int("rewind.max_scan_ms") ?? 1500, 0)
        let mb = max(int("rewind.max_file_mb") ?? 2, 0)
        let secs =
            ms % 1000 == 0 ? "\(ms / 1000)" : String(format: "%.1f", Double(ms) / 1000)
        let formatter = NumberFormatter()
        formatter.numberStyle = .decimal
        formatter.groupingSeparator = ","
        formatter.groupingSize = 3
        formatter.usesGroupingSeparator = true
        let count = formatter.string(from: NSNumber(value: files)) ?? "\(files)"
        return SettingsCatalog.rewindBounds(files: count, secs: secs, mb: mb)
    }
}
