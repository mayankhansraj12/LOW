import Foundation

/// When the launch animation plays at a cold launch (ui-spec 6.14; decision D5): `[app]
/// intro` is `always` (the default), `once` (once per LOW minor version) or `never`; never
/// in low-memory mode, and in `--self-test` only in its `launch` case.
///
/// The decision is made before the host answers, so the app keeps the last setting it read
/// (and, for `once`, the minor version it last played) itself, in its defaults; the
/// terminal and the egui app keep theirs in `ui.toml`'s `intro_seen`.
public enum LaunchIntro {
    /// A LOW version's minor version: "0.9.3" and "1.0.0-beta.1" are "0.9" and "1.0".
    public static func minorVersion(_ version: String) -> String {
        let parts = version.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count >= 2 else {
            return String(version.split(whereSeparator: { $0 == "-" || $0 == "+" }).first ?? "")
        }
        return "\(parts[0]).\(parts[1])"
    }

    /// Whether it plays now: `setting` as `[app] intro` writes it (`nil`: the default),
    /// `seen` the minor version it last played.
    public static func isDue(
        setting: String?, seen: String?, version: String, lowMemory: Bool, selfTest: Bool
    ) -> Bool {
        if lowMemory || selfTest { return false }
        switch setting ?? "always" {
        case "never": return false
        case "once": return seen != minorVersion(version)
        default: return true
        }
    }
}
