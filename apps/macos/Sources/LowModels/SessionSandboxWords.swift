import Foundation
import LowProtocol

/// What a session says of its own OS sandbox (`Status.sandbox`), as `low_view::sandbox`
/// says it: the chip beside the mode picker, in every mode, and its tooltip; the Allow
/// everything dialog's line; and the mark on a command that ran outside it. Never the
/// sandbox as Settings now has it: a session keeps the one it was opened with. The words
/// are low_view's (`words.json`).
public enum SessionSandboxWords {
    public static let chipOn = "sandbox on"
    public static let chipOnNetwork = "sandbox on · network"
    public static let chipOnAllowlist = "sandbox on · allowlist"
    public static let chipChecking = "sandbox checking"
    public static let chipOff = "sandbox off"
    public static let chipUnavailable = "sandbox unavailable"
    public static let chipFailed = "sandbox check failed"

    public static let tipOn =
        "Commands start inside the OS sandbox: they write only in the project and the "
        + "temporary folders, and {network}."
    public static let tipNetOff = "cannot use the network"
    public static let tipNetOn = "may use the network"
    public static let tipNetAllowlist = "reach only the allowed domains, through LOW's proxy"
    public static let tipChecking =
        "The OS sandbox is being checked: the first command waits for it, then starts inside "
        + "it."
    public static let tipOff =
        "Commands run outside the OS sandbox: it was off when this session opened."
    public static let tipUnavailable =
        "Commands run outside the OS sandbox: there is none here ({why})."
    public static let tipFailed =
        "Commands are refused: the sandbox check failed. Turn the sandbox off in Settings › "
        + "Permissions, or see low doctor."
    public static let tipLeave =
        "A command the sandbox stops may run again outside it without asking, unless it reads "
        + "credentials, runs as administrator or runs what LOW cannot read."
    public static let tipLeaveAsks = "A command that leaves the sandbox asks first."
    public static let tipNewSessions =
        "Settings have changed since this session opened; the change applies to new sessions."

    public static let allowAllOn =
        "Sandbox on: commands start inside it and can write only inside this project"
        + "{network}. {leave}"
    public static let allowAllNetOff = " and cannot use the network"
    public static let allowAllNetAllowlist = " and reach only the allowed domains"
    public static let allowAllLeave =
        "One the sandbox stops may run again outside it without asking, unless it reads "
        + "credentials, runs as administrator or runs what LOW cannot read."
    public static let allowAllLeaveAsks = "Leaving the sandbox still asks."
    public static let allowAllChecking =
        "Sandbox being checked: commands wait for the check, then start inside it."
    public static let allowAllOff = "Sandbox off: commands can change anything you can"
    public static let allowAllUnavailable =
        "No sandbox on this computer: commands can change anything you can"
    public static let allowAllFailed =
        "Sandbox check failed: commands are refused until it passes"

    /// The mark on a command row that ran outside the sandbox.
    public static let outside = "outside the sandbox"

    /// The chip: its words, and whether they take the warning colour (only when commands
    /// are refused or there is no sandbox here; on and off are muted).
    public struct Chip: Equatable, Sendable {
        public var text: String
        public var warn: Bool
    }

    /// "sandbox on", "sandbox on · network", "sandbox off", "sandbox unavailable", …;
    /// `nil` for a state this app does not know.
    public static func chip(_ s: SessionSandbox) -> Chip? {
        switch s.state {
        case .verified:
            switch s.net {
            case .on: Chip(text: chipOnNetwork, warn: false)
            case .allowlist: Chip(text: chipOnAllowlist, warn: false)
            case .off, .unknown: Chip(text: chipOn, warn: false)
            }
        case .checking: Chip(text: chipChecking, warn: false)
        case .off: Chip(text: chipOff, warn: false)
        case .unavailable: Chip(text: chipUnavailable, warn: true)
        case .failed: Chip(text: chipFailed, warn: true)
        case .unknown: nil
        }
    }

    /// The chip's tooltip: what the session's state means for its commands; in Allow
    /// everything with the sandbox on, what happens to a command it stops; and, when `now`
    /// (the sandbox as Settings has it) differs from what the session was opened with, that
    /// the change applies to new sessions.
    public static func tip(
        _ s: SessionSandbox, mode: PermissionMode, now: SandboxStatus?
    ) -> String {
        var out =
            switch s.state {
            case .verified: tipOn.replacingOccurrences(of: "{network}", with: netWords(s.net))
            case .checking: tipChecking
            case .off: tipOff
            case .unavailable:
                tipUnavailable.replacingOccurrences(of: "{why}", with: s.reason ?? "no mechanism")
            case .failed: tipFailed
            case .unknown: ""
            }
        if s.on && mode == .allowAll {
            out += " " + (s.alwaysAskToLeave ? tipLeaveAsks : tipLeave)
        }
        if let now, changedSince(s, now: now) {
            out += " " + tipNewSessions
        }
        return out
    }

    private static func netWords(_ net: NetMode) -> String {
        switch net {
        case .on: tipNetOn
        case .allowlist: tipNetAllowlist
        case .off, .unknown: tipNetOff
        }
    }

    /// Settings' `[sandbox]` (`now`) is not what the session was opened with: turned on or
    /// off, or another network mode.
    public static func changedSince(_ s: SessionSandbox, now: SandboxStatus) -> Bool {
        let openedOn = s.state != .off
        return openedOn != now.enabled || (s.on && now.netMode != s.net)
    }

    /// The Allow everything dialog's sandbox line, for the session it is chosen in.
    public enum AllowAllLine: Equatable, Sendable {
        /// Commands start inside the sandbox (or will, once its check passes): the shield
        /// line.
        case shield(String)
        /// They do not: the warning strip, with "Turn on the sandbox".
        case warning(String)
    }

    public static func allowAllLine(_ s: SessionSandbox) -> AllowAllLine {
        switch s.state {
        case .verified:
            let network =
                switch s.net {
                case .on: ""
                case .allowlist: allowAllNetAllowlist
                case .off, .unknown: allowAllNetOff
                }
            return .shield(
                allowAllOn
                    .replacingOccurrences(of: "{network}", with: network)
                    .replacingOccurrences(
                        of: "{leave}", with: s.alwaysAskToLeave ? allowAllLeaveAsks : allowAllLeave)
            )
        case .checking: return .shield(allowAllChecking)
        case .off, .unknown: return .warning(allowAllOff)
        case .unavailable: return .warning(allowAllUnavailable)
        case .failed: return .warning(allowAllFailed)
        }
    }

    /// The dialog's line for a session: its own sandbox (`sandbox`, as the host says),
    /// never the one Settings has now; from a host that does not say, what `info` says of
    /// Settings.
    public static func allowAllLine(
        _ info: AllowAllInfo, sandbox: SessionSandbox?
    ) -> AllowAllLine {
        allowAllLine(
            sandbox
                ?? SessionSandbox(
                    state: info.sandbox ? .verified : .off, net: info.network ? .on : .off))
    }

    /// The mark on a command row: the session's commands start inside the sandbox, and
    /// this one ran outside it (`outside`: it asked to, and was not denied).
    public static func outsideMark(_ s: SessionSandbox?, outside: Bool) -> String? {
        outside && s?.on == true ? Self.outside : nil
    }

    /// A row's details with the mark after them: `exit 1 · 3.2 s · outside the sandbox`.
    public static func withMark(_ details: String, _ mark: String?) -> String {
        guard let mark else { return details }
        return details.isEmpty ? mark : details + " · " + mark
    }
}
