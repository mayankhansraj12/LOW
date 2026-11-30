import Foundation

/// A handle: `#6` names turn 6, `#6.3` its third tool call and result, `#6.3:120-140` lines
/// of that result's full output (`#6.3:120` is one line), `#6.f1` the first file attached
/// to turn 6, `#6.f1:p3-5` its pages and `#6.f1:120-140` lines of its text. Turns, calls,
/// files, pages and lines count from 1.
/// The same grammar as `low_types::refs::Handle`; both read `tests/fixtures/ui/refs.json`.
public struct Handle: Hashable, Sendable, CustomStringConvertible {
    public var turn: Int
    /// The tool call's place in its turn, from 1. Never with `file`.
    public var call: Int?
    /// The attached file's place among its message's files, from 1 (`f1`). Never with
    /// `call`.
    public var file: Int?
    /// First and last line, from 1, `first <= last`: of the call's full output, or of the
    /// file's text. Only with `call` or `file`.
    public var lines: ClosedRange<Int>?
    /// First and last page of the file, from 1. Only with `file`, never with `lines`.
    public var pages: ClosedRange<Int>?

    public init(
        turn: Int, call: Int? = nil, file: Int? = nil, lines: ClosedRange<Int>? = nil,
        pages: ClosedRange<Int>? = nil
    ) {
        self.turn = turn
        self.call = call
        self.file = file
        self.lines = lines
        self.pages = pages
    }

    /// `#6`, `#6.3`, `#6.3:120-140`, `#6.3:120`, `#6.f1`, `#6.f1:p3-5`, `#6.f1:p3` or
    /// `#6.f1:120-140`; the leading `#` may be left out.
    public init?(_ text: String) {
        var body = Substring(text)
        if body.first == "#" { body = body.dropFirst() }
        let head: Substring
        let range: Substring?
        if let colon = body.firstIndex(of: ":") {
            head = body[..<colon]
            range = body[body.index(after: colon)...]
        } else {
            head = body
            range = nil
        }
        let parts = head.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 1 || parts.count == 2, let turn = Handle.number(parts[0]) else {
            return nil
        }
        var call: Int?
        var file: Int?
        if parts.count == 2 {
            if parts[1].first == "f" {
                guard let n = Handle.number(parts[1].dropFirst()) else { return nil }
                file = n
            } else {
                guard let c = Handle.number(parts[1]) else { return nil }
                call = c
            }
        }
        var lines: ClosedRange<Int>?
        var pages: ClosedRange<Int>?
        if var range {
            guard call != nil || file != nil else { return nil }
            let isPages = range.first == "p"
            if isPages {
                guard file != nil else { return nil }
                range = range.dropFirst()
            }
            guard let span = Handle.span(range) else { return nil }
            if isPages { pages = span } else { lines = span }
        }
        self.init(turn: turn, call: call, file: file, lines: lines, pages: pages)
    }

    /// `120-140` or `120`.
    private static func span(_ s: Substring) -> ClosedRange<Int>? {
        let ends = s.split(separator: "-", omittingEmptySubsequences: false)
        guard ends.count == 1 || ends.count == 2, let a = Handle.number(ends[0]),
            let b = Handle.number(ends.count == 2 ? ends[1] : ends[0]), a <= b
        else { return nil }
        return a...b
    }

    /// Digits only, from 1, no sign and no leading zero.
    private static func number(_ s: Substring) -> Int? {
        guard !s.isEmpty, s.first != "0", s.allSatisfy({ $0.isASCII && $0.isNumber }) else {
            return nil
        }
        return Int(s)
    }

    /// `#6.3:120-140`, `#6.f1:p3-5`.
    public var description: String {
        var out = "#\(turn)"
        if let call { out += ".\(call)" }
        if let file { out += ".f\(file)" }
        let range = { (r: ClosedRange<Int>) in
            r.lowerBound == r.upperBound ? "\(r.lowerBound)" : "\(r.lowerBound)-\(r.upperBound)"
        }
        if let lines {
            out += ":" + range(lines)
        } else if let pages {
            out += ":p" + range(pages)
        }
        return out
    }

    /// The line a tool result starts with for the model: `[#6.3]`.
    public var line: String { "[\(description)]" }

    /// Splits a leading handle line (`[#6.3]` and a line break, or the whole text) off a
    /// tool result: the handle and the rest. Text that does not start with one comes back
    /// whole.
    public static func strip(_ text: String) -> (handle: Handle?, rest: Substring) {
        let whole = (handle: Handle?.none, rest: Substring(text))
        guard text.hasPrefix("[#"), let end = text.firstIndex(of: "]") else { return whole }
        let inside = text[text.index(text.startIndex, offsetBy: 2)..<end]
        var after = text[text.index(after: end)...]
        // "\r\n" is one Character in Swift.
        if let first = after.first, first == "\n" || first == "\r\n" {
            after = after.dropFirst()
        } else if !after.isEmpty {
            return whole
        }
        guard let handle = Handle(String(inside)) else { return whole }
        return (handle, after)
    }
}
