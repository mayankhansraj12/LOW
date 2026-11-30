import Foundation

/// Words and numbers as onboarding prints them (ui-spec 7.9). Each mirrors the function of
/// `low_view::format` or `low_core` named beside it, so the two apps say the same things.
public enum OnboardingFormat {
    /// The one row the models too big for this computer fold into (D2-12): "5 larger
    /// models need more memory than this computer has".
    public static func tooBigRow(_ n: Int) -> String {
        n == 1
            ? "1 larger model needs more memory than this computer has"
            : "\(n) larger models need more memory than this computer has"
    }

    /// The model picker's words while it has no model (bug 6): "Sign in to list models"
    /// until there is a list, then "Choose a model".
    public static func pickerPlaceholder(canChoose: Bool) -> String {
        canChoose ? "Choose a model" : "Sign in to list models"
    }

    /// A size in bytes, in units of 1,000: from 1 GB in GB with one decimal ("3.4 GB"),
    /// else whole MB ("412 MB"). (`format::bytes`)
    public static func bytes(_ n: Int) -> String {
        let n = max(0, n)
        let mb = (n + 500_000) / 1_000_000
        if mb < 1000 { return "\(mb) MB" }
        return "\(tenths((n + 50_000_000) / 100_000_000, keepZero: true)) GB"
    }

    /// Bytes done of a total, the unit said once when both share it: "2.1 of 3.4 GB",
    /// "412 MB of 3.4 GB". (`format::bytes_of`)
    public static func bytes(_ part: Int, of whole: Int) -> String {
        partOf(bytes(part), bytes(whole))
    }

    /// Memory from MiB, in units of 1,024: "10.6 GB", "410 MB". (`format::memory`)
    public static func memory(mib: Int) -> String {
        let mib = max(0, mib)
        if mib < 1024 { return "\(mib) MB" }
        return "\(tenths((mib * 10 + 512) / 1024, keepZero: true)) GB"
    }

    /// A computer's memory in whole GB, as onboarding and the machine card say it: "16 GB".
    public static func wholeMemory(mib: Int) -> String {
        "\((max(0, mib) + 512) / 1024) GB"
    }

    /// A download's rate: "14 MB/s". (`format::bytes_per_sec`)
    public static func rate(bytesPerSecond n: Int) -> String {
        "\(bytes(n))/s"
    }

    /// An estimate of time, rounded so it claims no false precision: "31 s", "2.5 min",
    /// "14 min", "1 h 10 min". Callers put "about" before it. (`format::estimate`)
    public static func estimate(seconds: Double) -> String {
        let s = max(0, seconds)
        let whole = halfUp(s)
        if whole < 60 { return "\(max(1, whole)) s" }
        if whole < 600 { return "\(tenths(halfUp(s / 6), keepZero: false)) min" }
        let minutes = halfUp(s / 60)
        if minutes < 60 { return "\(minutes) min" }
        let fives = halfUp(s / 300) * 5
        let (h, m) = (fives / 60, fives % 60)
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }

    /// A whole percentage of `whole`, rounded half up; 0 when the whole is 0.
    /// (`format::percent_value`)
    public static func percent(_ part: Int, of whole: Int) -> Int {
        guard whole > 0 else { return 0 }
        return halfUp(Double(part) * 100 / Double(whole))
    }

    /// A context size in tokens: "64K" for 65,536, as they are below 1,024.
    /// (`low_core::models::ctx_k`)
    public static func contextK(_ n: Int) -> String {
        n >= 1024 ? "\(n / 1024)K" : String(n)
    }

    /// A count with its noun: "1 model", "14 models".
    public static func count(_ n: Int, _ noun: String) -> String {
        n == 1 ? "1 \(noun)" : "\(n) \(noun)s"
    }

    /// A path with the home folder written as `~`: "~/code/api-server".
    public static func prettyPath(_ path: String, home: String = NSHomeDirectory()) -> String {
        let home = home.hasSuffix("/") ? String(home.dropLast()) : home
        guard !home.isEmpty else { return path }
        if path == home { return "~" }
        if path.hasPrefix(home + "/") { return "~" + path.dropFirst(home.count) }
        return path
    }

    /// How long ago something happened, in words, as the projects found from the terminal
    /// say it (6.3): "2 days ago", "3 weeks ago".
    public static func ago(_ then: Date, now: Date) -> String {
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = Locale(identifier: "en_US")
        formatter.unitsStyle = .full
        formatter.dateTimeStyle = .numeric
        return formatter.localizedString(for: min(then, now), relativeTo: now)
    }

    /// Tenths as a number with one decimal ("12.5"); a decimal of 0 is dropped unless
    /// `keepZero`.
    private static func tenths(_ t: Int, keepZero: Bool) -> String {
        t % 10 == 0 && !keepZero ? String(t / 10) : "\(t / 10).\(t % 10)"
    }

    /// Half up, to whole units, as `format::round` does.
    private static func halfUp(_ v: Double) -> Int {
        Int((max(0, v) + 0.5).rounded(.down))
    }

    /// `a of b`, with the unit said once when both share it.
    private static func partOf(_ part: String, _ whole: String) -> String {
        let p = part.split(separator: " ")
        let w = whole.split(separator: " ")
        if p.count == 2, w.count == 2, p[1] == w[1] { return "\(p[0]) of \(whole)" }
        return "\(part) of \(whole)"
    }
}
