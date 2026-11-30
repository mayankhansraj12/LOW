import Foundation

/// A handle: `#6` names turn 6, `#6.3` its third tool call and result, `#6.3:120-140` lines
/// of that result's full output (`#6.3:120` is one line). Turns and calls count from 1.
/// The same grammar as `low_types::refs::Handle`; both read `tests/fixtures/ui/refs.json`.
public struct Handle: Hashable, Sendable, CustomStringConvertible {
    public var turn: Int
    public var call: Int?
    /// First and last line, from 1, `first <= last`. Only with `call`.
    public var lines: ClosedRange<Int>?

    public init(turn: Int, call: Int? = nil, lines: ClosedRange<Int>? = nil) {
        self.turn = turn
        self.call = call
        self.lines = lines
    }

    /// `#6`, `#6.3`, `#6.3:120-140` or `#6.3:120`; the leading `#` may be left out.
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
        if parts.count == 2 {
            guard let c = Handle.number(parts[1]) else { return nil }
            call = c
        }
        var lines: ClosedRange<Int>?
        if let range {
            guard call != nil else { return nil }
            let ends = range.split(separator: "-", omittingEmptySubsequences: false)
            guard ends.count == 1 || ends.count == 2, let a = Handle.number(ends[0]),
                let b = Handle.number(ends.count == 2 ? ends[1] : ends[0]), a <= b
            else { return nil }
            lines = a...b
        }
        self.init(turn: turn, call: call, lines: lines)
    }

    /// Digits only, from 1, no sign and no leading zero.
    private static func number(_ s: Substring) -> Int? {
        guard !s.isEmpty, s.first != "0", s.allSatisfy({ $0.isASCII && $0.isNumber }) else {
            return nil
        }
        return Int(s)
    }

    /// `#6.3:120-140`.
    public var description: String {
        var out = "#\(turn)"
        if let call { out += ".\(call)" }
        if let lines {
            out +=
                lines.lowerBound == lines.upperBound
                ? ":\(lines.lowerBound)" : ":\(lines.lowerBound)-\(lines.upperBound)"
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
