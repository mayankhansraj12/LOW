import Foundation

/// The fuzzy scorer that ranks the command palette (ui-spec 6.6), the sidebar search
/// (6.1.1) and file completion (5.17). It runs in the app, so typing needs no round trip;
/// the egui app has the same scorer, and `tests/fixtures/ui/fuzzy.json` holds the vectors
/// both pass.
///
/// A query matches a candidate when its characters appear in it in order, ignoring case.
/// The score is that of the best alignment, found as fzy finds it, in whole numbers:
///
/// - A matched character right after the previous match scores `consecutive`; any other
///   matched letter or digit scores the bonus of its place: `slash` at the start or after
///   `/`, `dot` after `.`, `word` after any other character that is not a letter or digit,
///   `capital` for a capital after a small letter, else 0. Other matched characters score 0.
/// - Each unmatched character costs `gapLeading` before the first match, `gapTrailing`
///   after the last, and `gapInner` between matches.
/// - An empty query matches everything with 0. A query that matches a candidate of its
///   own length scores `exact`.
///
/// Characters are Unicode scalars, each lowercased on its own (a scalar whose lowercase is
/// several scalars stays as it is); positions count scalars from 0. Lists keep their order
/// among equal scores.
public enum Fuzzy {
    public static let consecutive = 1000
    public static let slash = 900
    public static let word = 800
    public static let capital = 700
    public static let dot = 600
    public static let gapLeading = -5
    public static let gapTrailing = -5
    public static let gapInner = -10
    public static let exact = 1_000_000_000

    /// A match: its score, and the positions of the matched characters in the candidate.
    public struct Match: Hashable, Sendable {
        public var score: Int
        public var positions: [Int]

        public init(score: Int, positions: [Int]) {
            self.score = score
            self.positions = positions
        }
    }

    /// No alignment ends here; far enough from zero that adding penalties stays below
    /// `unreachable`.
    private static let none = Int.min / 2
    private static let unreachable = Int.min / 4

    /// The best match of `query` in `candidate`, or nil when it does not match.
    public static func match(_ query: String, in candidate: String) -> Match? {
        let needle = query.unicodeScalars.map(lower)
        let hay = Array(candidate.unicodeScalars)
        let folded = hay.map(lower)
        let n = needle.count
        let m = hay.count
        guard n > 0 else { return Match(score: 0, positions: []) }
        var k = 0
        for c in folded where k < n && c == needle[k] { k += 1 }
        guard k == n else { return nil }
        if n == m { return Match(score: exact, positions: Array(0..<m)) }

        var bonus = [Int](repeating: 0, count: m)
        var last: Unicode.Scalar = "/"
        for (j, c) in hay.enumerated() {
            bonus[j] = place(after: last, c)
            last = c
        }
        // d: the best score with needle[i] matched at hay[j]; b: the best with needle[...i]
        // matched within hay[...j], gaps after the match counted.
        var d = [Int](repeating: none, count: n * m)
        var b = [Int](repeating: none, count: n * m)
        for i in 0..<n {
            let gap = i == n - 1 ? gapTrailing : gapInner
            var best = none
            for j in 0..<m {
                var score = none
                if folded[j] == needle[i] {
                    if i == 0 {
                        score = j * gapLeading + bonus[j]
                    } else if j > 0 {
                        let before = (i - 1) * m + j - 1
                        score = max(b[before] + bonus[j], d[before] + consecutive)
                    }
                }
                d[i * m + j] = score
                best = max(score, best + gap)
                b[i * m + j] = best
            }
        }

        // Walk back from the end: the rightmost match that gives each row's best, and the
        // one just before it whenever the score came from a consecutive match.
        var positions = [Int](repeating: 0, count: n)
        var mustFollow = false
        var j = m - 1
        for i in stride(from: n - 1, through: 0, by: -1) {
            while j >= 0 {
                let at = i * m + j
                if d[at] > unreachable && (mustFollow || d[at] == b[at]) {
                    mustFollow = i > 0 && j > 0 && d[at] == d[at - m - 1] + consecutive
                    positions[i] = j
                    j -= 1
                    break
                }
                j -= 1
            }
        }
        return Match(score: b[n * m - 1], positions: positions)
    }

    /// The items that match, best first; items with equal scores keep their order.
    public static func rank<T>(_ query: String, _ items: [T], by text: (T) -> String)
        -> [(item: T, match: Match)]
    {
        items.enumerated()
            .compactMap { i, item in match(query, in: text(item)).map { (i, item, $0) } }
            .sorted { $0.2.score != $1.2.score ? $0.2.score > $1.2.score : $0.0 < $1.0 }
            .map { (item: $0.1, match: $0.2) }
    }

    /// The bonus of a letter or digit `c` that follows `last`.
    private static func place(after last: Unicode.Scalar, _ c: Unicode.Scalar) -> Int {
        guard isWordCharacter(c) else { return 0 }
        if !isWordCharacter(last) {
            return last == "/" ? slash : last == "." ? dot : word
        }
        return c.properties.isUppercase && last.properties.isLowercase ? capital : 0
    }

    private static func isWordCharacter(_ c: Unicode.Scalar) -> Bool {
        c.properties.isAlphabetic || ("0"..."9").contains(c)
    }

    private static func lower(_ c: Unicode.Scalar) -> Unicode.Scalar {
        let mapped = c.properties.lowercaseMapping.unicodeScalars
        return mapped.count == 1 ? mapped.first! : c
    }
}
