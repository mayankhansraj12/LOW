import Foundation
import LowClient
import LowProtocol

/// Settings › Permissions › Sandbox (wave 5 plan 4.7): the OS sandbox's status as the host
/// last checked it, "Check again", and the probes for "Details". The words match the egui
/// app's (`crates/low-app/src/ui/pages/settings/permissions.rs`).
@MainActor @Observable public final class SandboxModel {
    /// The status as last read or checked; `hello`'s until then.
    public private(set) var status: SandboxStatus?
    /// "Check again" runs.
    public private(set) var checking = false
    /// Why the last read or check failed.
    public private(set) var error: String?

    @ObservationIgnored let client: any LowClient

    public init(client: any LowClient, status: SandboxStatus? = nil) {
        self.client = client
        self.status = status
    }

    /// On the client Settings uses, starting from `hello`'s status.
    public convenience init(settings: SettingsModel) {
        self.init(client: settings.client, status: settings.env.info.hello?.sandbox)
        settings.sandbox = self
    }

    /// Read the status (`sandbox.status`); it runs nothing.
    public func load() async {
        do {
            status = try await client.sandboxStatus()
            error = nil
        } catch {
            self.error = "\(error)"
        }
    }

    /// Run the probes again (`sandbox.check`, up to a minute).
    public func check() async {
        guard !checking else { return }
        checking = true
        defer { checking = false }
        do {
            status = try await client.checkSandbox()
            error = nil
        } catch {
            self.error = "\(error)"
        }
    }

    /// A status another window's check announced (`app.event` `sandbox`).
    public func apply(_ status: SandboxStatus) {
        self.status = status
        checking = false
    }

    /// The button's title.
    public var buttonTitle: String { checking ? "Checking…" : "Check again" }

    /// The status in a line: its state, what it is and when it was checked, and why when it
    /// is not verified.
    public static func line(_ status: SandboxStatus?) -> String {
        guard let s = status else { return "Not checked yet" }
        let state =
            switch s.state {
            case .off: "Off"
            case .checking: "Checking"
            case .verified: "Verified"
            case .failed: "The check failed"
            // With the switch on and no sandbox here, that commands run unsandboxed, so
            // the switch's "on" is not read as "sandboxed".
            case .unavailable where s.enabled:
                "On, but there is no sandbox on this computer: commands run unsandboxed"
            case .unavailable: "Not available on this computer"
            case .unknown: "Unknown"
            }
        var parts = [state]
        if s.state == .verified, let d = s.detail { parts.append(d) }
        if s.state == .verified || s.state == .failed, let c = s.checked {
            parts.append("checked \(c)")
        }
        var line = parts.joined(separator: " · ")
        if s.state != .off {
            for extra in [s.reason, s.remedy].compactMap({ $0 }) {
                line += ". " + extra.trimmingSuffix(".")
            }
        }
        return line
    }

    /// The probes, one line each: `Passed · write_outside_refused`.
    public static func probeLines(_ status: SandboxStatus?) -> [String] {
        (status?.probes ?? []).map { p in
            var l = "\(p.ok ? "Passed" : "Failed") · \(p.name)"
            if let d = p.detail { l += " (\(d))" }
            return l
        }
    }
}

extension String {
    fileprivate func trimmingSuffix(_ suffix: String) -> String {
        var s = self
        while s.hasSuffix(suffix) { s.removeLast(suffix.count) }
        return s
    }
}
