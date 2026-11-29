import Foundation
import LowProtocol

/// The words and numbers the transcript prints (ui-spec 7.9), as `low-view`'s `format.rs`
/// prints them for the egui app, so the two apps say the same things.
public enum TranscriptFormat {
    /// Tokens: as they are below 1,000; from 1,000 one decimal and K, without a decimal of
    /// 0 (`18.2K`, `64K`); from 100,000 no decimal (`128K`).
    public static func tokens(_ n: Int) -> String {
        let n = max(0, n)
        if n < 1000 { return String(n) }
        let tenths = (n + 50) / 100
        if tenths < 1000 { return tenthsOf(tenths, keepZero: false) + "K" }
        return "\((n + 500) / 1000)K"
    }

    /// A count with its thousands marked: `1,240`.
    public static func count(_ n: Int) -> String {
        let digits = String(max(0, n))
        var out = ""
        for (i, d) in digits.enumerated() {
            if i > 0 && (digits.count - i) % 3 == 0 { out.append(",") }
            out.append(d)
        }
        return out
    }

    /// A speed in tokens a second: `118 tok/s`; one decimal below 20, `12.4 tok/s`.
    public static func speed(_ tokPerS: Double) -> String {
        let tenths = round(tokPerS * 10)
        if tenths < 200 { return "\(tenthsOf(tenths, keepZero: true)) tok/s" }
        return "\(round(tokPerS)) tok/s"
    }

    /// Elapsed time on a clock, from whole seconds: `0:42`, `12:05`, `1:02:05`.
    public static func elapsed(_ secs: Double) -> String {
        let s = Int(max(0, secs).rounded(.down))
        if s < 3600 { return "\(s / 60):\(two(s % 60))" }
        return "\(s / 3600):\(two(s / 60 % 60)):\(two(s % 60))"
    }

    /// How long something took, from milliseconds: `3.2 s` below a minute, then `1:05`.
    public static func took(_ ms: Int) -> String {
        let ms = max(0, ms)
        let tenths = (ms + 50) / 100
        if tenths < 600 { return "\(tenthsOf(tenths, keepZero: true)) s" }
        return elapsed(Double((ms + 500) / 1000))
    }

    /// An estimate of time, rounded so it claims no false precision: `31 s`, `2.5 min`,
    /// `14 min`, `1 h 10 min`. Callers put "about" or "~" before it.
    public static func estimate(_ secs: Double) -> String {
        let s = max(0, secs)
        let whole = round(s)
        if whole < 60 { return "\(max(1, whole)) s" }
        if whole < 600 { return "\(tenthsOf(round(s / 6), keepZero: false)) min" }
        let minutes = round(s / 60)
        if minutes < 60 { return "\(minutes) min" }
        let fives = round(s / 300) * 5
        let (h, m) = (fives / 60, fives % 60)
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }

    /// Money: `$0.042` below one dollar, `$1.37` from one.
    public static func money(_ usd: Double) -> String {
        let mills = round(usd * 1000)
        if mills < 1000 { return "$0.\(three(mills))" }
        let cents = round(usd * 100)
        return "$\(cents / 100).\(two(cents % 100))"
    }

    /// `96 words`, `1 word`.
    public static func words(_ n: Int) -> String {
        n == 1 ? "1 word" : "\(n) words"
    }

    /// The totals of a turn: `0:42 · read 8.1K tok, 7.9K from cache · wrote 412 tok`.
    public static func turnSummary(_ stats: TurnStats) -> String {
        let u = stats.usage
        let read = u.input + u.cacheRead + u.cacheWrite
        var s = "\(elapsed(Double(stats.wallMs) / 1000)) · read \(tokens(read)) tok"
        if u.cacheRead > 0 { s += ", \(tokens(u.cacheRead)) from cache" }
        return s + " · wrote \(tokens(u.output)) tok"
    }

    /// The details of a finished tool call, joined by " · ": its detail, its tokens when
    /// above 0 (`1.4K tok`), its time from 1 s (`3.2 s`), `capped` when its output was cut
    /// (5.20), and "allowed by mode" when Allow everything let it through (3.1.3).
    public static func toolDetails(_ summary: ToolSummary) -> String {
        var parts: [String] = []
        if let detail = summary.detail, !detail.isEmpty { parts.append(detail) }
        if summary.tokens > 0 { parts.append("\(tokens(summary.tokens)) tok") }
        if summary.elapsedMs >= 1000 { parts.append(took(summary.elapsedMs)) }
        if summary.spilled != nil { parts.append("capped") }
        if summary.allowedByMode { parts.append(allowedByMode) }
        return parts.joined(separator: " · ")
    }

    /// What a tool row says last, in its quiet details, when Allow everything let the call
    /// through where the default mode would have asked (`ToolSummary.allowedByMode`).
    public static let allowedByMode = "allowed by mode"

    /// Tenths as a number with one decimal, `12.5`; a decimal of 0 is dropped (`12`)
    /// unless `keepZero`.
    static func tenthsOf(_ tenths: Int, keepZero: Bool) -> String {
        tenths % 10 == 0 && !keepZero ? String(tenths / 10) : "\(tenths / 10).\(tenths % 10)"
    }

    /// Half up, to whole units.
    private static func round(_ v: Double) -> Int {
        Int((max(0, v) + 0.5).rounded(.down))
    }

    private static func two(_ n: Int) -> String {
        n < 10 ? "0\(n)" : String(n)
    }

    private static func three(_ n: Int) -> String {
        n < 10 ? "00\(n)" : n < 100 ? "0\(n)" : String(n)
    }
}
