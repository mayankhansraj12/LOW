import Foundation

/// Words and numbers of the model manager and the sidebar foot (ui-spec 7.9), written as
/// `low_view::format` writes them, so the Mac app says what the other apps say.
public enum ModelsFormat {
    /// A size in bytes, as files and downloads are measured (units of 1,000): from 1 GB in
    /// GB with one decimal ("3.4 GB"), else in whole MB ("412 MB"). `format::bytes`.
    public static func bytes(_ n: Int) -> String {
        let n = max(0, n)
        let mb = (n + 500_000) / 1_000_000
        guard mb >= 1000 else { return "\(mb) MB" }
        return "\(tenths((n + 50_000_000) / 100_000_000)) GB"
    }

    /// Bytes done of a total, the unit said once when both share it: "2.1 of 3.4 GB",
    /// "412 MB of 3.4 GB". `format::bytes_of`.
    public static func bytes(_ part: Int, of whole: Int) -> String {
        partOf(bytes(part), bytes(whole))
    }

    /// An amount of memory from MiB, as memory is quoted (units of 1,024): from 1 GB in GB
    /// with one decimal ("10.6 GB"), else in whole MB. `format::memory`.
    public static func memory(_ mib: Int) -> String {
        let mib = max(0, mib)
        guard mib >= 1024 else { return "\(mib) MB" }
        return "\(tenths((mib * 10 + 512) / 1024)) GB"
    }

    /// Installed memory in whole GB: "16 GB" (6.5's machine line).
    public static func wholeGB(_ mib: Int) -> String {
        "\((max(0, mib) + 512) / 1024) GB"
    }

    /// Memory used of a budget, both in MiB: "7.9 of 10.6 GB". `format::memory_of`.
    public static func memory(_ part: Int, of whole: Int) -> String {
        partOf(memory(part), memory(whole))
    }

    /// A download's rate from bytes a second: "14 MB/s". `format::bytes_per_sec`.
    public static func bytesPerSecond(_ n: Int) -> String {
        "\(bytes(n))/s"
    }

    /// A whole percentage, rounded half up; 0 when `whole` is 0. `format::percent_value`.
    public static func percentValue(_ part: Double, of whole: Double) -> Int {
        whole > 0 ? round(part * 100 / whole) : 0
    }

    /// "28 %". `format::percent`.
    public static func percent(_ part: Double, of whole: Double) -> String {
        "\(percentValue(part, of: whole)) %"
    }

    /// An estimate of time that claims no false precision: "31 s", "2.5 min", "14 min",
    /// "1 h 10 min". Callers put "about" before it. `format::estimate`.
    public static func estimate(_ secs: Double) -> String {
        let s = max(0, secs)
        let whole = round(s)
        if whole < 60 { return "\(max(whole, 1)) s" }
        if whole < 600 { return "\(tenths(round(s / 6), keepZero: false)) min" }
        let minutes = round(s / 60)
        if minutes < 60 { return "\(minutes) min" }
        let fives = round(s / 300) * 5
        let (h, m) = (fives / 60, fives % 60)
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }

    /// A context size in tokens as the fit planner names it: "64K" for 65,536, "512" below
    /// 1,024. `low_core::models::ctx_k`.
    public static func context(_ tokens: Int) -> String {
        tokens >= 1024 ? "\(tokens / 1024)K" : String(tokens)
    }

    /// Text from the host in sentence case (7.9): its first letter capitalised.
    public static func sentence(_ text: String) -> String {
        guard let first = text.first, first.isLowercase else { return text }
        return first.uppercased() + text.dropFirst()
    }

    /// A sentence ended with a full stop, unless it ends in punctuation already.
    static func stop(_ text: String) -> String {
        guard let last = text.last, !".!?".contains(last) else { return text }
        return text + "."
    }

    /// Tenths as a number with one decimal ("12.5"); a decimal of 0 is dropped unless
    /// `keepZero`.
    private static func tenths(_ t: Int, keepZero: Bool = true) -> String {
        t % 10 == 0 && !keepZero ? String(t / 10) : "\(t / 10).\(t % 10)"
    }

    /// Half up, to whole units.
    private static func round(_ v: Double) -> Int {
        Int((max(0, v) + 0.5).rounded(.down))
    }

    private static func partOf(_ part: String, _ whole: String) -> String {
        let p = part.split(separator: " ")
        let w = whole.split(separator: " ")
        if p.count == 2, w.count == 2, p[1] == w[1] { return "\(p[0]) of \(whole)" }
        return "\(part) of \(whole)"
    }
}
