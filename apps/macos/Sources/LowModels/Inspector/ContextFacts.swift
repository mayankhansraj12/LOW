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
            ("Attached files", by.files ?? 0),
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

/// One file of the Context tab's list (plan-attachments 7.12): its icon, its name, its
/// facts with the form it was sent in, and its tokens in the model's context now.
public struct ContextFileRow: Hashable, Sendable, Identifiable {
    public var card: FileCard
    /// The tokens it takes now; `nil` until `attach.plan` answered, or for a file gone.
    public var tokens: Int?

    public var id: String { card.handle }

    /// "9.1K", or nothing.
    public var tokensText: String { tokens.map(StatusFormat.tokens) ?? "" }

    /// The facts, or why it is gone.
    public var facts: String {
        switch card.state {
        case .removed: "Removed"
        case .missing: "No longer on this computer"
        case .unknown, nil: card.facts
        }
    }

    /// The row's value for assistive technology: "PDF, 12 pages, sent as text, 9.1K tokens".
    public var spoken: String {
        var words = facts.replacingOccurrences(of: " · ", with: ", ")
            .replacingOccurrences(of: ", as ", with: ", sent as ")
        if let tokens { words += ", \(StatusFormat.tokens(tokens)) tokens" }
        return words
    }
}

/// The Context tab's "Files in context" (plan-attachments 7.12), and the files of earlier
/// epochs, which a compaction or a restart of the context took out of what is sent.
public struct ContextFiles: Hashable, Sendable {
    /// This epoch's files.
    public var rows: [ContextFileRow]
    /// Their tokens in all, "33.5K".
    public var total: String
    /// The line under the list: what the files cost again with every request.
    public var fact: String?
    /// The earlier epochs' files, folded under "Earlier files · N", each offering
    /// "Attach again".
    public var earlier: [ContextFileRow] = []

    public static let heading = "Files in context"
    /// The fold's detail.
    public static let earlierDetail = "not sent now"

    /// "Earlier files · 2".
    public var earlierLabel: String { "Earlier files · \(earlier.count)" }

    public var isEmpty: Bool { rows.isEmpty && earlier.isEmpty }

    /// The list of `cards`, their tokens from `plans` (in order) and the fact from `total`:
    /// metered, "Sent again with every request: 2.1 MB. Cached input makes repeats cheap.";
    /// local, "Reading them again takes about 1.2 min."; the plan route, "0.5 of the 0.7 MB
    /// the ChatGPT plan route takes per request."
    /// `earlier` names (by handle) the cards of earlier epochs: they are listed apart, with
    /// no tokens, and `plans` follows the live cards of this epoch.
    public static func of(
        _ cards: [FileCard], plans: [FilePlan]?, total: FileTotal?, filesBytes: Int?,
        local: Bool, inputs: InputLimits?, earlier: Set<String> = []
    ) -> ContextFiles {
        let now = cards.filter { !earlier.contains($0.handle) }
        let live = now.filter { $0.state == nil }
        var tokens: [String: Int] = [:]
        if let plans {
            for (card, plan) in zip(live, plans) { tokens[card.handle] = plan.tokens }
        }
        let rows = now.map { ContextFileRow(card: $0, tokens: tokens[$0.handle]) }
        let before =
            cards
            .filter { earlier.contains($0.handle) && $0.state == nil }
            .map { ContextFileRow(card: $0, tokens: nil) }
        let sum = rows.compactMap(\.tokens).reduce(0, +)
        let bytes = filesBytes ?? total?.bytes ?? 0
        var fact: String?
        if local {
            if let secs = total?.secs, secs > 0 {
                fact = "Reading them again takes about \(StatusFormat.estimate(secs))."
            }
        } else if inputs?.route == .chatgptPlan, let room = inputs?.filesRoom, room > 0 {
            fact =
                "\(megabytes(bytes)) of the \(megabytes(room)) MB the ChatGPT plan route takes "
                + "per request."
        } else if bytes > 0 {
            fact =
                "Sent again with every request: \(megabytes(bytes)) MB. Cached input makes "
                + "repeats cheap."
        }
        if rows.isEmpty { fact = nil }
        return ContextFiles(
            rows: rows, total: StatusFormat.tokens(sum), fact: fact, earlier: before)
    }

    /// Bytes in MB with one decimal, "2.1".
    static func megabytes(_ bytes: Int) -> String {
        String(format: "%.1f", Double(bytes) / 1_000_000)
    }
}
