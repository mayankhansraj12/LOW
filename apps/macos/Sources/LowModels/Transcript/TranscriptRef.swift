import Foundation
import LowProtocol

/// A reference chip's target (ui-spec 5.19, F5-06): the host marks `#6.3` and `path:line`
/// in an answer's prose as `Span`s with `style::REF` and an `href` of `low:#6.3` or
/// `low:file:src/x.rs:40`. A plain link to `low:file:` names a file the same way.
public enum TranscriptRef: Hashable, Sendable {
    /// A block by its handle, as `Handle` writes it (`#6.3`).
    case handle(String)
    /// A file of the project, with a line, or a range of lines (`line` to `end`), when the
    /// reference has one.
    case file(path: String, line: Int?, end: Int? = nil)

    /// The reference a `low:` link names; `nil` for any other link.
    public static func of(_ url: URL) -> TranscriptRef? {
        of(url.absoluteString)
    }

    /// The reference an `href` names; `nil` for any other link. A file's is
    /// `low:file:<path>[:<line>[-<end>]]`, its path percent-encoded so that every byte but
    /// ASCII letters, digits, `-`, `.`, `_`, `~` and `/` is `%XX`: a `:` in the path is
    /// always `%3A`, so the line is split off before the path is decoded, and a file named
    /// `notes:12` is not read as line 12 of `notes`.
    public static func of(_ href: String) -> TranscriptRef? {
        guard href.hasPrefix("low:"), !href.hasPrefix("low://") else { return nil }
        let rest = href.dropFirst("low:".count)
        if rest.hasPrefix("#") {
            return Handle(String(rest)).map { .handle($0.description) }
        }
        guard rest.hasPrefix("file:") else { return nil }
        var target = Substring(rest.dropFirst("file:".count))
        var line: Int?
        var end: Int?
        // `:40` or `:40-52` at the end, before anything is decoded.
        if let colon = target.lastIndex(of: ":"), colon != target.startIndex {
            let lines = target[target.index(after: colon)...]
            let parts = lines.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false)
            let numbers = parts.map { p in
                p.allSatisfy { $0.isASCII && $0.isNumber } ? Int(p) : nil
            }
            if let first = numbers.first ?? nil, numbers.allSatisfy({ $0 != nil }) {
                line = first
                end = numbers.count == 2 ? numbers[1] : nil
                target = target[..<colon]
            }
        }
        let path = String(target).removingPercentEncoding ?? String(target)
        return path.isEmpty ? nil : .file(path: path, line: line, end: end)
    }

    /// What the chip reads as, for its accessible name: `#6.3`, `src/x.rs:40`.
    public var target: String {
        switch self {
        case .handle(let h): h
        case .file(let path, let line?, let end?): "\(path):\(line)-\(end)"
        case .file(let path, let line?, nil): "\(path):\(line)"
        case .file(let path, nil, _): path
        }
    }

    /// `low://session/{id}#6.3` (F5-11), which `LowLink` reads back.
    public static func link(session: SessionID, handle: String) -> String {
        let fragment = Handle(handle)?.description ?? handle
        return "low://session/\(session.rawValue)\(fragment)"
    }

    /// "Quote in reply" (7.5): the handle and the block's first line, as a quote.
    public static func quote(handle: String?, line: String) -> String {
        [handle, line.isEmpty ? nil : line].compactMap { $0 }.joined(separator: " ")
    }
}
