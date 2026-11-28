import Foundation

/// Words and numbers as the inspector writes them (ui-spec 7.9): the one table of the Mac
/// app (`StatusFormat`), the Swift twin of `low_view::format`, so the Mac app says what the
/// egui app and the bridge say; the tests hold the same tables.
public enum InspectorWords {
    // MARK: Numbers

    /// Tokens: as they are below 1,000; from 1,000 one decimal and K, without a decimal of
    /// 0 ("18.2K", "64K"); from 100,000 no decimal ("128K").
    public static func tokens(_ n: Int) -> String { StatusFormat.tokens(n) }

    /// A count with its thousands marked: "1,240".
    public static func count(_ n: Int) -> String { StatusFormat.count(n) }

    /// A speed in tokens a second: "118 tok/s"; one decimal below 20, "12.4 tok/s".
    public static func speed(_ tokPerSec: Double) -> String { StatusFormat.speed(tokPerSec) }

    /// Money: "$0.042" below one dollar, "$1.37" from one.
    public static func money(_ usd: Double) -> String { StatusFormat.money(usd) }

    /// A whole percentage of `part` in `whole`, rounded half up; 0 when `whole` is 0.
    public static func percent(_ part: Double, of whole: Double) -> Int {
        StatusFormat.percent(part, of: whole)
    }

    // MARK: Time

    /// Elapsed time on a clock, from whole seconds: "0:42", "12:05", "1:02:05".
    public static func elapsed(_ secs: Double) -> String { StatusFormat.elapsed(secs) }

    /// How long something took, from milliseconds: "3.2 s" below a minute, then "1:05".
    public static func took(ms: Int) -> String {
        let ms = max(0, ms)
        let tenths = (ms + 50) / 100
        if tenths < 600 { return "\(StatusFormat.tenths(tenths, keepZero: true)) s" }
        return elapsed(Double((ms + 500) / 1000))
    }

    /// An estimate of time, rounded so it claims no false precision: "31 s", "2.5 min",
    /// "14 min", "1 h 10 min". Callers put "about" or "~" before it.
    public static func estimate(_ secs: Double) -> String { StatusFormat.estimate(secs) }

    /// The same estimate in words, for screen readers: "31 seconds", "2.5 minutes",
    /// "1 hour 10 minutes".
    public static func estimateSpoken(_ secs: Double) -> String {
        StatusFormat.estimateSpoken(secs)
    }
}
