import Foundation
import LowProtocol

/// What a `low://` link asks for (ui-spec 12.5), read as the egui app reads it
/// (`low_app::fx_ipc::link`): always the window, and a project or a session when it names
/// one. The links:
///
/// - `low://open?project=<path>&session=<id>`: either or both (percent-encoded).
/// - `low://session/<id>`, `low://project/<path>`; a session link may end in a block's
///   handle, `#6.3` (`Handle`), which the request carries as `at`.
/// - `low://` or anything else of the scheme: the window only.
public enum LowLink {
    /// The scheme the app is registered for (Info.plist).
    public static let scheme = "low"

    /// The request a link makes: `.open` with what it names, or `.focus`. `nil`: not a
    /// `low:` link at all.
    public static func request(_ url: String) -> ExternalRequest? {
        guard let colon = url.firstIndex(of: ":"),
            url[..<colon].lowercased() == scheme
        else { return nil }
        var rest = Substring(url[url.index(after: colon)...])
        while rest.hasPrefix("/") { rest = rest.dropFirst() }
        let (pathPart, query) = split(rest, at: "?")
        let (pathOnly, fragment) = split(pathPart, at: "#")
        var path = pathOnly
        while path.hasSuffix("/") { path = path.dropLast() }
        var project: String?
        var session: String?
        if path.contains("/") {
            let (head, tail) = split(path, at: "/")
            switch head {
            case "session": session = decode(tail)
            case "project": project = decode(tail)
            default: break
            }
        } else if path == "open" || path.isEmpty {
            let pairs = query.split(separator: "#", omittingEmptySubsequences: false)[0]
            for pair in pairs.split(separator: "&") {
                guard pair.contains("=") else { continue }
                let (key, value) = split(pair, at: "=")
                switch key {
                case "project": project = decode(value)
                case "session": session = decode(value)
                default: break
                }
            }
        }
        project = project.flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 }
        // A session id is letters, digits, `-` and `_` (`20261127-0915-k3f9aq`).
        let id = session.flatMap { s in
            !s.isEmpty && s.allSatisfy(isIDCharacter) ? SessionID(s) : nil
        }
        if project == nil && id == nil { return .focus }
        // `#6.3`: a handle as `Handle` reads it, only with a session; anything else is left
        // out.
        let at = id == nil ? nil : Handle(String(fragment))?.description
        return .open(project: project, session: id, at: at)
    }

    private static func isIDCharacter(_ c: Character) -> Bool {
        c.isASCII && (c.isLetter || c.isNumber || c == "-" || c == "_")
    }

    /// The text before the first `separator` and the text after it (empty without one).
    private static func split(_ s: Substring, at separator: Character) -> (Substring, Substring) {
        guard let i = s.firstIndex(of: separator) else { return (s, "") }
        return (s[..<i], s[s.index(after: i)...])
    }

    /// Percent-decoding, and `+` as a space, leaving bad escapes as they are.
    private static func decode(_ s: Substring) -> String {
        let b = Array(s.utf8)
        var out: [UInt8] = []
        var i = 0
        func hex(_ c: UInt8) -> UInt8? {
            switch c {
            case 48...57: c - 48
            case 65...70: c - 55
            case 97...102: c - 87
            default: nil
            }
        }
        while i < b.count {
            if b[i] == UInt8(ascii: "%"), i + 2 < b.count, let h = hex(b[i + 1]),
                let l = hex(b[i + 2])
            {
                out.append(h * 16 + l)
                i += 3
                continue
            }
            out.append(b[i] == UInt8(ascii: "+") ? UInt8(ascii: " ") : b[i])
            i += 1
        }
        return String(decoding: out, as: UTF8.self)
    }
}

extension AppModel {
    /// A `low://` link the system opened LOW with: served as a request from another LOW
    /// process is (`host.external`).
    public func openLink(_ url: URL) {
        guard let request = LowLink.request(url.absoluteString) else { return }
        receiveExternal(request)
    }
}
