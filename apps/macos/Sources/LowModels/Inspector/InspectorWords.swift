import Foundation

/// Words and numbers as the inspector writes them (ui-spec 7.9). Each function is the
/// Swift twin of the one of the same name in `low_view::format`, so the Mac app says what
/// the egui app and the bridge say; the tests hold the same tables.
public enum InspectorWords {
    // MARK: Numbers

    /// Tokens: as they are below 1,000; from 1,000 one decimal and K, without a decimal of
    /// 0 ("18.2K", "64K"); from 100,000 no decimal ("128K").
    public static func tokens(_ n: Int) -> String {
        let n = max(0, n)
        if n < 1000 { return String(n) }
        let tenths = (n + 50) / 100
        if tenths < 1000 { return tenthsOf(tenths, keepZero: false) + "K" }
        return "\((n + 500) / 1000)K"
    }

    /// A count with its thousands marked: "1,240".
    public static func count(_ n: Int) -> String {
        let digits = String(max(0, n))
        var out = ""
        for (i, d) in digits.enumerated() {
            if i > 0 && (digits.count - i) % 3 == 0 { out.append(",") }
            out.append(d)
        }
        return out
    }

    /// A speed in tokens a second: "118 tok/s"; one decimal below 20, "12.4 tok/s".
    public static func speed(_ tokPerSec: Double) -> String {
        let tenths = round(tokPerSec * 10)
        if tenths < 200 { return "\(tenthsOf(tenths, keepZero: true)) tok/s" }
        return "\(round(tokPerSec)) tok/s"
    }

    /// Money: "$0.042" below one dollar, "$1.37" from one.
    public static func money(_ usd: Double) -> String {
        let mills = round(usd * 1000)
        if mills < 1000 {
            let digits = String(mills)
            return "$0." + String(repeating: "0", count: max(0, 3 - digits.count)) + digits
        }
        let cents = round(usd * 100)
        let rest = cents % 100
        return "$\(cents / 100).\(rest < 10 ? "0" : "")\(rest)"
    }

    /// A whole percentage of `part` in `whole`, rounded half up; 0 when `whole` is 0.
    public static func percent(_ part: Double, of whole: Double) -> Int {
        whole > 0 ? round(part * 100 / whole) : 0
    }

    // MARK: Time

    /// Elapsed time on a clock, from whole seconds: "0:42", "12:05", "1:02:05".
    public static func elapsed(_ secs: Double) -> String {
        let s = secs.isFinite ? Int(min(max(secs, 0), 1e12).rounded(.down)) : 0
        func two(_ n: Int) -> String { n < 10 ? "0\(n)" : String(n) }
        if s < 3600 { return "\(s / 60):\(two(s % 60))" }
        return "\(s / 3600):\(two(s / 60 % 60)):\(two(s % 60))"
    }

    /// How long something took, from milliseconds: "3.2 s" below a minute, then "1:05".
    public static func took(ms: Int) -> String {
        let ms = max(0, ms)
        let tenths = (ms + 50) / 100
        if tenths < 600 { return "\(tenthsOf(tenths, keepZero: true)) s" }
        return elapsed(Double((ms + 500) / 1000))
    }

    /// An estimate of time, rounded so it claims no false precision: "31 s", "2.5 min",
    /// "14 min", "1 h 10 min". Callers put "about" or "~" before it.
    public static func estimate(_ secs: Double) -> String {
        switch Estimate(secs) {
        case .seconds(let s): "\(s) s"
        case .tenthsOfMinute(let t): "\(tenthsOf(t, keepZero: false)) min"
        case .minutes(let m): "\(m) min"
        case .hours(let h, 0): "\(h) h"
        case .hours(let h, let m): "\(h) h \(m) min"
        }
    }

    /// The same estimate in words, for screen readers: "31 seconds", "2.5 minutes",
    /// "1 hour 10 minutes".
    public static func estimateSpoken(_ secs: Double) -> String {
        func unit(_ n: Int, _ one: String) -> String { n == 1 ? "1 \(one)" : "\(n) \(one)s" }
        switch Estimate(secs) {
        case .seconds(let s): return unit(s, "second")
        case .tenthsOfMinute(let t) where t % 10 == 0: return unit(t / 10, "minute")
        case .tenthsOfMinute(let t): return "\(tenthsOf(t, keepZero: true)) minutes"
        case .minutes(let m): return unit(m, "minute")
        case .hours(let h, 0): return unit(h, "hour")
        case .hours(let h, let m): return "\(unit(h, "hour")) \(unit(m, "minute"))"
        }
    }

    // MARK: Helpers

    /// An estimate's unit and amount.
    private enum Estimate {
        case seconds(Int)
        /// Tenths of a minute, from 1 to 10 minutes.
        case tenthsOfMinute(Int)
        case minutes(Int)
        /// Hours and minutes, the minutes to five.
        case hours(Int, Int)

        init(_ secs: Double) {
            let s = secs.isFinite ? max(secs, 0) : 0
            let whole = InspectorWords.round(s)
            if whole < 60 {
                self = .seconds(max(whole, 1))
            } else if whole < 600 {
                self = .tenthsOfMinute(InspectorWords.round(s / 6))
            } else if InspectorWords.round(s / 60) < 60 {
                self = .minutes(InspectorWords.round(s / 60))
            } else {
                let fives = InspectorWords.round(s / 300) * 5
                self = .hours(fives / 60, fives % 60)
            }
        }
    }

    /// Tenths as a number with one decimal, "12.5"; a decimal of 0 is dropped ("12")
    /// unless `keepZero`.
    static func tenthsOf(_ tenths: Int, keepZero: Bool) -> String {
        tenths % 10 == 0 && !keepZero ? String(tenths / 10) : "\(tenths / 10).\(tenths % 10)"
    }

    /// Half up, to whole units; 0 for negative and non-finite values.
    static func round(_ v: Double) -> Int {
        guard v.isFinite, v > 0 else { return 0 }
        return Int(min(v + 0.5, 9e15).rounded(.down))
    }
}
