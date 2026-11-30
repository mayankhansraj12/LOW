import Foundation

// The changed words of a removed line and the added line it pairs with (ui-spec 5.23), the
// Swift twin of `low_view::format::{word_tokens, word_marks}`. Both match
// `tests/fixtures/ui/diff-words.json`. Ranges are UTF-8 byte offsets into each line, and
// tokens are compared by their bytes, as in Rust (not by Swift's canonical equivalence).

public enum DiffWords {
    /// The most tokens a pair of lines may have, multiplied, to be compared.
    public static let maxCells = 65_536
    /// The longest run of removed lines, followed by as many added ones, whose words are
    /// marked (`[limits] word_marks_max_lines`; a UI test keeps it equal to the token).
    public static let maxLines = 8

    /// The changed words of each removed line and the added line paired with it, by the
    /// rows' ids: in a run of removed lines followed at once by as many added ones, at most
    /// `maxLines` long (plan-design-pass 1.7).
    public static func paired(_ rows: [DiffRow]) -> [Int: [Range<Int>]] {
        var out: [Int: [Range<Int>]] = [:]
        var i = 0
        while i < rows.count {
            guard rows[i].kind == .removed else {
                i += 1
                continue
            }
            var j = i
            while j < rows.count, rows[j].kind == .removed { j += 1 }
            var k = j
            while k < rows.count, rows[k].kind == .added { k += 1 }
            let n = j - i
            if n == k - j, n <= maxLines {
                for p in 0..<n {
                    let (old, new) = marks(old: rows[i + p].text, new: rows[j + p].text)
                    if !old.isEmpty { out[rows[i + p].id] = old }
                    if !new.isEmpty { out[rows[j + p].id] = new }
                }
            }
            i = max(k, i + 1)
        }
        return out
    }

    /// A line's tokens: runs of `[A-Za-z0-9_]`, runs of white space, and every other
    /// character alone. UTF-8 byte ranges.
    public static func tokens(_ line: String) -> [Range<Int>] {
        enum Kind { case word, space, other }
        func kind(_ c: Unicode.Scalar) -> Kind {
            if c.isASCII, c.properties.isAlphabetic || ("0"..."9").contains(c) || c == "_" {
                return .word
            }
            return c.properties.isWhitespace ? .space : .other
        }
        var out: [Range<Int>] = []
        var last: Kind?
        var at = 0
        for c in line.unicodeScalars {
            let k = kind(c)
            let end = at + UTF8.width(c)
            if k != .other, k == last, let r = out.last {
                out[out.count - 1] = r.lowerBound..<end
            } else {
                out.append(at..<end)
            }
            last = k
            at = end
        }
        return out
    }

    /// The marks of the removed line `old`, then of the added line `new`, by the rules of
    /// `low_view::format::word_marks`.
    public static func marks(old: String, new: String) -> (old: [Range<Int>], new: [Range<Int>]) {
        let (a, b) = (tokens(old), tokens(new))
        let none: (old: [Range<Int>], new: [Range<Int>]) = ([], [])
        let (cells, overflow) = a.count.multipliedReportingOverflow(by: b.count)
        if overflow || cells > maxCells { return none }
        let (ob, nb) = (Array(old.utf8), Array(new.utf8))
        let (n, m) = (a.count, b.count)
        func same(_ i: Int, _ j: Int) -> Bool { ob[a[i]].elementsEqual(nb[b[j]]) }
        // lcs[i][j]: the longest common subsequence of a[i...] and b[j...].
        var lcs = [Int](repeating: 0, count: (n + 1) * (m + 1))
        func at(_ i: Int, _ j: Int) -> Int { i * (m + 1) + j }
        for i in stride(from: n - 1, through: 0, by: -1) {
            for j in stride(from: m - 1, through: 0, by: -1) {
                lcs[at(i, j)] =
                    same(i, j)
                    ? lcs[at(i + 1, j + 1)] + 1 : max(lcs[at(i + 1, j)], lcs[at(i, j + 1)])
            }
        }
        var (keptA, keptB) = (
            [Bool](repeating: false, count: n), [Bool](repeating: false, count: m)
        )
        var (i, j) = (0, 0)
        while i < n, j < m {
            if same(i, j) {
                keptA[i] = true
                keptB[j] = true
                i += 1
                j += 1
            } else if lcs[at(i + 1, j)] >= lcs[at(i, j + 1)] {
                i += 1
            } else {
                j += 1
            }
        }
        let ma = runs(ob, a, keptA)
        let mb = runs(nb, b, keptB)
        if (ma.isEmpty && mb.isEmpty) || heavy(ob, ma) || heavy(nb, mb) { return none }
        return (ma, mb)
    }

    /// The runs of tokens not kept, without the white space at their ends.
    static func runs(_ bytes: [UInt8], _ tokens: [Range<Int>], _ kept: [Bool]) -> [Range<Int>] {
        var out: [Range<Int>] = []
        var run: Range<Int>?
        for (t, k) in zip(tokens, kept) {
            if !k {
                run = run.map { $0.lowerBound..<t.upperBound } ?? t
            } else if let r = run {
                if let r = trimmed(bytes, r) { out.append(r) }
                run = nil
            }
        }
        if let r = run, let r = trimmed(bytes, r) { out.append(r) }
        return out
    }

    /// A run without the white space at its ends; nil when nothing else is left.
    static func trimmed(_ bytes: [UInt8], _ r: Range<Int>) -> Range<Int>? {
        let s = String(decoding: bytes[r], as: UTF8.self)
        let scalars = Array(s.unicodeScalars)
        let lead = scalars.prefix { $0.properties.isWhitespace }
        let tail = scalars.reversed().prefix { $0.properties.isWhitespace }
        guard lead.count < scalars.count else { return nil }
        let start = r.lowerBound + lead.reduce(0) { $0 + UTF8.width($1) }
        let end = r.upperBound - tail.reduce(0) { $0 + UTF8.width($1) }
        return start..<end
    }

    /// More than 60 % of the line's characters that are not white space are marked.
    static func heavy(_ bytes: [UInt8], _ marks: [Range<Int>]) -> Bool {
        func solid(_ b: ArraySlice<UInt8>) -> Int {
            String(decoding: b, as: UTF8.self).unicodeScalars
                .filter { !$0.properties.isWhitespace }.count
        }
        let all = solid(bytes[...])
        return all > 0 && marks.map { solid(bytes[$0]) }.reduce(0, +) * 10 > all * 6
    }
}
