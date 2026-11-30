import Foundation
import LowProtocol

/// A reference chip's target (ui-spec 5.19, F5-06): the host marks `#6.3` and `path:line`
/// in an answer's prose as `Span`s with `style::REF` and an `href` of `low:#6.3` or
/// `low:file:src/x.rs:40`.
public enum TranscriptRef: Hashable, Sendable {
    /// A block by its handle, as `Handle` writes it (`#6.3`).
    case handle(String)
    /// A file of the project, with a line when the reference has one.
    case file(path: String, line: Int?)

    /// The reference a `low:` link names; `nil` for any other link.
    public static func of(_ url: URL) -> TranscriptRef? {
        of(url.absoluteString)
    }

    /// The reference an `href` names; `nil` for any other link.
    public static func of(_ href: String) -> TranscriptRef? {
        guard href.hasPrefix("low:"), !href.hasPrefix("low://") else { return nil }
        let rest = href.dropFirst("low:".count)
        if rest.hasPrefix("#") {
            return Handle(String(rest)).map { .handle($0.description) }
        }
        guard rest.hasPrefix("file:") else { return nil }
        let target =
            String(rest.dropFirst("file:".count)).removingPercentEncoding
            ?? String(rest.dropFirst("file:".count))
        // `src/x.rs:40`: the line after the last colon, when it is a number.
        if let colon = target.lastIndex(of: ":"),
            let line = Int(target[target.index(after: colon)...]),
            colon != target.startIndex
        {
            return .file(path: String(target[..<colon]), line: line)
        }
        return target.isEmpty ? nil : .file(path: target, line: nil)
    }

    /// What the chip reads as, for its accessible name: `#6.3`, `src/x.rs:40`.
    public var target: String {
        switch self {
        case .handle(let h): h
        case .file(let path, let line): line.map { "\(path):\($0)" } ?? path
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
