import Foundation
import LowProtocol

/// The numbers and words of the Context tab (ui-spec 6.1.5), from the session's context
/// meter: the bar and its marks, the categories largest first, and the facts.
public struct ContextFacts: Equatable, Sendable {
    /// The meter's state (5.18): a warning once `used >= warn_at`, critical once
    /// `used >= compact_at`. A mark of 0 is not known and never reached.
    public enum Level: Equatable, Sendable {
        case ok
        case warning
        case critical
    }

    /// One category of what fills the window.
    public struct Category: Equatable, Sendable, Identifiable {
        public var name: String
        public var tokens: Int
        /// The tokens as the row shows them: "9.1K".
        public var value: String
        /// Its share of the largest category, 0 to 1: the length of its bar.
        public var share: Double
        /// Its share of what is used, as the legend row writes it: "38 %".
        public var percent: String
        public var id: String { name }
    }

    /// A row of a label and its value.
    public struct Fact: Equatable, Sendable, Identifiable {
        public var label: String
        public var value: String
        public var id: String { label }

        public init(_ label: String, _ value: String) {
            self.label = label
            self.value = value
        }
    }

    /// "epoch 2": how many times the conversation was compacted, as the engine counts.
    public var epoch: String
    /// The head's words at the right (D2-08): "Compacted 2 times"; `nil` before the first
    /// compaction, when "epoch 0" would be jargon.
    public var compacted: String?
    /// The total in `metric`: "18.2K".
    public var total: String
    /// After it, in `small`: "of 64K tokens · 28 %".
    public var totalOf: String
    public var level: Level
    /// The tokens used and the window, for the stacked meter.
    public var usedTokens: Int
    public var windowTokens: Int
    /// The bar's fill, `used / window`, 0 to 1.
    public var fill: Double
    /// Where the bar's 1 pt marks go, as fractions of it, when known.
    public var warnMark: Double?
    public var compactMark: Double?
    /// "18.2K of 64K tokens · 28 %".
    public var usage: String
    /// "Warns at 70 % · compacts at 90 %"; `nil` when neither mark is known.
    public var marks: String?
    /// The non-zero categories, largest first.
    public var categories: [Category]
    /// Cached on the server, reading speed and re-reading everything (local models only),
    /// then what is free and what is kept for the reply.
    public var facts: [Fact]
    /// The bar's accessible value: "28 percent used, 18.2K of 64K tokens, re-reading takes
    /// about 2.5 minutes".
    public var spoken: String
    /// What re-reading the whole context costs, "about 2.5 min": for a local model whose
    /// reading speed is known, else `nil`.
    public var reread: String?

    /// - Parameter local: the model runs on this computer, so reading costs are stated.
    public init(meter m: ContextMeter, local: Bool) {
        typealias W = InspectorWords
        func frac(_ n: Int) -> Double? {
            m.window > 0 ? min(max(Double(n) / Double(m.window), 0), 1) : nil
        }
        func pct(_ n: Int) -> Int { W.percent(Double(n), of: Double(m.window)) }
        let known = local && m.readTps > 0 && m.fullRereadSecs > 0
        usedTokens = m.used
        windowTokens = m.window
        epoch = "epoch \(m.epoch)"
        compacted = ContextFacts.compacted(m.epoch)
        level =
            m.compactAt > 0 && m.used >= m.compactAt
            ? .critical : m.warnAt > 0 && m.used >= m.warnAt ? .warning : .ok
        fill = frac(m.used) ?? 0
        warnMark = m.warnAt > 0 ? frac(m.warnAt) : nil
        compactMark = m.compactAt > 0 ? frac(m.compactAt) : nil
        let used = W.tokens(m.used)
        let window = W.tokens(m.window)
        usage = "\(used) of \(window) tokens · \(pct(m.used)) %"
        total = used
        totalOf = "of \(window) tokens · \(pct(m.used)) %"
        var parts: [String] = []
        if m.warnAt > 0 { parts.append("warns at \(pct(m.warnAt)) %") }
        if m.compactAt > 0 { parts.append("compacts at \(pct(m.compactAt)) %") }
        marks = parts.isEmpty ? nil : ContextFacts.capitalized(parts.joined(separator: " · "))

        let named = ContextFacts.named(m.by).enumerated().filter { $0.element.tokens > 0 }
        let sorted = named.sorted {
            $0.element.tokens != $1.element.tokens
                ? $0.element.tokens > $1.element.tokens : $0.offset < $1.offset
        }
        let largest = Double(sorted.first?.element.tokens ?? 0)
        let sum = sorted.reduce(0) { $0 + $1.element.tokens }
        categories = sorted.map { _, c in
            Category(
                name: c.name, tokens: c.tokens, value: W.tokens(c.tokens),
                share: largest > 0 ? Double(c.tokens) / largest : 0,
                percent: "\(W.percent(Double(c.tokens), of: Double(sum))) %")
        }

        reread = known ? "about \(W.estimate(m.fullRereadSecs))" : nil
        var facts: [Fact] = []
        if local {
            facts.append(Fact("Cached on the server", W.tokens(m.cachedPrefix)))
            if m.readTps > 0 { facts.append(Fact("Reading speed", W.speed(m.readTps))) }
            if let reread { facts.append(Fact("Re-reading everything", reread)) }
        }
        facts.append(Fact("Free", W.tokens(m.free)))
        facts.append(Fact("Kept for the reply", W.tokens(m.reservedOutput)))
        self.facts = facts

        var spoken = "\(pct(m.used)) percent used, \(used) of \(window) tokens"
        switch level {
        case .ok where known:
            spoken += ", re-reading takes about \(W.estimateSpoken(m.fullRereadSecs))"
        case .warning:
            spoken += ", compacts at \(W.tokens(m.compactAt))"
        default:
            break
        }
        self.spoken = spoken
    }

    /// The categories of `ContextMeter.by` with the names the tab shows, in the order of
    /// their fields. Ties in size keep this order.
    public static func named(_ by: Categories) -> [(name: String, tokens: Int)] {
        [
            ("System prompt", by.system), ("Tool definitions", by.tools),
            ("Memory and summary", by.memory), ("Pinned notes", by.pins),
            ("Your messages", by.user), ("Replies", by.assistant), ("Reasoning", by.thinking),
            ("Tool results", by.toolResults), ("Images", by.images),
        ]
    }

    /// "Compacted 1 time", "Compacted 2 times"; `nil` for none.
    public static func compacted(_ epoch: Int) -> String? {
        switch epoch {
        case ...0: nil
        case 1: "Compacted 1 time"
        default: "Compacted \(epoch) times"
        }
    }

    /// The question of the "Compact…" popover. `reread` is the price, "about 2.5 min"; for
    /// a cloud model, or a local one whose speed is not known, the sentence about time is
    /// left out.
    public static func compactPrompt(reread: String?) -> String {
        var text = "Compact the conversation? LOW writes a summary and carries on from it."
        if let reread {
            text += " Re-reading everything now would take \(reread); after compacting it takes"
            text += " less."
        }
        return text
    }

    /// The question of the "Clear…" popover.
    public static let clearPrompt =
        "Start fresh in this session? The conversation leaves the model's context. Files are"
        + " not touched."

    private static func capitalized(_ text: String) -> String {
        text.prefix(1).uppercased() + text.dropFirst()
    }
}
