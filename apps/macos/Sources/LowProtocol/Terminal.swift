import Foundation

/// `term.open` and `term.resize`: a size in cells.
public struct TermSize: Codable, Hashable, Sendable {
    public var id: SessionID
    public var cols: Int
    public var rows: Int
    /// `term.open` only: the view may show the terminal's launch animation (reduce motion
    /// is off, it is not a scripted run); the host plays it when `[ui] intro` says it is
    /// due, once a host run. `nil`: no launch.
    public var intro: Bool?

    public init(id: SessionID, cols: Int, rows: Int, intro: Bool? = nil) {
        self.id = id
        self.cols = cols
        self.rows = rows
        self.intro = intro
    }
}

/// What the user did in the terminal view.
public enum TermInput: Hashable, Sendable {
    case key(TermKey)
    /// Text from the input method (dead keys, IME). One character is typed as a key.
    case text(String)
    case paste(String)
    /// Lines to scroll the transcript: positive up, negative down.
    case scroll(Int)
    /// A click on a cell: it ends the launch animation while that plays.
    case click(TermCursor)
}

/// `term.input`: `{"id":..,"key":{...}}`, or `"text"`, `"paste"`, `"scroll"` or `"click"` in
/// its place.
public struct TermInputParams: Codable, Hashable, Sendable {
    public var id: SessionID
    public var input: TermInput

    public init(id: SessionID, input: TermInput) {
        self.id = id
        self.input = input
    }

    enum Keys: String, CodingKey {
        case id
        case key
        case text
        case paste
        case scroll
        case click
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        id = try c.decode(SessionID.self, forKey: .id)
        if let key = try c.decodeIfPresent(TermKey.self, forKey: .key) {
            input = .key(key)
        } else if let text = try c.decodeIfPresent(String.self, forKey: .text) {
            input = .text(text)
        } else if let paste = try c.decodeIfPresent(String.self, forKey: .paste) {
            input = .paste(paste)
        } else if let at = try c.decodeIfPresent([Int].self, forKey: .click), at.count == 2 {
            input = .click(TermCursor(x: at[0], y: at[1]))
        } else {
            input = .scroll(try c.decode(Int.self, forKey: .scroll))
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        try c.encode(id, forKey: .id)
        switch input {
        case .key(let key): try c.encode(key, forKey: .key)
        case .text(let text): try c.encode(text, forKey: .text)
        case .paste(let text): try c.encode(text, forKey: .paste)
        case .scroll(let lines): try c.encode(lines, forKey: .scroll)
        case .click(let at): try c.encode([at.x, at.y], forKey: .click)
        }
    }
}

public struct TermKey: Codable, Hashable, Sendable {
    public var code: KeyCode
    /// `char`: exactly one Unicode scalar.
    public var ch: String?
    /// `f`: 1 to 35.
    public var n: Int?
    public var mods: [KeyMod]

    public init(_ code: KeyCode, ch: String? = nil, n: Int? = nil, mods: [KeyMod] = []) {
        self.code = code
        self.ch = ch
        self.n = n
        self.mods = mods
    }

    public static func char(_ ch: String, _ mods: [KeyMod] = []) -> TermKey {
        TermKey(.char, ch: ch, mods: mods)
    }
}

public enum KeyCode: String, WireEnum {
    case char
    case enter
    case tab
    case backTab = "back_tab"
    case backspace
    case esc
    case up
    case down
    case left
    case right
    case home
    case end
    case pageUp = "page_up"
    case pageDown = "page_down"
    case delete
    case insert
    /// A function key; `TermKey.n` says which.
    case f
    case unknown
}

public enum KeyMod: String, WireEnum {
    case shift
    case ctrl
    case alt
    case unknown
}

/// Rows of the terminal interface that changed since the last frame.
public struct TermFrame: Codable, Hashable, Sendable {
    public var id: SessionID
    /// One more than the previous frame of this view.
    public var seq: Int
    public var cols: Int
    public var rows: Int
    /// `nil`: the cursor is hidden.
    public var cursor: TermCursor?
    /// Clear the grid first: rows not listed are blank.
    public var full: Bool
    public var lines: [TermLine]

    public init(
        id: SessionID, seq: Int, cols: Int, rows: Int, cursor: TermCursor? = nil,
        full: Bool, lines: [TermLine]
    ) {
        self.id = id
        self.seq = seq
        self.cols = cols
        self.rows = rows
        self.cursor = cursor
        self.full = full
        self.lines = lines
    }
}

/// A cell position, `[x, y]` on the wire, from the top left.
public struct TermCursor: Codable, Hashable, Sendable {
    public var x: Int
    public var y: Int

    public init(x: Int, y: Int) {
        self.x = x
        self.y = y
    }

    public init(from decoder: any Decoder) throws {
        var c = try decoder.unkeyedContainer()
        x = try c.decode(Int.self)
        y = try c.decode(Int.self)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.unkeyedContainer()
        try c.encode(x)
        try c.encode(y)
    }
}

public struct TermLine: Codable, Hashable, Sendable {
    public var y: Int
    /// Left to right, not overlapping. Columns no run covers are blank.
    public var runs: [TermRun]

    public init(y: Int, runs: [TermRun]) {
        self.y = y
        self.runs = runs
    }
}

/// Cells with one style. Each grapheme of `t` takes one column, except that a two-column
/// grapheme is always a run of its own, so columns cannot drift.
public struct TermRun: Codable, Hashable, Sendable {
    public var x: Int
    public var t: String
    /// `#rrggbb`; `nil`: the theme's text colour.
    public var fg: String?
    /// `#rrggbb`; `nil`: the theme's background.
    public var bg: String?
    /// Left out on the wire when empty.
    public var a: TermAttr

    public init(x: Int, _ t: String, fg: String? = nil, bg: String? = nil, a: TermAttr = []) {
        self.x = x
        self.t = t
        self.fg = fg
        self.bg = bg
        self.a = a
    }

    enum Keys: String, CodingKey {
        case x
        case t
        case fg
        case bg
        case a
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        x = try c.decode(Int.self, forKey: .x)
        t = try c.decode(String.self, forKey: .t)
        fg = try c.decodeIfPresent(String.self, forKey: .fg)
        bg = try c.decodeIfPresent(String.self, forKey: .bg)
        a = TermAttr(rawValue: try c.decodeIfPresent(Int.self, forKey: .a) ?? 0)
    }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        try c.encode(x, forKey: .x)
        try c.encode(t, forKey: .t)
        try c.encodeIfPresent(fg, forKey: .fg)
        try c.encodeIfPresent(bg, forKey: .bg)
        if a.rawValue != 0 { try c.encode(a.rawValue, forKey: .a) }
    }
}

public struct TermAttr: OptionSet, Hashable, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }

    public static let bold = TermAttr(rawValue: 1)
    public static let dim = TermAttr(rawValue: 2)
    public static let italic = TermAttr(rawValue: 4)
    public static let underline = TermAttr(rawValue: 8)
    public static let reverse = TermAttr(rawValue: 16)
    /// Crossed-out text (proposed, protocol section 16). A client that does not know the
    /// bit draws the text plain.
    public static let crossedOut = TermAttr(rawValue: 32)
}

/// What `term.input` answers: `{}`, or the app's page the terminal program asked for, in
/// `session.send`'s shape (`/settings`, `/config`, `/models`: the terminal view has no
/// settings area of its own).
public struct TermInputResult: Codable, Hashable, Sendable {
    public var action: SendAction?
    public var arg: String?

    public init(action: SendAction? = nil, arg: String? = nil) {
        self.action = action
        self.arg = arg
    }

    /// The page to open, as `session.send` hands it back.
    public var link: SendResult? {
        action.map { SendResult(action: $0, arg: arg) }
    }
}

/// `term.exit` (proposed, protocol section 16): the terminal program ended. The host has
/// already closed the terminal view and resumed the session's updates; show the rich view.
public struct TermExit: Codable, Hashable, Sendable {
    public var id: SessionID
    public var reason: Reason

    public enum Reason: String, WireEnum {
        /// `/gui` or `/tui` in the terminal view.
        case gui
        /// `/quit`, Ctrl+D or Ctrl+C on an empty prompt.
        case quit
        case unknown
    }

    public init(id: SessionID, reason: Reason) {
        self.id = id
        self.reason = reason
    }
}
