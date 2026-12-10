import Foundation
import LowProtocol

// The words and numbers of the apps (ui-spec 7.9), as `low_view::format` prints them, so
// both apps say the same things; and where a session's model runs. The status line, the
// context meter, the composer's effort picker and the diff view use them.

// MARK: - Words and numbers (7.9)

/// Numbers, sizes, money and times as the apps print them (ui-spec 7.9), as
/// `low_view::format` prints them.
public enum StatusFormat {
    /// Half up, to whole units; 0 for negative and non-finite values.
    static func round(_ value: Double) -> Int {
        guard value.isFinite, value > 0 else { return 0 }
        return Int(min(value + 0.5, 9e15).rounded(.down))
    }

    /// Tenths as a number with one decimal (`12.5`); a decimal of 0 is dropped unless
    /// `keepZero`.
    static func tenths(_ tenths: Int, keepZero: Bool) -> String {
        tenths % 10 == 0 && !keepZero ? "\(tenths / 10)" : "\(tenths / 10).\(tenths % 10)"
    }

    /// Tokens: as they are below 1,000; from 1,000 one decimal and K, without a decimal of
    /// 0 (`18.2K`, `64K`); from 100,000 no decimal (`128K`).
    public static func tokens(_ n: Int) -> String {
        let n = max(0, n)
        if n < 1000 { return String(n) }
        let tenths = (n + 50) / 100
        if tenths < 1000 { return self.tenths(tenths, keepZero: false) + "K" }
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

    /// A speed: `118 tok/s`; one decimal below 20, `12.4 tok/s`.
    public static func speed(_ tokPerS: Double) -> String {
        let tenths = round(tokPerS * 10)
        return tenths < 200
            ? "\(self.tenths(tenths, keepZero: true)) tok/s" : "\(round(tokPerS)) tok/s"
    }

    /// A size in bytes: from 1 GB in GB with one decimal (`3.4 GB`), else in whole MB.
    public static func bytes(_ n: Int) -> String {
        let n = max(0, n)
        let mb = (n + 500_000) / 1_000_000
        if mb < 1000 { return "\(mb) MB" }
        return "\(tenths((n + 50_000_000) / 100_000_000, keepZero: true)) GB"
    }

    /// Memory from MiB: from 1 GB in GB with one decimal (`10.6 GB`), else whole MB.
    public static func memory(mib: Int) -> String {
        let mib = max(0, mib)
        if mib < 1024 { return "\(mib) MB" }
        return "\(tenths((mib * 10 + 512) / 1024, keepZero: true)) GB"
    }

    /// Memory used of a budget, the unit said once when both share it: `7.9 of 10.6 GB`.
    public static func memory(_ part: Int, of whole: Int) -> String {
        let p = memory(mib: part)
        let w = memory(mib: whole)
        if let pu = p.split(separator: " ").last, let wu = w.split(separator: " ").last,
            pu == wu, let number = p.split(separator: " ").first
        {
            return "\(number) of \(w)"
        }
        return "\(p) of \(w)"
    }

    /// A whole percentage, rounded half up; 0 when `whole` is 0.
    public static func percent(_ part: Double, of whole: Double) -> Int {
        whole <= 0 ? 0 : round(part * 100 / whole)
    }

    /// Money: `$0.042` below one dollar, `$1.37` from one.
    public static func money(_ usd: Double) -> String {
        let mills = round(usd * 1000)
        if mills < 1000 { return "$0." + pad(mills, 3) }
        // From the mills, so $2.445 (2444.999… in binary) is $2.45, as on the page.
        let cents = (mills + 5) / 10
        return "$\(cents / 100)." + pad(cents % 100, 2)
    }

    /// Elapsed time, from whole seconds: on a clock below an hour (`0:42`, `12:05`), then in
    /// words with the minutes floored (`1 h`, `1 h 2 min`), as `low_view::format::elapsed`.
    public static func elapsed(_ secs: Double) -> String {
        let s = secs.isFinite ? Int(min(max(secs, 0), 1e12).rounded(.down)) : 0
        if s < 3600 { return "\(s / 60):" + pad(s % 60, 2) }
        let (h, m) = (s / 3600, s / 60 % 60)
        return m == 0 ? "\(h) h" : "\(h) h \(m) min"
    }

    /// How long something has waited for the user, in calm words that change once a
    /// minute: `just now` below a minute, then `4 min`, then as `elapsed` from an hour (`1
    /// h 2 min`). A clock that ticks seconds at the user is a nag (bug 5 of the design
    /// pass).
    public static func waited(_ secs: Double) -> String {
        let s = secs.isFinite ? Int(min(max(secs, 0), 1e12).rounded(.down)) : 0
        if s < 60 { return "just now" }
        if s < 3600 { return "\(s / 60) min" }
        return elapsed(Double(s))
    }

    private enum Estimate {
        case seconds(Int)
        /// Tenths of a minute, from 1 to 10 minutes.
        case tenthsOfMinute(Int)
        case minutes(Int)
        /// Hours and minutes, the minutes to five.
        case hours(Int, Int)
    }

    private static func estimateOf(_ secs: Double) -> Estimate {
        let s = secs.isFinite ? max(secs, 0) : 0
        let whole = round(s)
        if whole < 60 { return .seconds(max(whole, 1)) }
        if whole < 600 { return .tenthsOfMinute(round(s / 6)) }
        let minutes = round(s / 60)
        if minutes < 60 { return .minutes(minutes) }
        let fives = round(s / 300) * 5
        return .hours(fives / 60, fives % 60)
    }

    /// An estimate that claims no false precision: `31 s`, `2.5 min`, `14 min`,
    /// `1 h 10 min`. Callers put "about" or "~" before it.
    public static func estimate(_ secs: Double) -> String {
        switch estimateOf(secs) {
        case .seconds(let s): "\(s) s"
        case .tenthsOfMinute(let t): "\(tenths(t, keepZero: false)) min"
        case .minutes(let m): "\(m) min"
        case .hours(let h, 0): "\(h) h"
        case .hours(let h, let m): "\(h) h \(m) min"
        }
    }

    /// What follows "Loading {model}" while a local model loads (5.10,
    /// `low_view::format::load_line`): " · about 9 s left" against the model's recorded
    /// load, else the stage and the time so far (" · reading the model · 3 s"), else the
    /// time so far (" · 1 s").
    public static func loadDetail(stage: LoadStage?, etaMs: Int?, elapsed: Double) -> String {
        if let etaMs { return " · about \(estimate(Double(etaMs) / 1000)) left" }
        let soFar = estimate(max(0, elapsed))
        guard let stage else { return " · \(soFar)" }
        return " · \(loadStageWords(stage)) · \(soFar)"
    }

    /// A load stage in words (`low_view::format::load_stage_words`).
    public static func loadStageWords(_ stage: LoadStage) -> String {
        switch stage {
        case .start, .unknown: "starting the server"
        case .read: "reading the model"
        case .weights: "loading the weights"
        case .setup: "setting up the model"
        case .warm: "warming up"
        }
    }

    /// The same estimate in words, for screen readers: `31 seconds`, `2.5 minutes`.
    public static func estimateSpoken(_ secs: Double) -> String {
        func unit(_ n: Int, _ one: String) -> String { n == 1 ? "1 \(one)" : "\(n) \(one)s" }
        switch estimateOf(secs) {
        case .seconds(let s): return unit(s, "second")
        case .tenthsOfMinute(let t) where t % 10 == 0: return unit(t / 10, "minute")
        case .tenthsOfMinute(let t): return "\(tenths(t, keepZero: true)) minutes"
        case .minutes(let m): return unit(m, "minute")
        case .hours(let h, 0): return unit(h, "hour")
        case .hours(let h, let m): return "\(unit(h, "hour")) \(unit(m, "minute"))"
        }
    }

    /// The totals of a turn: `0:42 · input 8.1K · output 412 · 97 % cached`
    /// (`low_view::format::turn_summary`).
    public static func turnSummary(_ stats: TurnStats) -> String {
        "\(elapsed(Double(stats.wallMs) / 1000)) · \(turnTokens(stats))"
    }

    /// A turn's tokens: `input 8.1K · output 412 · 97 % cached`. The cached share is the
    /// turn's `cachedPct` (worked out from its usage for an older engine), left out when
    /// nothing was cached and the engine did not say (`low_view::format::turn_tokens`).
    public static func turnTokens(_ stats: TurnStats) -> String {
        let u = stats.usage
        let total = u.input + u.cacheRead + u.cacheWrite
        var s = "input \(tokens(total)) · output \(tokens(u.output))"
        let pct =
            stats.cachedPct
            ?? (u.cacheRead > 0 && total > 0 ? min(100, u.cacheRead * 100 / total) : nil)
        if let pct { s += " · \(pct) % cached" }
        return s
    }

    /// The foot under a turn's last reply: its totals, then its cost when it had one,
    /// `0:42 · input 8.1K · output 412 · 97 % cached · $0.042`
    /// (`low_view::format::turn_foot`).
    public static func turnFoot(_ stats: TurnStats) -> String {
        var s = turnSummary(stats)
        if let cost = stats.costUsd, cost > 0 { s += " · " + money(cost) }
        return s
    }

    /// A local model's last speeds as the status line says them: `input 118 tok/s · output
    /// 12.4 tok/s`; `nil` when neither is known (`low_view::format::speeds`).
    public static func speeds(input: Double?, output: Double?) -> String? {
        let parts = speedFacts(input: input, output: output).map {
            "\($0.label.lowercased()) \($0.value)"
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    /// A local model's last speeds as the Model tab and the model cards list them:
    /// `("Input", "118 tok/s")`, `("Output", "12.4 tok/s")` (`low_view::format::speed_facts`).
    public static func speedFacts(input: Double?, output: Double?) -> [(
        label: String, value: String
    )] {
        [("Input", input), ("Output", output)].compactMap { label, tps in
            guard let tps, tps > 0 else { return nil }
            return (label, speed(tps))
        }
    }

    /// A session's tokens as the Model tab lists them: "Input tokens" with the part the
    /// cache served (`49.8K · 48K cached`), "Output tokens", then "Cache writes" and
    /// "Reasoning tokens" when there are some (`low_view::format::token_facts`).
    public static func tokenFacts(_ u: Usage) -> [(label: String, value: String)] {
        let total = u.input + u.cacheRead + u.cacheWrite
        var rows: [(label: String, value: String)] = [
            ("Input tokens", "\(tokens(total)) · \(tokens(u.cacheRead)) cached"),
            ("Output tokens", tokens(u.output)),
        ]
        if u.cacheWrite > 0 { rows.append(("Cache writes", tokens(u.cacheWrite))) }
        if let r = u.reasoning, r > 0 { rows.append(("Reasoning tokens", tokens(r))) }
        return rows
    }

    private static func pad(_ n: Int, _ width: Int) -> String {
        let digits = String(n)
        return String(repeating: "0", count: max(0, width - digits.count)) + digits
    }
}

// MARK: - The plan shelf (plan-design-pass 2.3)

/// The composer's top shelf while the session has a plan: the step's place, "Step 4 of 5",
/// then its text; progress is "3 done". One counting convention: a place reads "Step n of
/// m", progress reads "k done", and neither is a bare "3 of 5".
public struct PlanShelf: Hashable, Sendable {
    /// The glyph: in progress or pending; `done` when all steps are done.
    public var status: TodoStatus
    /// "Step 4 of 5"; empty when all are done.
    public var place: String
    /// The step's text, or "All 5 steps done".
    public var text: String
    public var done: Int
    public var total: Int

    /// "3 done".
    public var progress: String { "\(done) done" }

    /// What the shelf reads: "Step 4 of 5 · Update the parser test's expectation".
    public var line: String { place.isEmpty ? text : "\(place) · \(text)" }

    /// The shelf of a plan: the step in progress, else the first not done, else all done;
    /// none without to-dos.
    public static func of(_ todos: [Todo]) -> PlanShelf? {
        guard !todos.isEmpty else { return nil }
        let done = todos.filter { $0.status == .done }.count
        let at =
            todos.firstIndex { $0.status == .inProgress }
            ?? todos.firstIndex { $0.status != .done }
        guard let at else {
            return PlanShelf(
                status: .done, place: "", text: "All \(todos.count) steps done", done: done,
                total: todos.count)
        }
        return PlanShelf(
            status: todos[at].status == .inProgress ? .inProgress : .pending,
            place: "Step \(at + 1) of \(todos.count)", text: todos[at].text, done: done,
            total: todos.count)
    }
}

// MARK: - Where the model runs

/// Where a session's model runs, for the model picker's icon (5.17) and for the prices the
/// apps state: re-reading the context costs time only on this computer.
public enum ModelPlace: Hashable, Sendable, CaseIterable {
    /// LOW runs it with llama-server (`local/...`).
    case computer
    /// A provider's service (`anthropic`, `openai`, `openrouter`, `venice`).
    case cloud
    /// A server of the user's own (`ollama`, a `[providers.<id>]` section).
    case server

    /// The place of a `provider/model`. The built-in providers are those of
    /// docs/config.md; any other provider is a server the user configured.
    public static func of(_ model: String) -> ModelPlace {
        let provider = ModelRef(model)?.provider ?? model
        switch provider {
        case "local": return .computer
        case "anthropic", "openai", "openrouter", "venice": return .cloud
        default: return .server
        }
    }

    /// The model's name without its provider: `granite-4.2-3b`.
    public static func name(_ model: String) -> String {
        ModelRef(model)?.model ?? model
    }
}
